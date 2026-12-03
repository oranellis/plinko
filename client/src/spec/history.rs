//! A spec's history: every change, newest first, field by field, with who made it and when. A
//! change to a requirement or a group can be undone, which is a change of its own.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    requirements::{
        block::Block,
        history::{Change, Field, Kind, Op, Stored},
        spec::{Member, Place, Spec, State},
        update::{GroupPatch, NewRequirement, RequirementPatch, SpecUpdate},
    },
};
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::{
    nav::{Route, SpecTab},
    spec::{markdown, settings::send},
    ui::use_sync,
};
// }}}

// decoding {{{
fn decode<T: DeserializeOwned>(value: &Option<rmpv::Value>) -> Option<T> {
    rmpv::ext::from_value(value.clone()?).ok()
}

fn field<'a>(change: &'a Change, name: &str) -> Option<&'a Field> {
    change.fields.iter().find(|f| f.name == name)
}

/// What a value of a field reads as, in the spec as it is now
fn said(
    spec: &Spec,
    tenant: &plinko::multitenancy::tenant::Tenant,
    name: &str,
    value: &Option<rmpv::Value>,
) -> String {
    if value.is_none() {
        return "nothing".to_string();
    }
    let member = |m: &Member| match m {
        Member::Requirement(id) => spec.requirements().get(id).map_or_else(
            || "a deleted requirement".to_string(),
            |r| r.key().to_string(),
        ),
        Member::Group(id) => spec.groups().get(id).map_or_else(
            || "a deleted group".to_string(),
            |g| format!("{} (group)", g.name()),
        ),
    };
    let text = match name {
        "statement" | "name" | "key" | "prefix" | "description" => decode::<String>(value),
        "owner" => Some(match decode::<Option<Uuid>>(value).flatten() {
            Some(id) => tenant
                .users()
                .get(&id)
                .map_or("someone removed".to_string(), |u| u.name().to_string()),
            None => "the placeholder".to_string(),
        }),
        "state" => decode::<State>(value).map(|s| format!("{s:?}")),
        "links" | "members" => decode::<Vec<Member>>(value).map(|l| match l.is_empty() {
            true => "none".to_string(),
            false => l.iter().map(member).collect::<Vec<_>>().join(", "),
        }),
        "place" => decode::<Place>(value).map(|p| {
            let level = spec.level(p.level).map_or("a deleted level", |l| l.name());
            match p.group.and_then(|g| spec.groups().get(&g)) {
                Some(g) => format!("{level}, in {}", g.name()),
                None => level.to_string(),
            }
        }),
        "info" | "evidence" => decode::<Vec<Block>>(value).map(|b| match b.is_empty() {
            true => "no blocks".to_string(),
            false => b
                .iter()
                .map(|b| b.name.clone())
                .collect::<Vec<_>>()
                .join(", "),
        }),
        _ => None,
    };
    text.unwrap_or_else(|| value.as_ref().map(|v| v.to_string()).unwrap_or_default())
}

/// What the item a change is about is called now, or was called
fn label(spec: &Spec, change: &Change) -> String {
    let named = |name: &str| {
        field(change, name)
            .and_then(|f| decode::<String>(&f.before).or_else(|| decode::<String>(&f.after)))
    };
    match (change.kind, change.id) {
        (Kind::Spec, _) => "The spec".to_string(),
        (Kind::Requirement, Some(id)) => spec
            .requirements()
            .get(&id)
            .map(|r| r.key().to_string())
            .or_else(|| named("key"))
            .unwrap_or_else(|| "A requirement".to_string()),
        (Kind::Group, Some(id)) => spec
            .groups()
            .get(&id)
            .map(|g| g.name().to_string())
            .or_else(|| named("name"))
            .map_or_else(|| "A group".to_string(), |n| format!("Group {n}")),
        (Kind::Level, Some(id)) => spec
            .level(id)
            .map(|l| l.name().to_string())
            .or_else(|| named("name"))
            .map_or_else(|| "A level".to_string(), |n| format!("Level {n}")),
        (Kind::Event, Some(id)) => spec
            .event(id)
            .map(|e| e.name().to_string())
            .or_else(|| named("name"))
            .map_or_else(|| "An event".to_string(), |n| format!("Event {n}")),
        _ => String::new(),
    }
}
// }}}

