//! A plan's settings page.

// modules {{{

use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::tenant::Tenant,
    multitenancy::tenant_update::{PlanTenantUpdate, TenantUpdateType},
    planner::resources::{
        affinity::NewAffinity,
        target::{NewTarget, TargetPatch},
    },
    planner::{
        items::{dependency::PlanNode, task::Worker},
        plan::{DefaultWorker, PlanSchedulerDataPatch},
        plan_update::PlanUpdate,
    },
};
use uuid::Uuid;

use crate::{
    availability::{AffinityWindow, AvailabilityWindow},
    icons::IconKind,
    keyscope::{Table, doc, marked},
    model::{self, node_name},
    nav::{Availability, Route, navigate},
    ui::{Choice, Field, IconButton, KeyBadge, KeyLabel, Number, Picker, Select, Text, use_sync},
};
// }}}

// keys {{{
pub static SETTINGS_KEYS: Table = Table {
    name: "A plan's settings",
    rows: &[
        marked(&["u"], "Make the plan public, or private"),
        marked(
            &["j"],
            "Join the plan, or join it by name when a group put you in",
        ),
        marked(
            &["o"],
            "Give the plan hours of its own, or have it follow the tenant's",
        ),
        marked(&["h"], "Edit its own hours"),
        marked(&["r"], "Reset its own hours to a copy of the tenant's"),
        marked(&["i"], "Type its priority"),
        marked(&["s"], "Save its priority"),
        marked(&["a"], "Add the target picked"),
        marked(&["/"], "Find someone to add to the plan"),
        doc(&["escape"], "Close the settings, back to the chart"),
    ],
    parent: None,
    leave: None,
};
// }}}

// SettingsPane {{{
/// A plan's settings over the right of its chart, the rest of the chart greyed and closing them
/// when clicked
#[component]
pub fn SettingsPane(plan: ShortId, on_close: Callback<()>) -> impl IntoView {
    // a mode of the page, so the keys of every tab still work from it
    let scope = crate::keyscope::Scope::new(crate::keyscope::Kind::Mode, || true, on_close);
    crate::keyscope::provide(scope);
    let sync = use_sync();
    let name = move || {
        sync.with_plan(plan, |p| Some(p.name().to_string()))
            .unwrap_or_default()
    };
    view! {
        <div class="settingsover">
            <div class="settingsrest" on:click=move |_| on_close.run(())></div>
            <div class="settingspanel">
                <div class="bar">
                    <h1>{name}</h1>
                    <IconButton kind=IconKind::Close label="Close" on_click=on_close />
                </div>
                <PlanSettings plan=plan />
            </div>
        </div>
    }
}
// }}}

// PlanSettings {{{
#[component]
pub fn PlanSettings(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let current = sync.with_plan_untracked(plan, |p| Some(p.scheduler_data().priority()));
    let Some(priority) = current else {
        return view! { <p>"This plan is gone."</p> }.into_any();
    };
    let hours = RwSignal::new(false);
    let priority = RwSignal::new(i64::from(priority));
    let save = move |_| {
        let patch = PlanSchedulerDataPatch {
            priority: Some(priority.get_untracked().clamp(-1000, 1000) as i32),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::SchedulerData(patch));
    };
    let deleting = RwSignal::new(false);
    let remove = Callback::new(move |()| {
        deleting.set(false);
        sync.send(TenantUpdateType::Plan(PlanTenantUpdate::Remove(plan)));
        navigate(Route::Plans);
    });
    crate::keyscope::listen_page((), |_| Some(&SETTINGS_KEYS));
    view! {
        <div class="people">
            <section>
                <h2>"Plan Settings"</h2>
                <Defaults plan=plan />
                <Field label="Priority (higher goes first when several plans want the same people)" key='i'>
                    <Number value=priority on_input=Callback::new(move |n| priority.set(n)) />
                </Field>
                <button type="button" class="primary" data-key="s" on:click=save><KeyLabel text="Save Priority" key='S' /></button>
                <PlanHours plan=plan editing=hours />
                <Show when=move || hours.get()>
                    <AvailabilityWindow of=Availability::Plan(plan) on_close=Callback::new(move |()| hours.set(false)) />
                </Show>
            </section>
            <Membership plan=plan />
            <Targets plan=plan />
            <People plan=plan />
            <PlanGroups plan=plan />
            <Affinities plan=plan />
            <Show when=move || sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin))>
                <section>
                    <h2>"Plan Management"</h2>
                    <button type="button" class="danger" on:click=move |_| deleting.set(true)>"Delete Plan"</button>
                </section>
            </Show>
            {move || deleting.get().then(|| {
                let name = sync.with_plan_untracked(plan, |p| Some(p.name().to_string()));
                view! {
                    <crate::ui::ConfirmDelete what=name.unwrap_or_default() on_delete=remove on_keep=Callback::new(move |()| deleting.set(false)) />
                }
            })}
        </div>
    }
    .into_any()
}
// }}}

