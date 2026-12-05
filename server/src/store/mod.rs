//! A tenant's SQLite file: the update log, a daily snapshot so loading need not replay
//! everything, the schedules, and logins (see `auth`). Rows are append-only, so the tenant and
//! its schedule as of any update can be read back.

// modules {{{
pub mod auth;

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    codec,
    common::error::{PlinkoError, PlinkoResult},
    common::short_id::ShortId,
    multitenancy::{
        tenant::Tenant,
        tenant_update::{TenantUpdate, TenantUpdateType},
    },
    requirements::{
        history::{self, Entry},
        spec::Spec,
    },
    scheduler::solution::{Solution, Stored},
};
// }}}

// impl PlinkoError {{{
impl From<rusqlite::Error> for PlinkoError {
    fn from(error: rusqlite::Error) -> Self {
        PlinkoError::Store(error.to_string())
    }
}
// }}}

// tenant_dir {{{
/// Relative to the directory the server runs from
pub fn tenant_dir(name: &str) -> PlinkoResult<PathBuf> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || name.len() > 64 || !name.chars().all(plain) {
        let why = "a tenant name is up to 64 letters, digits, - and _";
        return Err(PlinkoError::Generic(format!(
            "{name:?} is not a valid name: {why}"
        )));
    }
    Ok(Path::new("data").join(name))
}
// }}}

pub struct Store {
    pub(crate) db: Mutex<Connection>,
    /// The next solution is stored as a diff against this one
    last: Mutex<Option<(u64, Solution)>>,
}

// impl Store {{{
impl Store {
    pub fn open(path: &Path) -> PlinkoResult<Self> {
        Self::with(Connection::open(path)?)
    }