// restoring {{{
/// The updates that put an item back as it was before `change`, if it can be
pub fn restoring(spec: &Spec, change: &Change) -> Vec<SpecUpdate> {
    let Some(id) = change.id else {
        return Vec::new();
    };
    let before = |name: &str| field(change, name).map(|f| f.before.clone());
    match (change.kind, change.op) {
        (Kind::Requirement, Op::Changed) if spec.requirements().contains_key(&id) => {
            let mut patch = RequirementPatch {
                id,
                ..Default::default()
            };
            let mut updates = Vec::new();
            for f in &change.fields {
                match f.name.as_str() {
                    "statement" => patch.statement = decode(&f.before),
                    "document" => patch.document = decode(&f.before),
                    "owner" => patch.owner = decode::<Option<Uuid>>(&f.before),
                    "links" => patch.links = decode(&f.before),
                    "info" => patch.info = decode(&f.before),
                    "evidence" => {
                        if let Some(blocks) = decode(&f.before) {
                            updates.push(SpecUpdate::Evidence(id, blocks));
                        }
                    }
                    "state" => {
                        if let Some(state) = decode(&f.before) {
                            updates.push(SpecUpdate::State(id, state));
                        }
                    }
                    _ => {}
                }
            }
            let changed = patch.statement.is_some()
                || patch.document.is_some()
                || patch.owner.is_some()
                || patch.links.is_some()
                || patch.info.is_some();
            if changed {
                updates.insert(0, SpecUpdate::Requirement(Crud::Update(patch)));
            }
            updates
        }
        // a deleted requirement comes back as a new one, with a new key, where it was if that
        // is still there
        (Kind::Requirement, Op::Removed) => {
            let statement: Option<String> = before("statement").and_then(|v| decode(&v));
            let place: Option<Place> = before("place").and_then(|v| decode(&v));
            let (Some(statement), Some(place)) = (statement, place) else {
                return Vec::new();
            };
            let place = match spec.level(place.level) {
                None => return Vec::new(),
                Some(_) if place.group.is_some_and(|g| !spec.groups().contains_key(&g)) => Place {
                    level: place.level,
                    group: None,
                },
                Some(_) => place,
            };
            let document = before("document")
                .and_then(|v| decode(&v))
                .unwrap_or_default();
            vec![SpecUpdate::Requirement(Crud::Add(NewRequirement {
                id: Uuid::new_v4(),
                statement,
                document,
                place,
                after: spec.members_of(place).last().copied(),
            }))]
        }
        (Kind::Group, Op::Changed) if spec.groups().contains_key(&id) => {
            let name: Option<String> = before("name").and_then(|v| decode(&v));
            name.map(|name| {
                SpecUpdate::Group(Crud::Update(GroupPatch {
                    id,
                    name: Some(name),
                    ..Default::default()
                }))
            })
            .into_iter()
            .collect()
        }
        _ => Vec::new(),
    }
}
// }}}

// SpecHistory {{{
#[component]
pub fn SpecHistory(spec: ShortId, item: Option<Uuid>) -> impl IntoView {
    let sync = use_sync();
    let entries = RwSignal::new(None::<Vec<Stored>>);
    let head = RwSignal::new(Vec::<u8>::new());
    let failed = RwSignal::new(false);
    // asked again whenever the spec changes, so a change made here shows
    let version = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref()?.specs().get(&spec).cloned())
    });
    Effect::new(move |_| {
        version.track();
        sync.link.track();
        sync.history(spec, move |found| match found {
            Some((all, chain)) => {
                entries.try_set(Some(all));
                head.try_set(chain);
                failed.try_set(false);
            }
            None => {
                failed.try_set(true);
            }
        });
    });
    let shown = Memo::new(move |_| {
        let mut all: Vec<Stored> = entries.get().unwrap_or_default();
        if let Some(item) = item {
            all.retain(|s| s.entry.touches(Some(item)));
            for s in &mut all {
                s.entry.changes.retain(|c| c.id == Some(item));
            }
        }
        all.reverse();
        all
    });
    let item_label = move || {
        let item = item?;
        sync.tenant.with(|t| {
            let s = t.as_ref()?.specs().get(&spec)?;
            s.requirements()
                .get(&item)
                .map(|r| format!("{} {}", r.key(), r.statement()))
                .or_else(|| s.groups().get(&item).map(|g| g.name().to_string()))
        })
    };
    // the changes in the order made, or by the event each was staged on
    let mode = RwSignal::new("made".to_string());
    view! {
        <div class="spechistory">
            <Show when=move || item.is_none() && version.with(|v| v.as_ref().is_some_and(|v| !v.events().is_empty()))>
                <div class="row">
                    <crate::ui::Segmented
                        value=mode
                        options=vec![("made", "As Made"), ("events", "By Event")]
                        on_change=Callback::new(move |v| mode.set(v))
                    />
                </div>
            </Show>
            <Show when=move || mode.get() == "events" && item.is_none()>
                <ByEvent id=spec spec=version />
            </Show>
            <Show when=move || mode.get() == "made" || item.is_some()>
            {move || item.map(|_| view! {
                <p class="historyfor">
                    "The history of "<strong>{item_label().unwrap_or_else(|| "a deleted item".to_string())}</strong>" · "
                    <a href=Route::Spec(spec, SpecTab::History, None).path()>"The whole spec's"</a>
                </p>
            })}
            <Show when=move || failed.get()>
                <p class="small">"The history could not be fetched. It comes once the link is back."</p>
            </Show>
            <Show when=move || entries.with(Option::is_none) && !failed.get()>
                <p class="loading">"Loading the history"</p>
            </Show>
            <ol class="entries">
                <For each=move || shown.get() key=|s| s.hash.clone() children=move |stored| {
                    view! { <EntryView spec=spec stored=stored /> }
                } />
            </ol>
            <Show when=move || head.with(|h| !h.is_empty())>
                <p class="small chainhead" title="The hash of the newest entry of every spec's history, which vouches for all before it">
                    "Chain head "{move || head.with(|h| hex(h))}
                </p>
            </Show>
            </Show>
        </div>
    }
}