// PlanHours {{{
/// The tenant's hours, which the plan follows, or its own
#[component]
fn PlanHours(plan: ShortId, editing: RwSignal<bool>) -> impl IntoView {
    let sync = use_sync();
    let own = Memo::new(move |_| {
        sync.with_plan(plan, |p| Some(!p.follows_tenant()))
            .unwrap_or(false)
    });
    let differ = Memo::new(move |_| {
        sync.with_tenant_plan(plan, |t, p| Some(p.own_hours() != t.default_schedule()))
            .unwrap_or(false)
    });
    let set = move |on: bool| sync.plan(plan, PlanUpdate::OwnHours(on));
    view! {
        <Field label="Hours">
            <label class="check">
                <crate::ui::Toggle on=own on_change=Callback::new(set) label="Own hours" key=("o", &SETTINGS_KEYS) />
                {move || match own.get() {
                    true => "Its own hours, which the tenant's holidays and changes do not reach",
                    false => "The tenant's hours, changed in Tenant Settings for every plan that follows them. Its own are kept for when it uses them again.",
                }}
            </label>
        </Field>
        <div class="row">
            <Show when=move || own.get()>
                <button type="button" data-key="h" on:click=move |_| editing.set(true)><KeyLabel text="Edit Its Hours" key='H' /></button>
            </Show>
            <button
                type="button"
                disabled=move || !differ.get()
                title="Its own hours become a copy of the tenant's"
                on:click=move |_| sync.plan(plan, PlanUpdate::ResetHours)
                data-key="r"
            ><KeyLabel text="Reset to Tenant Hours" key='R' /></button>
        </div>
    }
}
// }}}

// Membership {{{
/// How someone is in a plan: by name, through its groups, both, or not at all
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    Out,
    Named,
    Grouped,
    Both,
}

impl Place {
    fn of(tenant: &Tenant, plan: &ShortId, user: &Uuid) -> Self {
        let users = tenant.plans().get(plan).map(|p| p.users());
        match users
            .and_then(|u| u.get(user))
            .map(|u| (u.explicit(), u.enrolled()))
        {
            None => Place::Out,
            Some((true, true)) => Place::Both,
            Some((true, false)) => Place::Named,
            Some((false, _)) => Place::Grouped,
        }
    }
}

/// The names of the plan's groups that put `user` in it, joined for a sentence
fn groups_of(tenant: &Tenant, plan: &ShortId, user: &Uuid) -> String {
    let groups = tenant.groups_bringing_in(plan, user);
    let names: Vec<String> = groups
        .iter()
        .map(|g| crate::forms::group_name(tenant, g))
        .collect();
    names.join(", ")
}

