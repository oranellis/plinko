//! A plan's settings page.

// modules {{{
use std::collections::HashSet;

use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::tenant_update::{PlanTenantUpdate, TenantUpdateType},
    planner::resources::{
        affinity::{BaseAffinity, NewAffinity},
        target::{NewTarget, TargetPatch},
        user::NewPlanUser,
    },
    planner::{items::dependency::PlanNode, plan::PlanSchedulerDataPatch, plan_update::PlanUpdate},
};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::{
    availability::{AffinityWindow, AvailabilityWindow},
    icons::{Icon, IconKind},
    model::{self, node_name},
    nav::{Availability, Route, navigate},
    ui::{
        Choice, Field, IconButton, Modal, Number, Picker, Select, Text, use_sync, window_listener,
    },
};
// }}}

// PlanSettings {{{
#[component]
pub fn PlanSettings(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let current = sync.tenant.with_untracked(|t| {
        t.as_ref()
            .and_then(|t| t.plans().get(&plan))
            .map(|p| p.scheduler_data().priority())
    });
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
    view! {
        <div class="people">
            <section>
                <h2>"Plan Settings"</h2>
                <Defaults plan=plan />
                <Field label="Priority (higher goes first when several plans want the same people)">
                    <Number value=priority on_input=Callback::new(move |n| priority.set(n)) />
                </Field>
                <button type="button" class="primary" on:click=save>"Save Priority"</button>
                <button type="button" on:click=move |_| hours.set(true)>
                    "Default Availability"
                </button>
                <Show when=move || hours.get()>
                    <AvailabilityWindow of=Availability::Plan(plan) on_close=Callback::new(move |()| hours.set(false)) />
                </Show>
            </section>
            <Targets plan=plan />
            <People plan=plan />
            <Affinities plan=plan />
            <Show when=move || sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin))>
                <section>
                    <h2>"Plan Management"</h2>
                    <button type="button" class="danger" on:click=move |_| deleting.set(true)>"Delete Plan"</button>
                </section>
            </Show>
            {move || deleting.get().then(|| {
                let name = sync.tenant.with_untracked(|t| {
                    t.as_ref().and_then(|t| t.plans().get(&plan)).map(|p| p.name().to_string())
                });
                let keep = Callback::new(move |()| deleting.set(false));
                window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
                    // a focused button in the dialog handles Enter itself
                    let on_button = ev
                        .target()
                        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                        .is_some_and(|t| t.closest(".modal button").ok().flatten().is_some());
                    if ev.key() == "Enter" && !ev.default_prevented() && !on_button {
                        ev.prevent_default();
                        remove.run(());
                    }
                });
                // closing the dialog any other way keeps the plan
                view! {
                    <Modal title=format!("Delete {}?", name.unwrap_or_default()) on_close=keep>
                        <div class="choices">
                            <button type="button" class="ctx" title="Keep it" aria-label="Keep it" on:click=move |_| keep.run(())>
                                <Icon kind=IconKind::Close size=40 />
                            </button>
                            <button type="button" class="ctx cancel" title="Delete it" aria-label="Delete it" on:click=move |_| remove.run(())>
                                <Icon kind=IconKind::Bin size=48 />
                            </button>
                        </div>
                    </Modal>
                }
            })}
        </div>
    }
    .into_any()
}
// }}}

// Defaults {{{
/// Where new items go and what they are linked to, changed as soon as picked
#[component]
fn Defaults(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let data = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let p = t.as_ref()?.plans().get(&plan)?;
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
    let groups = Signal::derive(move || {
        let top = Choice::new("", "The top level", "");
        let named = sync.tenant.with(|t| {
            let p = t.as_ref()?.plans().get(&plan)?;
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
        let offered = Signal::derive(move || {
            let taken: Vec<PlanNode> = data
                .get()
                .map(|d| d.1.into_iter().chain(d.2).map(|(n, _)| n).collect())
                .unwrap_or_default();
            sync.tenant
                .with(|t| {
                    let p = t.as_ref()?.plans().get(&plan)?;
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
            let found = sync.tenant.with_untracked(|t| {
                let p = t.as_ref()?.plans().get(&plan)?;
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

// Targets {{{
#[component]
fn Targets(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let targets = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let p = t.as_ref()?.plans().get(&plan)?;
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
    let choices = Signal::derive(move || {
        sync.tenant
            .with(|t| {
                let p = t.as_ref()?.plans().get(&plan)?;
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
        let node = sync.tenant.with_untracked(|t| {
            let p = t.as_ref()?.plans().get(&plan)?;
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
                <button type="button" on:click=add>"Add Target"</button>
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
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let p = t.plans().get(&plan)?;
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
    let members = Memo::new(move |_| named(true));
    let outside = Memo::new(move |_| named(false));
    let typed = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    crate::escape::on_escape(move || open.get(), Callback::new(move |()| open.set(false)));
    let offered = Memo::new(move |_| {
        let typed = typed.get();
        let mut found: Vec<(i32, (Uuid, String))> = outside
            .get()
            .into_iter()
            .filter_map(|p| {
                let score = match typed.trim().is_empty() {
                    true => Some(0),
                    false => crate::fuzzy::score(&typed, &p.1),
                };
                score.map(|score| (score, p))
            })
            .collect();
        // best first, keeping the names in order between equals
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found.into_iter().map(|(_, p)| p).collect::<Vec<_>>()
    });
    let add = move |id: Uuid| {
        sync.plan(plan, PlanUpdate::User(Crud::Add(NewPlanUser { id })));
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
                <For each=move || members.get() key=|m| m.clone() children=move |(id, name)| {
                    let label = format!("Take {name} off the plan");
                    // delete takes off whoever has focus here, as the cross does
                    view! {
                        <span class="facetile" on:keydown=move |ev| {
                            if matches!(ev.key().as_str(), "Delete" | "Backspace") {
                                ev.prevent_default();
                                sync.plan(plan, PlanUpdate::User(Crud::Remove(id)));
                            }
                        }>
                            <crate::person::FaceButton id=id name=name size=36 />
                            <button type="button" class="untie" title=label.clone() aria-label=label on:click=move |_| {
                                sync.plan(plan, PlanUpdate::User(Crud::Remove(id)));
                            }>"✕"</button>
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
                <input
                    type="text"
                    class="search"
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

// Affinities {{{
#[component]
fn Affinities(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let all = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let p = t.as_ref()?.plans().get(&plan)?;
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
        sync.tenant.with(|t| {
            let p = t.as_ref().and_then(|t| t.plans().get(&plan));
            p.map_or(0, |p| {
                let on = |others: &HashSet<Uuid>, base: BaseAffinity| {
                    others.contains(&id) || base.affinity() == Some(id)
                };
                let tasks = p
                    .tasks()
                    .values()
                    .filter(|i| on(i.affinities(), i.base_affinity()));
                let delays = p.plan_delays().values();
                let delays = delays.filter(|i| on(i.affinities(), i.base_affinity()));
                let buffers = p.plan_buffers().values();
                let buffers = buffers.filter(|i| on(i.affinities(), i.base_affinity()));
                tasks.count() + delays.count() + buffers.count()
            })
        })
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
