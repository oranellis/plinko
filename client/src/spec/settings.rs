//! A spec's settings: its name, who sees and edits it, its levels and their rules, the rules of
//! its groups, and the descriptors it pins.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::tenant_update::TenantUpdateType,
    requirements::{
        spec::{Access, Bin, Overrides, Rule, Rules, Who},
        update::{GroupPatch, LevelPatch, NewLevel, Scope, SpecTenantUpdate, SpecUpdate},
    },
};
use uuid::Uuid;

use crate::{
    keyscope::{Table, doc, marked},
    nav::{Route, navigate},
    specs::{ACCESS, access_about, access_of, access_value},
    ui::{Choice, Field, KeyLabel, Picker, Segmented, Text, use_sync},
};
// }}}

// keys {{{
pub static SPEC_SETTINGS_KEYS: Table = Table {
    name: "A spec's settings",
    rows: &[
        marked(&["n"], "Type the spec's name"),
        marked(&["s"], "Save its name and description"),
        marked(&["l"], "Add a level at the bottom"),
        marked(&["d"], "Pin a descriptor of people for the spec"),
        doc(&["tab"], "Move between the settings"),
    ],
    parent: None,
    leave: None,
};
// }}}

/// Sends an update to a spec
pub fn send(spec: ShortId, update: SpecUpdate) {
    use_sync().send(TenantUpdateType::Spec(SpecTenantUpdate::Update(
        spec,
        Box::new(update),
    )));
}

// SpecSettings {{{
#[component]
pub fn SpecSettings(spec: ShortId) -> impl IntoView {
    let sync = use_sync();
    let with_spec = move |f: &dyn Fn(&plinko::requirements::spec::Spec) -> String| {
        sync.tenant
            .with_untracked(|t| t.as_ref()?.specs().get(&spec).map(f))
            .unwrap_or_default()
    };
    let name = RwSignal::new(with_spec(&|s| s.name().to_string()));
    let description = RwSignal::new(with_spec(&|s| s.description().to_string()));
    let me = move || {
        sync.me
            .with(|m| m.as_ref().map(|m| m.id))
            .unwrap_or_default()
    };
    let whole = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                Some(t.edits_spec(t.specs().get(&spec)?, &me()))
            })
            .unwrap_or(false)
    });
    let access = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref()?.specs().get(&spec).map(|s| s.access()))
            .unwrap_or_default()
    });
    let save = move |_| {
        let (n, d) = (name.get_untracked(), description.get_untracked());
        let (was_name, was_description) = (
            with_spec(&|s| s.name().to_string()),
            with_spec(&|s| s.description().to_string()),
        );
        if n != was_name {
            send(spec, SpecUpdate::Rename(n));
        }
        if d != was_description {
            send(spec, SpecUpdate::Describe(d));
        }
    };
    let deleting = RwSignal::new(false);
    let remove = Callback::new(move |()| {
        deleting.set(false);
        sync.send(TenantUpdateType::Spec(SpecTenantUpdate::Remove(spec)));
        navigate(Route::Specs);
    });
    crate::keyscope::listen_page((), |_| Some(&SPEC_SETTINGS_KEYS));
    view! {
        <div class="people specsettings" class:readonly=move || !whole.get()>
            <Show when=move || !whole.get()>
                <p class="small">"Only the spec's editors change its settings."</p>
            </Show>
            <section>
                <h2>"Spec"</h2>
                <Field label="Name" key='n'>
                    <Text value=name on_input=Callback::new(move |v| name.set(v)) />
                </Field>
                <Field label="Description">
                    <textarea
                        prop:value=move || description.get()
                        on:input=move |ev| description.set(event_target_value(&ev))
                    ></textarea>
                </Field>
                <button type="button" class="primary" data-key="s" disabled=move || !whole.get() on:click=save>
                    <KeyLabel text="Save" key='S' />
                </button>
            </section>
            <section>
                <h2>"Who Sees It"</h2>
                <Segmented
                    value=Signal::derive(move || access_value(access.get()).to_string())
                    options=ACCESS.to_vec()
                    on_change=Callback::new(move |v: String| send(spec, SpecUpdate::Access(access_of(&v))))
                />
                <p class="small">{move || access_about(access_value(access.get()))}</p>
                <BinEditor spec=spec scope=Scope::Spec editors=false greyed=Signal::derive(move || access.get() != Access::Private) label="Viewers" />
                <BinEditor spec=spec scope=Scope::Spec editors=true greyed=Signal::derive(move || access.get() == Access::Public) label="Editors" />
            </section>
            <Levels spec=spec />
            <GroupRules spec=spec />
            <Descriptors spec=spec />
            <Show when=move || whole.get()>
                <section>
                    <h2>"Spec Management"</h2>
                    <button type="button" class="danger" on:click=move |_| deleting.set(true)>"Delete Spec"</button>
                </section>
            </Show>
            {move || deleting.get().then(|| view! {
                <crate::ui::ConfirmDelete what=with_spec(&|s| s.name().to_string()) on_delete=remove on_keep=Callback::new(move |()| deleting.set(false)) />
            })}
        </div>
    }
}
// }}}