/// Whether everyone may see the plan, and leaving it or joining it, by name when a group already
/// put you in
#[component]
fn Membership(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let me = Memo::new(move |_| sync.me.with(|m| m.as_ref().map(|m| (m.id, m.admin))));
    let public = Memo::new(move |_| sync.with_plan(plan, |p| Some(p.public())).unwrap_or(false));
    let place = Memo::new(move |_| {
        let Some((me, _)) = me.get() else {
            return (Place::Out, String::new());
        };
        sync.tenant.with(|t| {
            t.as_ref().map_or((Place::Out, String::new()), |t| {
                (Place::of(t, &plan, &me), groups_of(t, &plan, &me))
            })
        })
    });
    let admin = move || me.get().is_some_and(|(_, admin)| admin);
    let leave = move |_| {
        let Some((me, admin)) = me.get_untracked() else {
            return;
        };
        let named_only = place.get_untracked().0 == Place::Named;
        sync.plan(plan, PlanUpdate::leave(me));
        // a private plan goes out of sight with it, unless a group keeps you in
        if named_only && !admin && !public.get_untracked() {
            navigate(Route::Plans);
        }
    };
    let join = move |_| crate::plans::join(sync, plan);
    view! {
        <section>
            <h2>"Visibility"</h2>
            <label class="check">
                <crate::ui::Toggle
                    on=public
                    on_change=Callback::new(move |on: bool| sync.plan(plan, PlanUpdate::Public(on)))
                    label="Public"
                    key=("u", &SETTINGS_KEYS)
                />
                {move || match public.get() {
                    true => "Public: everyone can see this plan and join it",
                    false => "Private: only its people, and admins, can see it",
                }}
            </label>
            // `me`, through `admin`, before `place`, which is made from it (see AGENTS.md)
            {move || match (admin(), place.get()) {
                (_, (Place::Named, _)) => view! {
                    <p class="small">"Leaving hands your work on its tasks to placeholders."</p>
                    <button type="button" on:click=leave>"Leave Plan"</button>
                }.into_any(),
                (_, (Place::Both, groups)) => view! {
                    <p class="small">{format!("You are in this plan by name and through {groups}. Leaving by name keeps you in through the group, and your work with you.")}</p>
                    <button type="button" on:click=leave>"Leave (explicit)"</button>
                }.into_any(),
                (_, (Place::Grouped, groups)) => view! {
                    <p class="small">{format!("You are in this plan through {groups}. Joining by name keeps you in if the group is taken off.")}</p>
                    <button type="button" class="primary" data-key="j" on:click=join><KeyLabel text="Join (explicit)" key='J' /></button>
                }.into_any(),
                (admin, (Place::Out, _)) => view! {
                    <p class="small">{if admin { "You are not in this plan, though as an admin you can change it." } else { "You are not in this plan." }}</p>
                    <button type="button" class="primary" data-key="j" on:click=join><KeyLabel text="Join Plan" key='J' /></button>
                }.into_any(),
            }}
        </section>
    }
}
// }}}

// Defaults {{{
/// Where new items go and what they are linked to, changed as soon as picked
#[component]
fn Defaults(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let data = Memo::new(move |_| {
        sync.with_plan(plan, |p| {
            let named = |nodes: &[PlanNode]| -> Vec<(PlanNode, String)> {
                nodes.iter().map(|n| (*n, node_name(p, *n))).collect()
            };
            let d = p.scheduler_data();
            Some((
                d.default_group(),
                named(d.default_dependencies()),
                named(d.default_dependents()),
            ))
        })
    });
    // tried on a copy first, so a refusal says why instead of being sent
    let change = move |patch: PlanSchedulerDataPatch| {
        let tried = sync.tenant.with_untracked(|t| {
            let mut p = t.as_ref()?.plans().get(&plan)?.clone();
            Some(p.apply_update(PlanUpdate::SchedulerData(patch.clone())))
        });
        match tried {
            Some(Ok(())) => sync.plan(plan, PlanUpdate::SchedulerData(patch)),
            Some(Err(_)) => sync.notice.set(Some(
                "That would make a loop for every new item, so it was not added".to_string(),
            )),
            None => {}
        }
    };
    // memos, so their lists are made again only when they change, not on every update
    let groups = Memo::new(move |_| {
        let top = Choice::new("", "The top level", "");
        let named = sync.with_plan(plan, |p| {
            let mut named: Vec<Choice> = model::nodes(p)
                .into_iter()
                .filter(|n| matches!(n, PlanNode::TaskGroup(_)))
                .map(|n| Choice::new(n.id().to_string(), node_name(p, n), ""))
                .collect();
            named.sort_by(|a, b| a.label.cmp(&b.label).then(a.value.cmp(&b.value)));
            Some(named)
        });
        std::iter::once(top)
            .chain(named.unwrap_or_default())
            .collect::<Vec<_>>()
    });
    let group = Signal::derive(move || {
        data.get()
            .and_then(|d| d.0)
            .map(|g| g.to_string())
            .unwrap_or_default()
    });
    let pick_group = Callback::new(move |v: String| {
        change(PlanSchedulerDataPatch {
            default_group: Some(v.parse::<Uuid>().ok()),
            ..Default::default()
        });
    });
    let list = move |after: bool| {
        Signal::derive(move || {
            data.get()
                .map(|d| if after { d.2 } else { d.1 })
                .unwrap_or_default()
        })
    };
    let set = move |after: bool, nodes: Vec<PlanNode>| {
        change(match after {
            false => PlanSchedulerDataPatch {
                default_dependencies: Some(nodes),
                ..Default::default()
            },
            true => PlanSchedulerDataPatch {
                default_dependents: Some(nodes),
                ..Default::default()
            },
        });
    };
    let links = move |after: bool, label: &'static str| {
        let listed = list(after);
        let offered = Memo::new(move |_| {
            let taken: Vec<PlanNode> = data
                .get()
                .map(|d| d.1.into_iter().chain(d.2).map(|(n, _)| n).collect())
                .unwrap_or_default();
            sync.with_plan(plan, |p| {
                let mut named: Vec<Choice> = model::nodes(p)
                    .into_iter()
                    .filter(|n| !taken.contains(n))
                    .map(|n| Choice::new(n.id().to_string(), node_name(p, n), ""))
                    .collect();
                named.sort_by(|a, b| a.label.cmp(&b.label).then(a.value.cmp(&b.value)));
                Some(named)
            })
            .unwrap_or_default()
        });
        let add = Callback::new(move |v: String| {
            let mut nodes: Vec<PlanNode> =
                listed.get_untracked().into_iter().map(|(n, _)| n).collect();
            let found = sync.with_plan_untracked(plan, |p| {
                model::nodes(p)
                    .into_iter()
                    .find(|n| n.id().to_string() == v)
            });
            if let Some(node) = found {
                nodes.push(node);
                set(after, nodes);
            }
        });
        view! {
            <Field label=label>
                <div class="defaultlinks">
                    <For each=move || listed.get() key=|n| n.clone() children=move |(node, name)| {
                        let remove = move |_| {
                            let nodes = listed.get_untracked().into_iter().map(|(n, _)| n).filter(|n| *n != node).collect();
                            set(after, nodes);
                        };
                        view! {
                            <span class="chip">
                                {name}
                                <button type="button" class="plain" aria-label="Take it off" on:click=remove>"✕"</button>
                            </span>
                        }
                    } />
                    <Picker value=Signal::stored(String::new()) choices=offered on_change=add placeholder="+ Add an item" />
                </div>
            </Field>
        }
    };
    view! {
        <DefaultWorkerField plan=plan />
        <Field label="New items go in">
            <Picker value=group choices=groups on_change=pick_group placeholder="The top level" />
        </Field>
        {links(false, "New items wait for")}
        {links(true, "New items are waited for by")}
        <p class="small">
            "Items added there take these links in order, leaving out any "
            "that would make a loop."
        </p>
    }
}
// }}}

