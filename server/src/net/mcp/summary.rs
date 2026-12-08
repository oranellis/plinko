//! What a change did, or would do, in words: one line for each thing added, removed or changed,
//! naming things as the tools do, as a spec's history words it. Kept short, so an agent reads it
//! rather than a diff of the whole tenant.

// modules {{{
use std::collections::BTreeSet;

use serde_json::Value;
use uuid::Uuid;

use super::{from_msgpack, to_json};
use crate::{
    common::short_id::ShortId,
    multitenancy::tenant::Tenant,
    planner::plan::Plan,
    requirements::{
        history::{self, Kind, Op},
        spec::{Member, Place, Spec},
    },
};
// }}}

/// A plan's items of one kind, by id, as JSON
type Items = fn(&Plan) -> Vec<(Uuid, Value)>;

/// The most lines a summary has, the rest counted
const MOST_LINES: usize = 60;
/// Longer values are cut short
const LONGEST: usize = 80;

/// What changed from `before` to `after`, a line for each thing
pub fn summary(before: &Tenant, after: &Tenant) -> Vec<String> {
    let mut lines = Vec::new();
    specs(before, after, &mut lines);
    plans(before, after, &mut lines);
    rest(before, after, &mut lines);
    if lines.len() > MOST_LINES {
        let more = lines.len() - MOST_LINES;
        lines.truncate(MOST_LINES);
        lines.push(format!("... and {more} more"));
    }
    lines
}