// BinEditor {{{
/// The people and groups in a bin, each with a cross to take them out, and a list to add more
#[component]
pub fn BinEditor(
    spec: ShortId,
    scope: Scope,
    editors: bool,
    #[prop(into)] greyed: Signal<bool>,
    label: &'static str,
) -> impl IntoView {
    let sync = use_sync();
    let bin = move |s: &plinko::requirements::spec::Spec| -> Option<Bin> {
        match (scope, editors) {
            (Scope::Spec, true) => Some(s.editors().clone()),
            (Scope::Spec, false) => Some(s.viewers().clone()),
            (Scope::Level(id), _) => s.level(id).map(|l| l.editors().clone()),
            (Scope::Group(id), _) => s.groups().get(&id).map(|g| g.editors().clone()),
        }
    };
    let held = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let bin = bin(t.specs().get(&spec)?)?;
                let users = bin.users.iter().map(|id| {
                    let name = t.users().get(id).map_or("Gone", |u| u.name());
                    (Who::User(*id), name.to_string())
                });
                let groups = bin.groups.iter().map(|id| {
                    let name = t.user_groups().get(id).map_or("Gone", |g| g.name());
                    (Who::Group(*id), format!("{name} (group)"))
                });
                let mut all: Vec<(Who, String)> = users.chain(groups).collect();
                all.sort_by(|a, b| a.1.cmp(&b.1));
                Some(all)
            })
            .unwrap_or_default()
    });
    // below the spec, only those who see it
    let offered = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let s = t.specs().get(&spec)?;
                let bin = bin(s)?;
                let below = scope != Scope::Spec;
                let users = t
                    .users()
                    .iter()
                    .filter(|(id, _)| !bin.users.contains(id) && (!below || t.sees_spec(s, id)))
                    .map(|(id, u)| Choice::new(format!("u{id}"), u.name(), ""));
                let in_spec =
                    |g: &Uuid| s.viewers().groups.contains(g) || s.editors().groups.contains(g);
                let groups = t
                    .user_groups()
                    .iter()
                    .filter(|(id, _)| {
                        !bin.groups.contains(id)
                            && (!below || s.access() != Access::Private || in_spec(id))
                    })
                    .map(|(id, g)| {
                        Choice::new(format!("g{id}"), format!("{} (group)", g.name()), "")
                    });
                let mut all: Vec<Choice> = users.chain(groups).collect();
                all.sort_by(|a, b| a.label.cmp(&b.label));
                Some(all)
            })
            .unwrap_or_default()
    });
    let set = move |who: Who, present: bool| {
        send(
            spec,
            SpecUpdate::Bin {
                scope,
                editors,
                who,
                present,
            },
        )
    };
    let add = move |value: String| {
        let who = match value.split_at(1) {
            ("u", id) => id.parse().ok().map(Who::User),
            ("g", id) => id.parse().ok().map(Who::Group),
            _ => None,
        };
        if let Some(who) = who {
            set(who, true);
        }
    };
    view! {
        <div class="bin" class:greyed=move || greyed.get()>
            <span class="binlabel">{label}</span>
            <div class="defaultlinks">
                <For each=move || held.get() key=|h| h.clone() children=move |(who, name)| view! {
                    <span class="chip">
                        {name}
                        <button type="button" class="plain" aria-label="Take out" on:click=move |_| set(who, false)>"✕"</button>
                    </span>
                } />
                <Picker
                    value=Signal::stored(String::new())
                    choices=offered
                    on_change=Callback::new(add)
                    placeholder="+ Add someone or a group"
                />
            </div>
        </div>
    }
}
// }}}

// rules {{{
pub const RULES: [(&str, &str); 3] = [
    ("own", "By itself"),
    ("below", "By what it links down to"),
    ("both", "By both"),
];

/// A group's choices: its level's rule, or one of its own
const GROUP_RULES: [(&str, &str); 4] = [
    ("level", "As its level"),
    ("own", "By itself"),
    ("below", "By what it links down to"),
    ("both", "By both"),
];

pub fn rule_value(rule: Rule) -> &'static str {
    match rule {
        Rule::Own => "own",
        Rule::Below => "below",
        Rule::Both => "both",
    }
}

pub fn rule_of(value: &str) -> Rule {
    match value {
        "below" => Rule::Below,
        "both" => Rule::Both,
        _ => Rule::Own,
    }
}
// }}}