// DefaultWorkerField {{{
/// Who a new task asks for: whoever makes it, a placeholder, a person in the plan, or a
/// collection picked in its window
#[component]
fn DefaultWorkerField(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let now = Memo::new(move |_| {
        sync.with_plan(plan, |p| Some(p.scheduler_data().default_worker().clone()))
            .unwrap_or_default()
    });
    let value = Signal::derive(move || match now.get() {
        DefaultWorker::Creator => "creator".to_string(),
        DefaultWorker::Placeholder => "placeholder".to_string(),
        DefaultWorker::Chosen(w) => crate::forms::worker_value(&w),
    });
    let choices = Memo::new(move |_| {
        let mut choices = vec![
            Choice::new("creator", "Whoever makes the task", ""),
            Choice::new("placeholder", "A placeholder", "ghost"),
        ];
        sync.tenant.with(|t| {
            let Some(t) = t else {
                return;
            };
            // the collection chosen, to show it, then a way to choose another
            if let DefaultWorker::Chosen(w @ Worker::Collection(_)) = now.get() {
                let label = format!("Collection: {}", crate::forms::worker_label(t, &w));
                choices.push(Choice::new(crate::forms::worker_value(&w), label, ""));
            }
            choices.push(Choice::new("collection", "A collection…", ""));
            let Some(p) = t.plans().get(&plan) else {
                return;
            };
            let mut people: Vec<Choice> = p
                .users()
                .keys()
                .map(|id| {
                    let w = Worker::User(*id);
                    Choice::new(
                        crate::forms::worker_value(&w),
                        crate::forms::worker_label(t, &w),
                        "",
                    )
                })
                .collect();
            people.sort_by(|a, b| a.label.cmp(&b.label));
            choices.extend(people);
        });
        choices
    });
    let collecting = RwSignal::new(false);
    let set = move |worker: DefaultWorker| {
        let patch = PlanSchedulerDataPatch {
            default_worker: Some(worker),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::SchedulerData(patch));
    };
    let pick = Callback::new(move |v: String| match v.as_str() {
        "creator" => set(DefaultWorker::Creator),
        "placeholder" => set(DefaultWorker::Placeholder),
        "collection" => collecting.set(true),
        other => {
            if let Some(w) = crate::forms::parse_worker(other) {
                set(DefaultWorker::Chosen(w));
            }
        }
    });
    view! {
        <Field label="New tasks are worked by">
            <Picker value=value choices=choices on_change=pick placeholder="A placeholder" />
        </Field>
        <Show when=move || collecting.get()>
            <crate::collection::CollectionWindow
                plan=plan
                start=match now.get_untracked() {
                    DefaultWorker::Chosen(Worker::Collection(c)) => Some(c),
                    _ => None,
                }
                on_pick=Callback::new(move |c| {
                    collecting.set(false);
                    set(DefaultWorker::Chosen(Worker::Collection(c)));
                })
                on_close=Callback::new(move |()| collecting.set(false))
            />
        </Show>
    }
}
// }}}