    pub fn open_in_memory() -> PlinkoResult<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(db: Connection) -> PlinkoResult<Self> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS log (seq INTEGER PRIMARY KEY, update_bytes BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS snapshots (seq INTEGER PRIMARY KEY, tenant BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS schedules (
                 seq INTEGER PRIMARY KEY, whole INTEGER NOT NULL, solution BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS credentials (user_id BLOB PRIMARY KEY, hash TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS sessions (
                 token_hash BLOB PRIMARY KEY, user_id BLOB NOT NULL, expires INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS agent_tokens (
                 id BLOB PRIMARY KEY, token_hash BLOB NOT NULL UNIQUE, user_id BLOB NOT NULL,
                 name TEXT NOT NULL, created INTEGER NOT NULL, expires INTEGER,
                 last_used INTEGER, writes INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS spec_history (
                 id INTEGER PRIMARY KEY, seq INTEGER NOT NULL, spec TEXT NOT NULL,
                 version INTEGER NOT NULL, entry BLOB NOT NULL, hash BLOB NOT NULL);
             CREATE INDEX IF NOT EXISTS spec_history_spec ON spec_history (spec, id);",
        )?;
        let store = Self {
            db: Mutex::new(db),
            last: Mutex::new(None),
        };
        let last = store.schedule_at(u64::MAX)?;
        *store.last.lock().expect("a store call does not panic") = last;
        Ok(store)
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().expect("a store call does not panic")
    }

    pub fn is_empty(&self) -> PlinkoResult<bool> {
        let any = self
            .db()
            .query_row("SELECT 1 FROM snapshots LIMIT 1", [], |_| Ok(()));
        Ok(any.optional()?.is_none())
    }

    /// Saved as update 0
    pub fn create(&self, tenant: &Tenant) -> PlinkoResult<()> {
        self.snapshot(0, tenant)
    }

    /// With no schedule, see `schedule_at` and `scheduler::restore`
    pub fn load(&self) -> PlinkoResult<(Tenant, u64)> {
        self.replay(u64::MAX)
    }

    /// Returns the last update number at or before `at`
    pub fn load_at(&self, at: u64) -> PlinkoResult<(Tenant, u64)> {
        self.replay(at)
    }

    fn replay(&self, at: u64) -> PlinkoResult<(Tenant, u64)> {
        let at = at.min(i64::MAX as u64);
        let newest = self.db().query_row(
            "SELECT seq, tenant FROM snapshots WHERE seq <= ?1 ORDER BY seq DESC LIMIT 1",
            params![at],
            |row| Ok((row.get::<_, u64>(0)?, row.get::<_, Vec<u8>>(1)?)),
        );
        let (mut seq, bytes) = newest
            .optional()?
            .ok_or_else(|| PlinkoError::Store("nothing has been saved".to_string()))?;
        let mut tenant: Tenant = codec::decode(&bytes)?;
        let updates = {
            let db = self.db();
            let mut query = db.prepare(
                "SELECT seq, update_bytes FROM log WHERE seq > ?1 AND seq <= ?2 ORDER BY seq",
            )?;
            let rows = query.query_map(params![seq, at], |row| {
                Ok((row.get::<_, u64>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (next, bytes) in updates {
            tenant.apply_logged(codec::decode(&bytes)?)?;
            seq = next;
        }
        Ok((tenant, seq))
    }

    /// Returns the update the solution was made for, earlier than `at` if nothing was scheduled
    /// since
    pub fn schedule_at(&self, at: u64) -> PlinkoResult<Option<(u64, Solution)>> {
        let at = at.min(i64::MAX as u64);
        let records = {
            let db = self.db();
            let mut query = db.prepare(
                "SELECT seq, solution FROM schedules WHERE seq <= ?1 AND seq >=
                     (SELECT MAX(seq) FROM schedules WHERE whole = 1 AND seq <= ?1)
                 ORDER BY seq",
            )?;
            let rows = query.query_map(params![at], |row| {
                Ok((row.get::<_, u64>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut found: Option<(u64, Solution)> = None;
        for (seq, bytes) in records {
            let stored: Stored = codec::decode(&bytes)?;
            let before = found.map(|(_, solution)| solution).unwrap_or_default();
            found = Some((seq, before.then(stored)));
        }
        Ok(found)
    }

    /// Stored as a diff, or whole if most of it changed or a snapshot was taken since, so each
    /// day's snapshot has a whole schedule to go with it
    pub fn save_schedule(&self, seq: u64, solution: &Solution) -> PlinkoResult<()> {
        let mut last = self.last.lock().expect("a store call does not panic");
        let snapshot: Option<u64> =
            self.db()
                .query_row("SELECT MAX(seq) FROM snapshots", [], |row| row.get(0))?;
        let previous = last
            .as_ref()
            .filter(|(at, _)| snapshot.is_none_or(|taken| taken <= *at));
        let stored = solution.stored_after(previous.map(|(_, solution)| solution));
        let whole = matches!(stored, Stored::Full(_));
        self.db().execute(
            "INSERT OR REPLACE INTO schedules (seq, whole, solution) VALUES (?1, ?2, ?3)",
            params![seq, whole, codec::encode(&stored)?],
        )?;
        *last = Some((seq, solution.clone()));
        Ok(())
    }

    /// On any failure the tenant is left as it was. A new day also takes a snapshot.
    ///
    /// The update is applied in place, as a refused one changes nothing, and is logged in the
    /// same transaction. Should saving fail after it applied, the tenant is read back as saved.
    pub fn commit(&self, tenant: &mut Tenant, seq: u64, update: TenantUpdate) -> PlinkoResult<u64> {
        let bytes = codec::encode(&update)?;
        let new_day = matches!(update.update_type, TenantUpdateType::SetToday(_));
        let seq = seq + 1;
        let (time, actor, via) = (update.time, update.actor, update.via.clone());
        let touched: Vec<(ShortId, Option<Spec>)> = tenant
            .specs_touched(&update.update_type)
            .into_iter()
            .map(|id| (id, tenant.specs().get(&id).cloned()))
            .collect();
        let saved = {
            let mut db = self.db();
            let saving = db.transaction()?;
            saving.execute(
                "INSERT INTO log (seq, update_bytes) VALUES (?1, ?2)",
                params![seq, bytes],
            )?;
            // dropping the transaction unsaved logs nothing
            tenant.apply_update(update)?;
            let recorded = touched.iter().try_for_each(|(id, before)| {
                let changes = history::changes(before.as_ref(), tenant.specs().get(id));
                if changes.is_empty() {
                    return Ok(());
                }
                let entry = Entry {
                    version: history::VERSION,
                    seq,
                    time,
                    actor,
                    via: via.clone(),
                    spec: *id,
                    changes,
                };
                record(&saving, &entry)
            });
            let snapshot = recorded.and_then(|()| match new_day {
                true => insert_snapshot(&saving, seq, tenant),
                false => Ok(()),
            });
            snapshot.and_then(|()| Ok(saving.commit()?))
        };
        if let Err(error) = saved {
            *tenant = self.load()?.0;
            return Err(error);
        }
        Ok(seq)
    }

    pub fn since(&self, seq: u64) -> PlinkoResult<Vec<(u64, TenantUpdate)>> {
        let db = self.db();
        let mut query =
            db.prepare("SELECT seq, update_bytes FROM log WHERE seq > ?1 ORDER BY seq")?;
        let rows = query.query_map(params![seq], |row| {
            Ok((row.get::<_, u64>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut updates = Vec::new();
        for row in rows {
            let (seq, bytes) = row?;
            updates.push((seq, codec::decode(&bytes)?));
        }
        Ok(updates)
    }

    /// A spec's history, oldest first, as written
    pub fn spec_history(&self, spec: &ShortId) -> PlinkoResult<Vec<history::Stored>> {
        let db = self.db();
        let mut query =
            db.prepare("SELECT entry, hash FROM spec_history WHERE spec = ?1 ORDER BY id")?;
        let rows = query.query_map(params![spec.as_str()], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut found = Vec::new();
        for row in rows {
            let (bytes, hash) = row?;
            found.push(history::Stored {
                entry: codec::decode(&bytes)?,
                hash,
            });
        }
        Ok(found)
    }

    /// The hash of the newest entry of every spec's history, which vouches for all before it
    pub fn history_head(&self) -> PlinkoResult<Vec<u8>> {
        last_hash(&self.db())
    }

    /// Whether every entry of the history still hashes to what the next one chains from,
    /// giving the first that does not
    pub fn verify_history(&self) -> PlinkoResult<Result<(), u64>> {
        let db = self.db();
        let mut query = db.prepare("SELECT id, entry, hash FROM spec_history ORDER BY id")?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get::<_, u64>(0)?,
                row.get::<_, Vec<u8>>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })?;
        let mut last = Vec::new();
        for row in rows {
            let (id, bytes, hash) = row?;
            if chained(&last, &bytes) != hash {
                return Ok(Err(id));
            }
            last = hash;
        }
        Ok(Ok(()))
    }

    /// The update the newest snapshot is as of
    pub fn last_snapshot(&self) -> PlinkoResult<u64> {
        let seq: Option<u64> =
            self.db()
                .query_row("SELECT MAX(seq) FROM snapshots", [], |row| row.get(0))?;
        Ok(seq.unwrap_or(0))
    }

    pub fn snapshot(&self, seq: u64, tenant: &Tenant) -> PlinkoResult<()> {
        insert_snapshot(&self.db(), seq, tenant)
    }
}
// }}}

// history {{{
/// The hash of an entry's bytes after the one before, so changing or taking out any breaks those
/// after it
fn chained(last: &[u8], bytes: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(last);
    hasher.update(bytes);
    hasher.finalize().to_vec()
}

fn last_hash(db: &Connection) -> PlinkoResult<Vec<u8>> {
    let hash = db
        .query_row(
            "SELECT hash FROM spec_history ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    Ok(hash.unwrap_or_default())
}

/// Written once and never rewritten: the bytes are kept as they were hashed
fn record(db: &Connection, entry: &Entry) -> PlinkoResult<()> {
    let bytes = codec::encode(entry)?;
    let hash = chained(&last_hash(db)?, &bytes);
    db.execute(
        "INSERT INTO spec_history (seq, spec, version, entry, hash) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![entry.seq, entry.spec.as_str(), entry.version, bytes, hash],
    )?;
    Ok(())
}
// }}}

// insert_snapshot {{{
fn insert_snapshot(db: &Connection, seq: u64, tenant: &Tenant) -> PlinkoResult<()> {
    db.execute(
        "INSERT OR REPLACE INTO snapshots (seq, tenant) VALUES (?1, ?2)",
        params![seq, codec::encode(tenant)?],
    )?;
    Ok(())
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_or_taking_out_an_entry_of_the_history_breaks_the_chain() {
        use crate::{
            common::short_id::ShortId,
            multitenancy::tenant_update::TenantUpdateType,
            requirements::{
                spec::Access,
                update::{NewSpec, SpecTenantUpdate, SpecUpdate},
            },
        };
        let today = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let mut tenant = Tenant::new(ShortId::new(), "Tenant".to_string(), today);
        let root = *tenant.users().keys().next().unwrap();
        let store = Store::open_in_memory().unwrap();
        store.create(&tenant).unwrap();
        let time = chrono::DateTime::from_timestamp(978307200, 0).unwrap();
        let new = NewSpec {
            id: ShortId::new(),
            name: "Spec".to_string(),
            access: Access::Private,
        };
        let add = TenantUpdateType::Spec(SpecTenantUpdate::Add(new));
        let staged = tenant.stage(time, root, add);
        let mut seq = store.commit(&mut tenant, 0, staged).unwrap();
        let spec = *tenant.specs().keys().next().unwrap();
        for name in ["One", "Two", "Three"] {
            let rename = SpecUpdate::Rename(name.to_string());
            let update = TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(rename)));
            let staged = tenant.stage(time, root, update);
            seq = store.commit(&mut tenant, seq, staged).unwrap();
        }
        assert_eq!(store.verify_history().unwrap(), Ok(()));
        let entries = store.spec_history(&spec).unwrap();
        // an entry's bytes changed
        let mut forged = entries[1].entry.clone();
        forged.actor = uuid::Uuid::new_v4();
        let bytes = codec::encode(&forged).unwrap();
        let ids: Vec<u64> = {
            let db = store.db();
            let mut query = db
                .prepare("SELECT id FROM spec_history ORDER BY id")
                .unwrap();
            query
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        store
            .db()
            .execute(
                "UPDATE spec_history SET entry = ?1 WHERE id = ?2",
                params![bytes, ids[1]],
            )
            .unwrap();
        assert_eq!(store.verify_history().unwrap(), Err(ids[1]));
        // put back, then one taken out
        let bytes = codec::encode(&entries[1].entry).unwrap();
        store
            .db()
            .execute(
                "UPDATE spec_history SET entry = ?1 WHERE id = ?2",
                params![bytes, ids[1]],
            )
            .unwrap();
        assert_eq!(store.verify_history().unwrap(), Ok(()));
        store
            .db()
            .execute("DELETE FROM spec_history WHERE id = ?1", params![ids[2]])
            .unwrap();
        assert_eq!(store.verify_history().unwrap(), Err(ids[3]));
    }

    #[test]
    fn tenants_get_a_folder_under_data_and_names_cannot_leave_it() {
        assert_eq!(tenant_dir("Acme-1_x").unwrap(), Path::new("data/Acme-1_x"));
        for name in ["", "..", "a/b", "../x", "a b", ".hidden", &"n".repeat(65)] {
            assert!(tenant_dir(name).is_err(), "{name:?}");
        }
    }
}
// }}}
