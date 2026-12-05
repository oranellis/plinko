//! A spec's history: what each update changed of it, field by field, before and after. Kept apart
//! from the update log, as plain named values that read the same however the model changes.

// modules {{{
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::short_id::ShortId, multitenancy::tenant_update::Via, requirements::spec::Spec,
};
// }}}

/// The format of an entry, kept with each so an old one is read as it was written. 2 added `via`.
pub const VERSION: u32 = 2;

/// What one update changed of one spec
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub version: u32,
    /// The update in the log
    pub seq: u64,
    pub time: DateTime<Utc>,
    pub actor: Uuid,
    /// What the actor made it through; a person for an entry of version 1, which predates it
    #[serde(default)]
    pub via: Via,
    pub spec: ShortId,
    pub changes: Vec<Change>,
}

/// What changed of the spec, or of one thing in it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub kind: Kind,
    /// `None` for the spec itself
    pub id: Option<Uuid>,
    pub op: Op,
    pub fields: Vec<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Spec,
    Level,
    Group,
    Requirement,
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    Added,
    Changed,
    Removed,
}

/// A field's value before and after, `None` where it had none
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub before: Option<rmpv::Value>,
    pub after: Option<rmpv::Value>,
}

/// A record of entries, as stored: the bytes written, and the hash that chains it to the last
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub entry: Entry,
    pub hash: Vec<u8>,
}

// fields {{{
/// A value's fields by name, as named MessagePack has them
fn fields<T: Serialize>(value: &T) -> BTreeMap<String, rmpv::Value> {
    let Ok(bytes) = rmp_serde::to_vec_named(value) else {
        return BTreeMap::new();
    };
    let Ok(rmpv::Value::Map(pairs)) = rmpv::decode::read_value(&mut bytes.as_slice()) else {
        return BTreeMap::new();
    };
    pairs
        .into_iter()
        .filter_map(|(k, v)| Some((k.as_str()?.to_string(), v)))
        .collect()
}

/// The fields that differ, all of them for one added or removed
fn diff(
    before: Option<&BTreeMap<String, rmpv::Value>>,
    after: Option<&BTreeMap<String, rmpv::Value>>,
    leave: &[&str],
) -> Vec<Field> {
    let names: BTreeSet<&String> = before
        .into_iter()
        .chain(after)
        .flat_map(|f| f.keys())
        .filter(|n| !leave.contains(&n.as_str()))
        .collect();
    names
        .into_iter()
        .filter_map(|name| {
            let was = before.and_then(|f| f.get(name)).cloned();
            let is = after.and_then(|f| f.get(name)).cloned();
            (was != is).then(|| Field {
                name: name.clone(),
                before: was,
                after: is,
            })
        })
        .collect()
}
// }}}

// changes {{{
/// What changed from `before` to `after` of a spec, `None` where it did not exist
pub fn changes(before: Option<&Spec>, after: Option<&Spec>) -> Vec<Change> {
    let mut found = Vec::new();
    // what the spec has as maps and lists is compared item by item below
    let parts = [
        "levels",
        "groups",
        "requirements",
        "events",
        "baselines",
        "snapshots",
    ];
    let whole = |s: Option<&Spec>| s.map(fields);
    let (was, is) = (whole(before), whole(after));
    let op = match (before, after) {
        (None, Some(_)) => Op::Added,
        (Some(_), None) => Op::Removed,
        _ => Op::Changed,
    };
    let own = diff(was.as_ref(), is.as_ref(), &parts);
    if !own.is_empty() || op != Op::Changed {
        found.push(Change {
            kind: Kind::Spec,
            id: None,
            op,
            fields: own,
        });
    }
    let mut each = |kind: Kind,
                    was: BTreeMap<Uuid, BTreeMap<String, rmpv::Value>>,
                    is: BTreeMap<Uuid, BTreeMap<String, rmpv::Value>>| {
        let ids: BTreeSet<&Uuid> = was.keys().chain(is.keys()).collect();
        for id in ids {
            let (a, b) = (was.get(id), is.get(id));
            let op = match (a, b) {
                (None, Some(_)) => Op::Added,
                (Some(_), None) => Op::Removed,
                _ => Op::Changed,
            };
            let fields = diff(a, b, &[]);
            if !fields.is_empty() {
                found.push(Change {
                    kind,
                    id: Some(*id),
                    op,
                    fields,
                });
            }
        }
    };
    let levels = |s: Option<&Spec>| -> BTreeMap<Uuid, _> {
        s.into_iter()
            .flat_map(|s| s.levels.iter().enumerate())
            .map(|(i, l)| {
                let mut f = fields(l);
                f.insert("order".to_string(), rmpv::Value::from(i as u64));
                (l.id, f)
            })
            .collect()
    };
    each(Kind::Level, levels(before), levels(after));
    let groups = |s: Option<&Spec>| -> BTreeMap<Uuid, _> {
        s.into_iter()
            .flat_map(|s| s.groups.values())
            .map(|g| (g.id, fields(g)))
            .collect()
    };
    each(Kind::Group, groups(before), groups(after));
    let requirements = |s: Option<&Spec>| -> BTreeMap<Uuid, _> {
        s.into_iter()
            .flat_map(|s| s.requirements.values())
            .map(|r| (r.id, fields(r)))
            .collect()
    };
    each(Kind::Requirement, requirements(before), requirements(after));
    let events = |s: Option<&Spec>| -> BTreeMap<Uuid, _> {
        s.into_iter()
            .flat_map(|s| s.events.iter().enumerate())
            .map(|(i, e)| {
                let mut f = fields(e);
                f.insert("order".to_string(), rmpv::Value::from(i as u64));
                (e.id(), f)
            })
            .collect()
    };
    each(Kind::Event, events(before), events(after));
    found
}
// }}}

// impl Entry {{{
impl Entry {
    /// Whether it changed `id`, or the spec itself for `None`
    pub fn touches(&self, id: Option<Uuid>) -> bool {
        self.changes.iter().any(|c| c.id == id)
    }
}
// }}}