// Levels {{{
#[derive(Clone, PartialEq)]
struct LevelRow {
    id: Uuid,
    name: String,
    prefix: String,
    rules: Rules,
    empty: bool,
    above: Option<Option<Uuid>>,
    below: Option<Uuid>,
}

#[component]
fn Levels(spec: ShortId) -> impl IntoView {
    let sync = use_sync();
    let rows = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let s = t.as_ref()?.specs().get(&spec)?;
                let levels = s.levels();
                let rows = levels.iter().enumerate().map(|(i, l)| LevelRow {
                    id: l.id(),
                    name: l.name().to_string(),
                    prefix: l.prefix().to_string(),
                    rules: l.rules(),
                    empty: l.members().is_empty(),
                    // moving up goes below the one two above, or to the top
                    above: match i {
                        0 => None,
                        1 => Some(None),
                        i => Some(Some(levels[i - 2].id())),
                    },
                    below: levels.get(i + 1).map(|l| l.id()),
                });
                Some(rows.collect::<Vec<_>>())
            })
            .unwrap_or_default()
    });
    let adding = RwSignal::new(String::new());
    let add = move || {
        let name = adding.get_untracked();
        if name.trim().is_empty() {
            return;
        }
        let last = rows.with_untracked(|r| r.last().map(|l| l.id));
        let prefix: String = name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .filter(|c| c.is_alphanumeric())
            .chain(name.chars().filter(|c| c.is_alphanumeric()).skip(1))
            .take(3)
            .collect::<String>()
            .to_uppercase();
        let new = NewLevel {
            id: Uuid::new_v4(),
            name,
            prefix: if prefix.is_empty() {
                "R".to_string()
            } else {
                prefix
            },
            after: last,
        };
        send(spec, SpecUpdate::Level(Crud::Add(new)));
        adding.set(String::new());
    };
    let patch = move |id: Uuid, f: &dyn Fn(&mut LevelPatch)| {
        let mut patch = LevelPatch {
            id,
            ..Default::default()
        };
        f(&mut patch);
        send(spec, SpecUpdate::Level(Crud::Update(patch)));
    };
    view! {
        <section>
            <h2>"Levels"</h2>
            <p class="small">
                "From the top down, as Customer > System > Subsystem > Component. A requirement "
                "links only down to lower levels. Its key starts with its level's prefix."
            </p>
            <ol class="levels">
                <For each=move || rows.get() key=|r| (r.id, r.name.clone(), r.prefix.clone(), r.rules, r.empty, r.above, r.below) children=move |row| {
                    let id = row.id;
                    let name = RwSignal::new(row.name.clone());
                    let prefix = RwSignal::new(row.prefix.clone());
                    let rules = row.rules;
                    let above = row.above;
                    let below = row.below;
                    view! {
                        <li class="levelrow">
                            <div class="levelnames">
                                <Text value=name on_input=Callback::new(move |v| name.set(v)) />
                                <Text value=prefix on_input=Callback::new(move |v| prefix.set(v)) />
                                <button type="button" on:click=move |_| patch(id, &|p| {
                                    p.name = Some(name.get_untracked());
                                    p.prefix = Some(prefix.get_untracked());
                                })>"Save"</button>
                                <button type="button" class="plain" title="Move up" disabled=above.is_none() on:click=move |_| {
                                    if let Some(after) = above {
                                        patch(id, &|p| p.after = Some(after));
                                    }
                                }>"↑"</button>
                                <button type="button" class="plain" title="Move down" disabled=below.is_none() on:click=move |_| {
                                    if let Some(after) = below {
                                        patch(id, &|p| p.after = Some(Some(after)));
                                    }
                                }>"↓"</button>
                                <button type="button" class="plain" title="Delete the level, once it is empty" disabled=!row.empty on:click=move |_| {
                                    send(spec, SpecUpdate::Level(Crud::Remove(id)));
                                }>"✕"</button>
                            </div>
                            <Field label="Satisfied">
                                <Segmented
                                    value=Signal::stored(rule_value(rules.satisfaction).to_string())
                                    options=RULES.to_vec()
                                    on_change=Callback::new(move |v: String| patch(id, &|p| p.rules = Some(Rules { satisfaction: rule_of(&v), ..rules })))
                                />
                            </Field>
                            <label class="check">
                                <crate::ui::Toggle
                                    on=rules.lock_baselined
                                    on_change=Callback::new(move |on| patch(id, &|p| p.rules = Some(Rules { lock_baselined: on, ..rules })))
                                    label="Locked once baselined"
                                />
                                "What is baselined changes only through an event of the timeline"
                            </label>
                            <BinEditor spec=spec scope=Scope::Level(id) editors=true greyed=Signal::stored(false) label="Editors of the level" />
                        </li>
                    }
                } />
            </ol>
            <div class="row">
                <input
                    type="text"
                    placeholder="New level, as System Requirements"
                    data-key="l"
                    prop:value=move || adding.get()
                    on:input=move |ev| adding.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); add(); }
                />
                <button type="button" on:click=move |_| add()>"Add Level"</button>
            </div>
        </section>
    }
}
// }}}