// showing values {{{
fn cut(text: &str) -> String {
    match text.char_indices().nth(LONGEST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// A value in words, with each id that `name` knows put as its name
fn show(value: &Value, name: &dyn Fn(Uuid) -> Option<String>) -> String {
    match value {
        Value::Null => "nothing".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => match Uuid::parse_str(s).ok().and_then(name) {
            Some(named) => named,
            None => format!("{:?}", cut(s)),
        },
        Value::Array(items) if items.is_empty() => "none".to_string(),
        Value::Array(items) if items.len() > 8 => format!("{} items", items.len()),
        Value::Array(items) => {
            let shown: Vec<String> = items.iter().map(|v| show(v, name)).collect();
            shown.join(", ")
        }
        // an enum's variant holding one value, as {"Requirement": id}, reads as the value
        Value::Object(fields) if fields.len() == 1 => {
            let (variant, inner) = fields.iter().next().expect("one field");
            match inner {
                Value::String(_) | Value::Array(_) => show(inner, name),
                _ => format!("{variant} {}", show(inner, name)),
            }
        }
        Value::Object(fields) => {
            let shown: Vec<String> = fields
                .iter()
                .filter(|(k, _)| k.as_str() != "id")
                .map(|(k, v)| format!("{k} {}", show(v, name)))
                .collect();
            cut(&shown.join(", "))
        }
    }
}

fn changed(field: &str, before: &str, after: &str) -> String {
    format!("{field} {before} → {after}")
}
// }}}

// specs {{{
fn spec_name(spec: &Spec, id: Uuid) -> Option<String> {
    if let Some(r) = spec.requirements().get(&id) {
        return Some(r.key().to_string());
    }
    if let Some(g) = spec.groups().get(&id) {
        return Some(format!("group {}", g.name()));
    }
    if let Some(l) = spec.level(id) {
        return Some(format!("level {}", l.name()));
    }
    spec.events()
        .iter()
        .find(|e| e.id() == id)
        .map(|e| format!("event {}", e.name()))
}

fn place_name(spec: &Spec, place: Place) -> String {
    match place.group {
        Some(group) => spec
            .groups()
            .get(&group)
            .map_or_else(|| group.to_string(), |g| format!("group {}", g.name())),
        None => spec.level(place.level).map_or_else(
            || place.level.to_string(),
            |l| format!("level {}", l.name()),
        ),
    }
}

/// What each spec's history would say changed of it
fn specs(before: &Tenant, after: &Tenant, lines: &mut Vec<String>) {
    let ids: BTreeSet<&ShortId> = before.specs().keys().chain(after.specs().keys()).collect();
    for id in ids {
        let (was, is) = (before.specs().get(id), after.specs().get(id));
        let Some(spec) = is.or(was) else { continue };
        // a name from after the change, or before it for something removed
        let name = |id: Uuid| {
            is.and_then(|s| spec_name(s, id))
                .or_else(|| was.and_then(|s| spec_name(s, id)))
        };
        // changes of one kind come in the order of their ids, which are random: what is added or
        // removed goes before the changes that follow from it, as a link to something removed
        let mut changes = history::changes(was, is);
        changes.sort_by_key(|c| {
            let op = match c.op {
                Op::Added => 0,
                Op::Removed => 1,
                Op::Changed => 2,
            };
            (c.kind as u8, op)
        });
        for change in changes {
            let what = change.id.and_then(name);
            let line = match (change.kind, change.op) {
                (Kind::Spec, Op::Added) => format!("creates spec {}", spec.name()),
                (Kind::Spec, Op::Removed) => format!("removes spec {}", spec.name()),
                (Kind::Requirement, Op::Added) => {
                    let id = change.id.unwrap_or_default();
                    let r = &spec.requirements()[&id];
                    let mut said = format!(
                        "adds requirement {} {:?} to {}",
                        r.key(),
                        cut(r.statement()),
                        place_name(spec, r.place())
                    );
                    let links: Vec<String> = r
                        .links()
                        .iter()
                        .filter_map(|m| match m {
                            Member::Requirement(i) | Member::Group(i) => name(*i),
                        })
                        .collect();
                    if !links.is_empty() {
                        said.push_str(&format!(", linked to {}", links.join(", ")));
                    }
                    if let Some(owner) = r.owner() {
                        let who = after.users().get(&owner).map(|u| u.name().to_string());
                        said.push_str(&format!(", owned by {}", who.unwrap_or_default()));
                    }
                    said
                }
                (Kind::Requirement, Op::Removed) => {
                    let removed = was.and_then(|s| s.requirements().get(&change.id?));
                    match removed {
                        Some(r) => {
                            format!("removes requirement {} {:?}", r.key(), cut(r.statement()))
                        }
                        None => "removes a requirement".to_string(),
                    }
                }
                (Kind::Group, Op::Added) => {
                    let g = &spec.groups()[&change.id.unwrap_or_default()];
                    format!("adds group {} to {}", g.name(), place_name(spec, g.place()))
                }
                (Kind::Level, Op::Added) => {
                    let l = spec.level(change.id.unwrap_or_default());
                    let (named, prefix) = l.map_or(("", ""), |l| (l.name(), l.prefix()));
                    format!("adds level {named} ({prefix})")
                }
                (_, Op::Added) => format!("adds {}", what.unwrap_or_default()),
                (_, Op::Removed) => format!("removes {}", what.unwrap_or_default()),
                (kind, Op::Changed) => {
                    let fields: Vec<String> = change
                        .fields
                        .iter()
                        // what follows from the change rather than being it
                        .filter(|f| !matches!(f.name.as_str(), "members" | "next" | "order"))
                        .map(|f| {
                            let value = |v: &Option<rmpv::Value>| {
                                let v = v.clone().map_or(Value::Null, from_msgpack);
                                show(&v, &name)
                            };
                            match f.name.as_str() {
                                "place" => {
                                    let to = is.and_then(|s| {
                                        let id = change.id?;
                                        s.place_of(Member::Requirement(id))
                                            .or_else(|| s.place_of(Member::Group(id)))
                                    });
                                    match to {
                                        Some(p) => format!("moves to {}", place_name(spec, p)),
                                        None => "moves".to_string(),
                                    }
                                }
                                _ => changed(&f.name, &value(&f.before), &value(&f.after)),
                            }
                        })
                        .collect();
                    if fields.is_empty() {
                        continue;
                    }
                    let what = match kind {
                        Kind::Spec => "the spec".to_string(),
                        _ => what.unwrap_or_default(),
                    };
                    format!("{what}: {}", fields.join("; "))
                }
            };
            lines.push(format!("{}: {line}", spec.name()));
        }
    }
}
// }}}

// plans {{{
fn plan_name(t: &Tenant, plan: &Plan, id: Uuid) -> Option<String> {
    if let Some(i) = plan.tasks().get(&id) {
        return Some(format!("{:?}", i.name()));
    }
    if let Some(i) = plan.milestones().get(&id) {
        return Some(format!("{:?}", i.name()));
    }
    if let Some(i) = plan.task_groups().get(&id) {
        return Some(format!("group {:?}", i.name()));
    }
    t.users().get(&id).map(|u| u.name().to_string())
}

/// An item's fields, its core's among them
fn item_fields(value: Value) -> serde_json::Map<String, Value> {
    let Value::Object(mut fields) = value else {
        return serde_json::Map::new();
    };
    if let Some(Value::Object(core)) = fields.remove("core") {
        fields.extend(core);
    }
    fields
}

/// A field of a plan item in words
fn plan_field(field: &str, value: &Value, name: &dyn Fn(Uuid) -> Option<String>) -> String {
    match (field, value) {
        ("parent", Value::String(top)) if top == "Plan" => "the plan's top".to_string(),
        ("allocations", Value::Array(all)) if !all.is_empty() => {
            let each: Vec<String> = all
                .iter()
                .map(|a| {
                    let who = match &a["worker"] {
                        Value::String(p) if p == "Placeholder" => "a placeholder".to_string(),
                        w => show(w, name),
                    };
                    let hours = a["hours"].get("value").unwrap_or(&a["hours"]);
                    format!("{who} {hours}h")
                })
                .collect();
            each.join(", ")
        }
        ("time_constraint", Value::Object(c)) if c.contains_key("constraint") => {
            match c.get("constraint") {
                Some(Value::String(none)) if none == "None" => "none".to_string(),
                Some(inner) => {
                    let end = match c.get("end").and_then(Value::as_str) {
                        Some("End") => " (of its end)",
                        _ => "",
                    };
                    format!("{}{end}", constraint_words(inner))
                }
                None => show(value, name),
            }
        }
        ("time_constraint", Value::String(none)) if none == "None" => "none".to_string(),
        // a milestone's, a plain constraint
        ("time_constraint", Value::Object(_)) => constraint_words(value),
        ("tie", Value::Object(tie)) => {
            let event = tie.get("name").and_then(Value::as_str).unwrap_or_default();
            format!("event {event:?}")
        }
        _ => show(value, name),
    }
}

/// Fields worth saying of something just added, when they are set
const SAID_OF_NEW: [&str; 5] = [
    "duration",
    "dependencies",
    "allocations",
    "time_constraint",
    "tie",
];

fn unset(field: &str, value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(c) if field == "time_constraint" => {
            c.get("constraint") == Some(&Value::from("None"))
        }
        Value::String(s) => field == "time_constraint" && s == "None",
        _ => false,
    }
}

fn plans(before: &Tenant, after: &Tenant, lines: &mut Vec<String>) {
    let ids: BTreeSet<&ShortId> = before.plans().keys().chain(after.plans().keys()).collect();
    for id in ids {
        let (was, is) = (before.plans().get(id), after.plans().get(id));
        let (plan, line) = match (was, is) {
            (None, Some(p)) => (p, format!("creates plan {}", p.name())),
            (Some(p), None) => {
                lines.push(format!("removes plan {}", p.name()));
                continue;
            }
            (Some(_), Some(p)) => (p, String::new()),
            (None, None) => continue,
        };
        if !line.is_empty() {
            lines.push(line);
        }
        let name = |id: Uuid| {
            is.and_then(|p| plan_name(after, p, id))
                .or_else(|| was.and_then(|p| plan_name(before, p, id)))
        };
        let kinds: [(&str, Items); 5] = [
            ("task group", |p| {
                p.task_groups()
                    .iter()
                    .map(|(i, v)| (*i, to_json(v)))
                    .collect()
            }),
            ("task", |p| {
                p.tasks().iter().map(|(i, v)| (*i, to_json(v))).collect()
            }),
            ("milestone", |p| {
                p.milestones()
                    .iter()
                    .map(|(i, v)| (*i, to_json(v)))
                    .collect()
            }),
            ("buffer", |p| {
                p.plan_buffers()
                    .iter()
                    .map(|(i, v)| (*i, to_json(v)))
                    .collect()
            }),
            ("delay", |p| {
                p.plan_delays()
                    .iter()
                    .map(|(i, v)| (*i, to_json(v)))
                    .collect()
            }),
        ];
        for (kind, items) in kinds {
            let old: std::collections::BTreeMap<Uuid, _> = was
                .map(items)
                .unwrap_or_default()
                .into_iter()
                .map(|(i, v)| (i, item_fields(v)))
                .collect();
            let new: std::collections::BTreeMap<Uuid, _> = items(plan)
                .into_iter()
                .map(|(i, v)| (i, item_fields(v)))
                .collect();
            let all: BTreeSet<&Uuid> = old.keys().chain(new.keys()).collect();
            for item in all {
                let named = |f: &serde_json::Map<String, Value>| match f.get("name") {
                    Some(Value::String(n)) => format!("{kind} {n:?}"),
                    _ => format!("a {kind}"),
                };
                let line = match (old.get(item), new.get(item)) {
                    (None, Some(f)) => {
                        let mut said = vec![format!("adds {}", named(f))];
                        if let Some(Value::Object(p)) = f.get("parent")
                            && p.contains_key("Node")
                        {
                            said[0].push_str(&format!(
                                " in {}",
                                plan_field("parent", &f["parent"], &name)
                            ));
                        }
                        let set: Vec<String> = SAID_OF_NEW
                            .iter()
                            .filter_map(|field| {
                                let v = f.get(*field)?;
                                (!unset(field, v)).then(|| {
                                    format!(
                                        "{} {}",
                                        field_words(field),
                                        plan_field(field, v, &name)
                                    )
                                })
                            })
                            .collect();
                        if !set.is_empty() {
                            said.push(format!("({})", set.join("; ")));
                        }
                        said.join(" ")
                    }
                    (Some(f), None) => format!("removes {}", named(f)),
                    (Some(a), Some(b)) => {
                        let fields: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
                        let said: Vec<String> = fields
                            .into_iter()
                            .filter(|f| a.get(*f) != b.get(*f))
                            .map(|f| {
                                let show = |v: Option<&Value>| {
                                    plan_field(f, v.unwrap_or(&Value::Null), &name)
                                };
                                match f.as_str() {
                                    "persistent_state" => {
                                        let state = |v: Option<&Value>| {
                                            v.and_then(|v| v.get("status"))
                                                .map_or_else(|| show(v), show_status)
                                        };
                                        changed("status", &state(a.get(f)), &state(b.get(f)))
                                    }
                                    _ => changed(&field_words(f), &show(a.get(f)), &show(b.get(f))),
                                }
                            })
                            .collect();
                        if said.is_empty() {
                            continue;
                        }
                        format!("{}: {}", named(b), said.join("; "))
                    }
                    (None, None) => continue,
                };
                lines.push(format!("{}: {line}", plan.name()));
            }
        }
        // the plan's own fields, its items aside
        if let Some(was) = was {
            let own = |p: &Plan| {
                let mut f = item_fields(to_json(p));
                for items in [
                    "tasks",
                    "task_groups",
                    "milestones",
                    "plan_buffers",
                    "plan_delays",
                ] {
                    f.remove(items);
                }
                f
            };
            let (a, b) = (own(was), own(plan));
            let fields: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for f in fields.into_iter().filter(|f| a.get(*f) != b.get(*f)) {
                let show = |v: Option<&Value>| show(v.unwrap_or(&Value::Null), &name);
                lines.push(format!(
                    "{}: {}",
                    plan.name(),
                    changed(&f.replace('_', " "), &show(a.get(f)), &show(b.get(f)))
                ));
            }
        }
    }
}

/// A constraint as {"Earliest": date}, in words
fn constraint_words(value: &Value) -> String {
    match value {
        Value::Object(c) => c
            .iter()
            .map(|(kind, day)| format!("{kind} {}", day.as_str().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join(", "),
        Value::String(none) if none == "None" => "none".to_string(),
        other => other.to_string(),
    }
}

/// A field of a plan item as the tools call it
fn field_words(field: &str) -> String {
    match field {
        "dependencies" => "depends on".to_string(),
        "allocations" => "workers".to_string(),
        "time_constraint" => "constraint".to_string(),
        "parent" => "group".to_string(),
        "tie" => "tied to".to_string(),
        other => other.replace('_', " "),
    }
}

fn show_status(status: &Value) -> String {
    status
        .as_str()
        .map_or_else(|| status.to_string(), str::to_string)
}
// }}}

// the rest {{{
/// Anything else of the tenant, by the part that changed
fn rest(before: &Tenant, after: &Tenant, lines: &mut Vec<String>) {
    let parts = |t: &Tenant| {
        let mut f = item_fields(to_json(t));
        for part in ["plans", "specs", "today"] {
            f.remove(part);
        }
        f
    };
    let (a, b) = (parts(before), parts(after));
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    for part in names.into_iter().filter(|n| a.get(*n) != b.get(*n)) {
        lines.push(format!("changes the tenant's {}", part.replace('_', " ")));
    }
}
// }}}