/// Each event's staged changes, with what became of them
#[component]
fn ByEvent(id: ShortId, spec: Memo<Option<plinko::requirements::spec::Spec>>) -> impl IntoView {
    use plinko::requirements::timeline::Outcome;
    let groups = Memo::new(move |_| {
        spec.with(|s| {
            let Some(s) = s.as_ref() else {
                return Vec::new();
            };
            let ahead = s.projected(None);
            s.events()
                .iter()
                .map(|e| {
                    let changes: Vec<(String, String)> = e
                        .staged()
                        .iter()
                        .map(|c| {
                            let what =
                                crate::spec::timeline::describe_update(&ahead.spec, s, &c.update);
                            let stands = match c.outcome {
                                Some(Outcome::Made) => "Made",
                                Some(Outcome::Rejected) => "Rejected",
                                Some(Outcome::Lost) => "Lost",
                                None if ahead.lost.contains(&c.id) => "⚠ Can no longer be made",
                                None if ahead.met.iter().any(|(id, _)| *id == c.id) => {
                                    "⚠ Met by another change"
                                }
                                None => "Staged",
                            };
                            (what, stands.to_string())
                        })
                        .collect();
                    (
                        e.id(),
                        e.name().to_string(),
                        e.completed().is_some(),
                        changes,
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <ol class="entries">
            {move || groups.get().into_iter().map(|(event, name, done, changes)| {
                let empty = changes.is_empty();
                view! {
                    <li class="entry">
                        <header>
                            <a href=Route::Spec(id, SpecTab::Timeline, Some(event)).path()><strong>{name}</strong></a>
                            <span class="small">{if done { "Completed" } else { "Open" }}</span>
                        </header>
                        {empty.then(|| view! { <p class="small">"No changes staged on it."</p> })}
                        {changes.into_iter().map(|(what, stands)| view! {
                            <div class="change"><div class="changehead"><span>{what}</span><span class="small">{stands}</span></div></div>
                        }).collect_view()}
                    </li>
                }
            }).collect_view()}
        </ol>
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[component]
fn EntryView(spec: ShortId, stored: Stored) -> impl IntoView {
    let sync = use_sync();
    let entry = stored.entry;
    let who = sync
        .tenant
        .with_untracked(|t| {
            t.as_ref()?
                .users()
                .get(&entry.actor)
                .map(|u| u.name().to_string())
        })
        .unwrap_or_else(|| "Someone removed".to_string());
    let when = entry.time.format("%e %b %Y, %H:%M UTC").to_string();
    view! {
        <li class="entry">
            <header>
                <strong>{who}</strong>
                <span class="small">{when}</span>
            </header>
            {entry.changes.into_iter().map(|change| view! { <ChangeView spec=spec change=change /> }).collect_view()}
        </li>
    }
}

#[component]
fn ChangeView(spec: ShortId, change: Change) -> impl IntoView {
    let sync = use_sync();
    let change = StoredValue::new(change);
    let summary = move || {
        sync.tenant.with(|t| {
            let t = t.as_ref()?;
            let s = t.specs().get(&spec)?;
            change.with_value(|change| {
                let what = label(s, change);
                let did = match change.op {
                    Op::Added => "added",
                    Op::Changed => "changed",
                    Op::Removed => "deleted",
                };
                Some(format!("{what} {did}"))
            })
        })
    };
    let restorable = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let s = t.as_ref().and_then(|t| t.specs().get(&spec));
            s.is_some_and(|s| change.with_value(|c| !restoring(s, c).is_empty()))
        })
    });
    let restore = move |_| {
        let updates = sync.tenant.with_untracked(|t| {
            let s = t.as_ref().and_then(|t| t.specs().get(&spec))?;
            Some(change.with_value(|c| restoring(s, c)))
        });
        for update in updates.unwrap_or_default() {
            send(spec, update);
        }
    };
    let link = change.with_value(|c| match (c.kind, c.id) {
        (Kind::Requirement, Some(id)) => {
            Some(Route::Spec(spec, SpecTab::Requirements, Some(id)).path())
        }
        _ => None,
    });
    let op = change.with_value(|c| c.op);
    let shown: Vec<Field> = change.with_value(|c| {
        c.fields
            .iter()
            // what only says where it is among the others is left out
            .filter(|f| !matches!(f.name.as_str(), "id" | "order" | "next" | "members"))
            .filter(|f| op == Op::Changed || f.name != "key")
            .cloned()
            .collect()
    });
    view! {
        <div class="change" class:added=op == Op::Added class:removed=op == Op::Removed>
            <div class="changehead">
                {match link {
                    Some(href) => view! { <a href=href>{summary}</a> }.into_any(),
                    None => view! { <span>{summary}</span> }.into_any(),
                }}
                <Show when=move || restorable.get()>
                    <button type="button" class="plain" title="Put it back as it was before this, as a new change" on:click=restore>
                        {if op == Op::Removed { "Restore" } else { "Undo" }}
                    </button>
                </Show>
            </div>
            <dl class="fields">
                {shown.into_iter().map(|f| view! { <FieldView spec=spec field=f op=op /> }).collect_view()}
            </dl>
        </div>
    }
}

#[component]
fn FieldView(spec: ShortId, field: Field, op: Op) -> impl IntoView {
    let sync = use_sync();
    let name = field.name.clone();
    let body = if name == "document" {
        let before: String = decode(&field.before).unwrap_or_default();
        let after: String = decode(&field.after).unwrap_or_default();
        view! { <DocumentDiff before=before after=after /> }.into_any()
    } else {
        let text = |value: &Option<rmpv::Value>| {
            sync.tenant
                .with_untracked(|t| {
                    let t = t.as_ref()?;
                    let s = t.specs().get(&spec)?;
                    Some(said(s, t, &name, value))
                })
                .unwrap_or_default()
        };
        let (before, after) = (text(&field.before), text(&field.after));
        match op {
            Op::Added => view! { <span class="ins">{after}</span> }.into_any(),
            Op::Removed => view! { <span class="del">{before}</span> }.into_any(),
            Op::Changed => view! {
                <span class="del">{before}</span>" → "<span class="ins">{after}</span>
            }
            .into_any(),
        }
    };
    view! {
        <dt>{field.name}</dt>
        <dd>{body}</dd>
    }
}

/// A document's blocks, those taken out struck through in red and those put in green, with the
/// rest left out
#[component]
fn DocumentDiff(before: String, after: String) -> impl IntoView {
    let old: Vec<String> = markdown::blocks(&before)
        .into_iter()
        .map(|r| before[r].to_string())
        .collect();
    let new: Vec<String> = markdown::blocks(&after)
        .into_iter()
        .map(|r| after[r].to_string())
        .collect();
    let mut shown = Vec::new();
    for block in &old {
        if !new.contains(block) {
            shown.push(("del", block.clone()));
        }
    }
    for block in &new {
        if !old.contains(block) {
            shown.push(("ins", block.clone()));
        }
    }
    let kept = new.iter().filter(|b| old.contains(b)).count();
    view! {
        <div class="docdiff">
            {shown.into_iter().map(|(class, block)| view! {
                <div class=format!("docblock {class}") inner_html=markdown::html(&block)></div>
            }).collect_view()}
            {(kept > 0).then(|| view! { <span class="small">{format!("{kept} blocks the same")}</span> })}
        </div>
    }
}
// }}}