// GroupRules {{{
#[derive(Clone, PartialEq)]
struct GroupRow {
    id: Uuid,
    name: String,
    level: String,
    rules: Overrides,
}

/// Each group's own rules, where they differ from its level's, and its editors
#[component]
fn GroupRules(spec: ShortId) -> impl IntoView {
    let sync = use_sync();
    let rows = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let s = t.as_ref()?.specs().get(&spec)?;
                let mut rows: Vec<(usize, GroupRow)> = s
                    .groups()
                    .values()
                    .map(|g| {
                        let level = s.level(g.place().level);
                        let depth = s.depth(g.place().level).unwrap_or(0);
                        (
                            depth,
                            GroupRow {
                                id: g.id(),
                                name: g.name().to_string(),
                                level: level.map(|l| l.name().to_string()).unwrap_or_default(),
                                rules: g.rules(),
                            },
                        )
                    })
                    .collect();
                rows.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
                Some(rows.into_iter().map(|(_, r)| r).collect::<Vec<_>>())
            })
            .unwrap_or_default()
    });
    let set = move |id: Uuid, rules: Overrides| {
        let patch = GroupPatch {
            id,
            rules: Some(rules),
            ..Default::default()
        };
        send(spec, SpecUpdate::Group(Crud::Update(patch)));
    };
    view! {
        <Show when=move || rows.with(|r| !r.is_empty())>
            <section>
                <h2>"Groups"</h2>
                <p class="small">"A group follows its level, or the group it is in, unless it has rules of its own."</p>
                <ul class="levels">
                    <For each=move || rows.get() key=|r| (r.id, r.name.clone(), r.rules) children={
                        move |row| {
                            let id = row.id;
                            let rules = row.rules;
                            let value = rules.satisfaction.map_or("level", rule_value).to_string();
                            view! {
                                <li class="levelrow">
                                    <strong>{row.name.clone()}</strong>
                                    <span class="small">{row.level.clone()}</span>
                                    <Field label="Satisfied">
                                        <Segmented
                                            value=Signal::stored(value)
                                            options=GROUP_RULES.to_vec()
                                            on_change=Callback::new(move |v: String| {
                                                let satisfaction = (v != "level").then(|| rule_of(&v));
                                                set(id, Overrides { satisfaction, ..rules });
                                            })
                                        />
                                    </Field>
                                    <BinEditor spec=spec scope=Scope::Group(id) editors=true greyed=Signal::stored(false) label="Editors of the group" />
                                </li>
                            }
                        }
                    } />
                </ul>
            </section>
        </Show>
    }
}
// }}}

// Descriptors {{{
#[component]
fn Descriptors(spec: ShortId) -> impl IntoView {
    let sync = use_sync();
    let pinned = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let s = t.as_ref()?.specs().get(&spec)?;
                Some(s.descriptors().iter().cloned().collect::<Vec<_>>())
            })
            .unwrap_or_default()
    });
    let tenant_wide = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                Some(
                    t.as_ref()?
                        .descriptors()
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default()
    });
    let typed = RwSignal::new(String::new());
    let pin = move || {
        let text = typed.get_untracked();
        if !text.trim().is_empty() {
            send(spec, SpecUpdate::Pin(text, true));
            typed.set(String::new());
        }
    };
    view! {
        <section>
            <h2>"Descriptors"</h2>
            <p class="small">
                "What people listed on a requirement are to it, as the letters of RACI. Those "
                "pinned here are offered first in this spec, after the tenant's own."
            </p>
            <div class="defaultlinks">
                <For each=move || tenant_wide.get() key=|d| d.clone() children=move |d| view! {
                    <span class="chip tenantwide" title="Set for the whole tenant, in its settings">{d}</span>
                } />
                <For each=move || pinned.get() key=|d| d.clone() children=move |d| {
                    let unpin = d.clone();
                    view! {
                        <span class="chip">
                            {d}
                            <button type="button" class="plain" aria-label="Unpin" on:click=move |_| send(spec, SpecUpdate::Pin(unpin.clone(), false))>"✕"</button>
                        </span>
                    }
                } />
            </div>
            <div class="row">
                <input
                    type="text"
                    placeholder="Pin a descriptor, as Responsible"
                    data-key="d"
                    prop:value=move || typed.get()
                    on:input=move |ev| typed.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); pin(); }
                />
                <button type="button" on:click=move |_| pin()>"Pin"</button>
            </div>
        </section>
    }
}
// }}}
