//! Password hashes, sessions and agents' tokens, kept apart from the tenant so no secret reaches
//! an update, a snapshot or a client.

// modules {{{
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    common::error::{PlinkoError, PlinkoResult},
    protocol::TokenInfo,
    store::Store,
};
// }}}

// constants {{{
pub const SESSION_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// What every agent's token starts with, so one is known for what it is wherever it turns up
pub const TOKEN_PREFIX: &str = "plinko_";
// }}}

/// Who a token acts for, and whether it may change anything
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenUser {
    pub user: Uuid,
    pub writes: bool,
    pub token: Uuid,
    pub name: String,
}

// helpers {{{
fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}

/// Only a hash of a session token is stored, so a copy of the file cannot be used to log in
fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}
// }}}

// impl Store {{{
impl Store {
    pub fn set_password(&self, user: Uuid, password: &str) -> PlinkoResult<()> {
        let salt = SaltString::encode_b64(Uuid::new_v4().as_bytes())
            .map_err(|e| PlinkoError::Store(e.to_string()))?;
        let hash = Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| PlinkoError::Store(e.to_string()))?
            .to_string();
        self.db().execute(
            "INSERT OR REPLACE INTO credentials (user_id, hash) VALUES (?1, ?2)",
            params![user.as_bytes().to_vec(), hash],
        )?;
        Ok(())
    }

    /// A user with no password never matches
    pub fn check_password(&self, user: Uuid, password: &str) -> PlinkoResult<bool> {
        let hash: Option<String> = self
            .db()
            .query_row(
                "SELECT hash FROM credentials WHERE user_id = ?1",
                params![user.as_bytes().to_vec()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(hash) = hash else {
            // hash anyway, so the timing does not reveal who has an account
            let salt = SaltString::encode_b64(Uuid::nil().as_bytes())
                .map_err(|e| PlinkoError::Store(e.to_string()))?;
            let _ = Argon2::default().hash_password(password.as_bytes(), &salt);
            return Ok(false);
        };
        let parsed = PasswordHash::new(&hash).map_err(|e| PlinkoError::Store(e.to_string()))?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    }

    /// The only time the token is known, as just its hash is stored
    pub fn start_session(&self, user: Uuid) -> PlinkoResult<String> {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let expires = now() + i64::try_from(SESSION_LIFETIME.as_secs()).unwrap_or(i64::MAX);
        self.db().execute(
            "INSERT INTO sessions (token_hash, user_id, expires) VALUES (?1, ?2, ?3)",
            params![token_hash(&token), user.as_bytes().to_vec(), expires],
        )?;
        Ok(token)
    }

    pub fn session_user(&self, token: &str) -> PlinkoResult<Option<Uuid>> {
        let user: Option<Vec<u8>> = self
            .db()
            .query_row(
                "SELECT user_id FROM sessions WHERE token_hash = ?1 AND expires > ?2",
                params![token_hash(token), now()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(user.and_then(|bytes| Uuid::from_slice(&bytes).ok()))
    }

    pub fn end_session(&self, token: &str) -> PlinkoResult<()> {
        let db = self.db();
        db.execute(
            "DELETE FROM sessions WHERE token_hash = ?1",
            params![token_hash(token)],
        )?;
        db.execute("DELETE FROM sessions WHERE expires <= ?1", params![now()])?;
        Ok(())
    }

    pub fn end_sessions_of(&self, user: Uuid) -> PlinkoResult<()> {
        self.db().execute(
            "DELETE FROM sessions WHERE user_id = ?1",
            params![user.as_bytes().to_vec()],
        )?;
        Ok(())
    }

    /// The only time the token is known, as just its hash is stored
    pub fn make_token(
        &self,
        user: Uuid,
        name: &str,
        lifetime: Option<Duration>,
        writes: bool,
    ) -> PlinkoResult<(String, TokenInfo)> {
        let token = format!(
            "{TOKEN_PREFIX}{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let created = now();
        let expires = lifetime.map(|l| created + i64::try_from(l.as_secs()).unwrap_or(i64::MAX));
        let info = TokenInfo {
            id: Uuid::new_v4(),
            name: name.trim().to_string(),
            created,
            expires,
            last_used: None,
            writes,
        };
        self.db().execute(
            "INSERT INTO agent_tokens (id, token_hash, user_id, name, created, expires, writes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                info.id.as_bytes().to_vec(),
                token_hash(&token),
                user.as_bytes().to_vec(),
                info.name,
                created,
                expires,
                writes
            ],
        )?;
        Ok((token, info))
    }

    /// The user's tokens, newest first, those expired left out
    pub fn tokens_of(&self, user: Uuid) -> PlinkoResult<Vec<TokenInfo>> {
        let db = self.db();
        let mut query = db.prepare(
            "SELECT id, name, created, expires, last_used, writes FROM agent_tokens
             WHERE user_id = ?1 AND (expires IS NULL OR expires > ?2) ORDER BY created DESC",
        )?;
        let rows = query.query_map(params![user.as_bytes().to_vec(), now()], |row| {
            let id: Vec<u8> = row.get(0)?;
            Ok(TokenInfo {
                id: Uuid::from_slice(&id).unwrap_or_default(),
                name: row.get(1)?,
                created: row.get(2)?,
                expires: row.get(3)?,
                last_used: row.get(4)?,
                writes: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Whether the user had the token, which is gone at once either way
    pub fn revoke_token(&self, user: Uuid, id: Uuid) -> PlinkoResult<bool> {
        let gone = self.db().execute(
            "DELETE FROM agent_tokens WHERE id = ?1 AND user_id = ?2",
            params![id.as_bytes().to_vec(), user.as_bytes().to_vec()],
        )?;
        Ok(gone > 0)
    }

    /// Who an unexpired token acts for, noting that it was used
    pub fn token_user(&self, token: &str) -> PlinkoResult<Option<TokenUser>> {
        if !token.starts_with(TOKEN_PREFIX) {
            return Ok(None);
        }
        let db = self.db();
        let found: Option<(Vec<u8>, bool, Vec<u8>, String)> = db
            .query_row(
                "SELECT user_id, writes, id, name FROM agent_tokens
                 WHERE token_hash = ?1 AND (expires IS NULL OR expires > ?2)",
                params![token_hash(token), now()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((user, writes, id, name)) = found else {
            return Ok(None);
        };
        db.execute(
            "UPDATE agent_tokens SET last_used = ?1 WHERE token_hash = ?2",
            params![now(), token_hash(token)],
        )?;
        let (Ok(user), Ok(token)) = (Uuid::from_slice(&user), Uuid::from_slice(&id)) else {
            return Ok(None);
        };
        Ok(Some(TokenUser {
            user,
            writes,
            token,
            name,
        }))
    }

    pub fn end_tokens_of(&self, user: Uuid) -> PlinkoResult<()> {
        self.db().execute(
            "DELETE FROM agent_tokens WHERE user_id = ?1",
            params![user.as_bytes().to_vec()],
        )?;
        Ok(())
    }
}
// }}}