// Targets {{{
#[component]
fn Targets(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let targets = Memo::new(move |_| {
        sync.with_plan(plan, |p| {
            let mut targets: Vec<(Uuid, String, i64)> = p
                .targets()
                .iter()
                .map(|(id, t)| (*id, node_name(p, t.node()), i64::from(t.priority())))
                .collect();
            targets.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            Some(targets)
        })
        .unwrap_or_default()
    });
    let choices = Memo::new(move |_| {
        sync.with_plan(plan, |p| {
            let mut named: Vec<(String, String)> = model::nodes(p)
                .into_iter()
                .map(|n| (format!("{}", n.id()), node_name(p, n)))
                .collect();
            named.sort_by(|a, b| a.1.cmp(&b.1));
            Some(named)
        })
        .unwrap_or_default()
    });
    let adding = RwSignal::new(String::new());
    let add = move |_| {
        let chosen = adding.get_untracked();
        let node = sync.with_plan_untracked(plan, |p| {
            model::nodes(p)
                .into_iter()
                .find(|n| n.id().to_string() == chosen)
        });
        if let Some(node) = node {
            let new = NewTarget {
                id: Uuid::nil(),
                node,
                priority: 0,
            };
            sync.plan(plan, PlanUpdate::Target(Crud::Add(new)));
        }
    };
    view! {
        <section>
            <h2>"Scheduler Target"</h2>
            <p class="small">
                "A target is something the scheduler brings as early as it can, like a launch milestone. "
                "A plan with none is scheduled to finish as early as it can overall."
            </p>
            <For each=move || targets.get() key=|t| t.clone() children=move |(id, name, priority)| {
                let value = RwSignal::new(priority);
                view! {
                    <div class="row">
                        <strong>{name}</strong>
                        <span class="small">"priority"</span>
                        <Number value=value on_input=Callback::new(move |n| value.set(n)) />
                        <button type="button" on:click=move |_| {
                            let patch = TargetPatch { id, priority: Some(value.get_untracked().clamp(-1000, 1000) as i32), ..Default::default() };
                            sync.plan(plan, PlanUpdate::Target(Crud::Update(patch)));
                        }>"Set"</button>
                        <button type="button" class="plain" aria-label="Remove target" on:click=move |_| {
                            sync.plan(plan, PlanUpdate::Target(Crud::Remove(id)));
                        }>"✕"</button>
                    </div>
                }
            } />
            <div class="row">
                <Select
                    value=adding
                    options=Signal::derive(move || {
                        let mut all = vec![(String::new(), "Pick an item".to_string())];
                        all.extend(choices.get());
                        all
                    })
                    on_change=Callback::new(move |v| adding.set(v))
                />
                <button type="button" data-key="a" on:click=add><KeyLabel text="Add Target" key='A' /></button>
            </div>
        </section>
    }
}
// }}}

