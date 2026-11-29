//! Form choices to and from the strings a select holds.

// modules {{{
use chrono::NaiveDate;
use plinko::{
    common::dates::TimeConstraint,
    multitenancy::tenant::Tenant,
    planner::items::task::{Collection, Worker},
};
use uuid::Uuid;
// }}}

// helpers {{{
pub fn worker_value(worker: &Worker) -> String {
    match worker {
        Worker::User(id) => format!("user:{id}"),
        Worker::Tag(id) => format!("tag:{id}"),
        Worker::UserGroup(id) => format!("group:{id}"),
        Worker::Placeholder => "placeholder".to_string(),
        Worker::Collection(c) => {
            let group = c.group.map(|g| g.to_string()).unwrap_or_default();
            let tags: Vec<String> = c.tags.iter().map(Uuid::to_string).collect();
            format!("collection:{group}:{}", tags.join(","))
        }
    }
}

pub fn parse_worker(text: &str) -> Option<Worker> {
    if text == "placeholder" {
        return Some(Worker::Placeholder);
    }
    let (kind, rest) = text.split_once(':')?;
    if kind == "collection" {
        let (group, tags) = rest.split_once(':')?;
        let group = match group {
            "" => None,
            id => Some(Uuid::parse_str(id).ok()?),
        };
        let tags = tags.split(',').filter(|t| !t.is_empty());
        let tags: Option<Vec<Uuid>> = tags.map(|t| Uuid::parse_str(t).ok()).collect();
        return Some(Worker::Collection(Collection::new(group, tags?)));
    }
    let id = Uuid::parse_str(rest).ok()?;
    match kind {
        "user" => Some(Worker::User(id)),
        "tag" => Some(Worker::Tag(id)),
        "group" => Some(Worker::UserGroup(id)),
        _ => None,
    }
}

/// What a worker is called: a person's name, or a collection's group, Everyone without one, and
/// its tags
pub fn worker_label(tenant: &Tenant, worker: &Worker) -> String {
    let group = |id: &Uuid| {
        tenant
            .user_groups()
            .get(id)
            .map_or("A group", |g| g.name())
            .to_string()
    };
    let tag = |id: &Uuid| {
        tenant
            .tags()
            .get(id)
            .map_or("A tag", |t| t.name())
            .to_string()
    };
    match worker {
        Worker::User(id) => tenant
            .users()
            .get(id)
            .map_or("Someone", |u| u.name())
            .to_string(),
        Worker::Placeholder => "Placeholder".to_string(),
        Worker::Tag(id) => tag(id),
        Worker::UserGroup(id) => group(id),
        Worker::Collection(c) => {
            let mut label = c.group.as_ref().map_or("Everyone".to_string(), group);
            let tags: Vec<String> = c.tags.iter().map(tag).collect();
            if !tags.is_empty() {
                label = format!("{label} · {}", tags.join(", "));
            }
            label
        }
    }
}

pub fn constraint_parts(constraint: TimeConstraint) -> (&'static str, Option<NaiveDate>) {
    match constraint {
        TimeConstraint::None => ("none", None),
        TimeConstraint::Earliest(day) => ("earliest", Some(day)),
        TimeConstraint::Latest(day) => ("latest", Some(day)),
        TimeConstraint::Fixed(day) => ("fixed", Some(day)),
    }
}

// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> Uuid {
        Uuid::from_u128(0xabcdef)
    }

    #[test]
    fn what_a_select_picks_is_read_back() {
        for worker in [
            Worker::User(id()),
            Worker::Tag(id()),
            Worker::UserGroup(id()),
            Worker::Placeholder,
            Worker::Collection(Collection::new(None, [])),
            Worker::Collection(Collection::new(Some(id()), [id(), Uuid::nil()])),
        ] {
            assert_eq!(parse_worker(&worker_value(&worker)), Some(worker));
        }
    }

    #[test]
    fn nonsense_is_not_read() {
        assert_eq!(parse_worker(""), None);
        assert_eq!(parse_worker("user:not-an-id"), None);
    }
}
// }}}