// People {{{
#[component]
fn People(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let named = move |inside: bool| {
        sync.with_tenant_plan(plan, |t, p| {
            let mut people: Vec<(Uuid, String)> = t
                .users()
                .iter()
                .filter(|(id, _)| p.users().contains_key(id) == inside)
                .map(|(id, u)| (*id, u.name().to_string()))
                .collect();
            people.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            Some(people)
        })
        .unwrap_or_default()
    };
    // with how each is in, and the groups that put them in
    let members = Memo::new(move |_| {
        let named = named(true);
        sync.tenant.with(|t| {
            let Some(t) = t else {
                return Vec::new();
            };
            let place = |id: &Uuid| (Place::of(t, &plan, id), groups_of(t, &plan, id));
            named
                .into_iter()
                .map(|(id, name)| (id, name, place(&id)))
                .collect::<Vec<_>>()
        })
    });
    let outside = Memo::new(move |_| named(false));
    let typed = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Own,
        move || open.get(),
        Callback::new(move |()| open.set(false)),
    );
    let offered = Memo::new(move |_| {
        typed.with(|typed| outside.with(|all| crate::fuzzy::ranked(typed, all, |p| &p.1)))
    });
    let add = move |id: Uuid| {
        sync.plan(plan, PlanUpdate::join(id));
        typed.set(String::new());
    };
    let adder = NodeRef::<leptos::html::Div>::new();
    crate::ui::window_listener("pointerdown", move |ev: web_sys::PointerEvent| {
        use wasm_bindgen::JsCast;
        let at = ev.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
        let within = adder
            .try_get_untracked()
            .flatten()
            .is_some_and(|a| a.contains(at.as_ref()));
        if !within {
            open.try_set(false);
        }
    });
    view! {
        <section>
            <h2>"People"</h2>
            <p class="small">"Who works on this plan. A task can ask for one of them, or for a collection of them by group and tags."</p>
            <div class="faces planpeople">
                <For each=move || members.get() key=|m| m.clone() children=move |(id, name, (place, groups))| {
                    // someone in only through a group stays until the group is taken off
                    let removable = matches!(place, Place::Named | Place::Both);
                    let (label, through) = match place {
                        Place::Both => (format!("Take {name} off by name, leaving them in through {groups}"), Some(groups)),
                        Place::Grouped => (String::new(), Some(groups)),
                        _ => (format!("Take {name} off the plan"), None),
                    };
                    let remove = move || sync.plan(plan, PlanUpdate::leave(id));
                    // delete takes off whoever has focus here, as the cross does
                    view! {
                        <span class="facetile" class:bygroup=through.is_some() title=through.map(|g| format!("In through {g}")) on:keydown=move |ev| {
                            if removable && matches!(ev.key().as_str(), "Delete" | "Backspace") {
                                ev.prevent_default();
                                remove();
                            }
                        }>
                            <crate::person::FaceButton id=id name=name size=36 />
                            {removable.then(|| view! {
                                <button type="button" class="untie" title=label.clone() aria-label=label on:click=move |_| remove()>"✕"</button>
                            })}
                        </span>
                    }
                } />
            </div>
            // the people page's cards are what is offered, fewer as more is typed
            <div
                class="addpeople"
                node_ref=adder
                // tabbing away closes it; a click lets go of focus, so it is closed by a press
                // elsewhere instead
                on:focusout=move |ev| {
                    use wasm_bindgen::JsCast;
                    let Some(to) = ev.related_target().and_then(|t| t.dyn_into::<web_sys::Node>().ok()) else {
                        return;
                    };
                    let within = adder.try_get_untracked().flatten().is_some_and(|a| a.contains(Some(&to)));
                    if !within {
                        open.try_set(false);
                    }
                }
            >
                <KeyBadge key="/" of=&SETTINGS_KEYS />
                <input
                    type="text"
                    class="search"
                    data-key="/"
                    placeholder="Add someone to the plan…"
                    prop:value=move || typed.get()
                    on:focus=move |_| open.set(true)
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        open.set(true);
                    }
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            ev.prevent_default();
                            if let Some((id, _)) = offered.with(|o| o.first().cloned()) {
                                add(id);
                            }
                        }
                    }
                />
                <Show when=move || open.get()>
                    <ul class="pickcards">
                        <For each=move || offered.get() key=|p| p.clone() children=move |(id, name)| view! {
                            <li>
                                <button type="button" class="pickcard" title=format!("Add {name} to the plan") on:click=move |_| add(id)>
                                    <crate::person::Face id=id name=name.clone() size=30 />
                                    <strong>{name.clone()}</strong>
                                </button>
                            </li>
                        } />
                    </ul>
                    <Show when=move || offered.with(Vec::is_empty)>
                        <p class="small warn">{move || if outside.with(Vec::is_empty) { "No other users available" } else { "Nobody else matches" }}</p>
                    </Show>
                </Show>
            </div>
        </section>
    }
}
// }}}

// PlanGroups {{{
/// The tenant groups the plan takes in, whose people and the people of the groups below them are
/// in it for as long as it does
#[component]
fn PlanGroups(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let named = move |inside: bool| {
        sync.with_tenant_plan(plan, |t, p| {
            let mut groups: Vec<Choice> = t
                .user_groups()
                .keys()
                .filter(|id| p.groups().contains(id) == inside)
                .map(|id| Choice::new(id.to_string(), crate::forms::group_name(t, id), ""))
                .collect();
            groups.sort_by(|a, b| a.label.cmp(&b.label).then(a.value.cmp(&b.value)));
            Some(groups)
        })
        .unwrap_or_default()
    };
    let taken = Memo::new(move |_| named(true));
    let offered = Memo::new(move |_| named(false));
    let set = move |value: &str, on: bool| {
        if let Ok(id) = value.parse::<Uuid>() {
            sync.plan(plan, PlanUpdate::Group(id, on));
        }
    };
    view! {
        <section>
            <h2>"Groups"</h2>
            <p class="small">
                "Everyone in these groups, and in the groups below them, is in the plan, as is "
                "anyone put in them later. Taking a group off hands the work of those it brought "
                "in to placeholders, except for anyone also added by name."
            </p>
            <div class="defaultlinks">
                <For each=move || taken.get() key=|g| g.value.clone() children=move |group| {
                    let value = group.value.clone();
                    view! {
                        <span class="chip">
                            {group.label}
                            <button type="button" class="plain" aria-label="Take the group off" on:click=move |_| set(&value, false)>"✕"</button>
                        </span>
                    }
                } />
                <Picker
                    value=Signal::stored(String::new())
                    choices=offered
                    on_change=Callback::new(move |v: String| set(&v, true))
                    placeholder="+ Add a group"
                />
            </div>
        </section>
    }
}
// }}}

// Affinities {{{
#[component]
fn Affinities(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let all = Memo::new(move |_| {
        sync.with_plan(plan, |p| {
            let mut all: Vec<(Uuid, String)> = p
                .affinities()
                .iter()
                .map(|(id, a)| (*id, a.name().to_string()))
                .collect();
            all.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
            Some(all)
        })
        .unwrap_or_default()
    });
    let name = RwSignal::new(String::new());
    let editing = RwSignal::new(None::<Uuid>);
    // how many items each is on, as a default or turned on
    let used = move |id: Uuid| {
        sync.with_plan(plan, |p| {
            let items = crate::model::nodes(p).into_iter();
            Some(
                items
                    .filter_map(|n| p.item_affinities(n))
                    .filter(|a| a.uses(id))
                    .count(),
            )
        })
        .unwrap_or(0)
    };
    view! {
        <section>
            <h2>"Days work may be done on"</h2>
            <p class="small">"Give a task, delay or buffer one of these, as its default affinity or turned on, and it only takes the days the calendar allows."</p>
            <form class="row" on:submit=move |ev| {
                ev.prevent_default();
                let text = name.get_untracked();
                if !text.trim().is_empty() {
                    sync.plan(plan, PlanUpdate::Affinity(Crud::Add(NewAffinity { id: Uuid::nil(), name: text.trim().to_string() })));
                    name.set(String::new());
                }
            }>
                <Text value=name on_input=Callback::new(move |v| name.set(v)) placeholder="Client meeting days" />
                <button type="submit">"Add"</button>
            </form>
            <div class="board affinityboard">
                <For each=move || all.get() key=|a| a.clone() children=move |(id, label)| {
                    view! {
                        <div class="box">
                            <header>
                                <strong title=label.clone()>{label.clone()}</strong>
                                <span class="actions-right">
                                    <IconButton kind=IconKind::Close label="Remove" on_click=Callback::new(move |()| {
                                        sync.plan(plan, PlanUpdate::Affinity(Crud::Remove(id)));
                                    }) />
                                </span>
                            </header>
                            <span class="small">{move || match used(id) {
                                0 => "Nothing uses it".to_string(),
                                1 => "1 item uses it".to_string(),
                                n => format!("{n} items use it"),
                            }}</span>
                            <button type="button" class="quiet" on:click=move |_| editing.set(Some(id))>"Edit calendar ›"</button>
                        </div>
                    }
                } />
            </div>
        </section>
               {move || editing.get().map(|id| view! {
            <AffinityWindow plan=plan affinity=id on_close=Callback::new(move |()| editing.set(None)) />
        })}
    }
}
// }}}
