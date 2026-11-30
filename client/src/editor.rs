//! Saving a draft, and the workers card. Only changed fields are sent, so two people editing
//! different fields of an item do not undo each other.

// modules {{{
use std::collections::{HashMap, HashSet};

use leptos::prelude::*;
use plinko::{
    availability::workload::Workload,
    common::{crud::Crud, short_id::ShortId},
    planner::items::{
        dependency::PlanNode,
        milestone::{Milestone, MilestonePatch, NewMilestone},
        plan_buffer::{NewPlanBuffer, PlanBuffer, PlanBufferPatch},
        plan_delay::{NewPlanDelay, PlanDelay, PlanDelayPatch},
        task::{Assignee, Collection, NewTask, Task, TaskPatch, Worker},
        task_group::{NewTaskGroup, TaskGroup, TaskGroupPatch},
    },
    planner::{plan::Plan, plan_update::PlanUpdate, resources::affinity::BaseAffinity},
    protocol::Created,
};
use uuid::Uuid;

use crate::{
    draft::{Draft, NEW_DAYS},
    forms,
    icons::{Icon, IconKind},
    sync::Sync,
    ui::{Choice, Hours, List, Picker, use_sync},
};
// }}}

// helpers {{{
fn read<R>(plan: ShortId, f: impl FnOnce(&Plan) -> Option<R>) -> Option<R> {
    let sync = use_sync();
    sync.tenant.with(|t| f(t.as_ref()?.plans().get(&plan)?))
}

fn changed<T: PartialEq>(old: &T, new: T) -> Option<T> {
    (*old != new).then_some(new)
}

fn retarget(update: PlanUpdate, id: Uuid) -> PlanUpdate {
    match update {
        PlanUpdate::Task(Crud::Update(p)) => PlanUpdate::Task(Crud::Update(TaskPatch { id, ..p })),
        PlanUpdate::Milestone(Crud::Update(p)) => {
            PlanUpdate::Milestone(Crud::Update(MilestonePatch { id, ..p }))
        }
        PlanUpdate::PlanBuffer(Crud::Update(p)) => {
            PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch { id, ..p }))
        }
        PlanUpdate::PlanDelay(Crud::Update(p)) => {
            PlanUpdate::PlanDelay(Crud::Update(PlanDelayPatch { id, ..p }))
        }
        PlanUpdate::TaskGroup(Crud::Update(p)) => {
            PlanUpdate::TaskGroup(Crud::Update(TaskGroupPatch { id, ..p }))
        }
        other => other,
    }
}

/// For a new item, compared against what adding it gives. Dependents are not the item's to
/// change; see `Draft::dependent_updates`.
fn patch(plan: &Plan, draft: &Draft) -> Option<PlanUpdate> {
    let (id, parent, name) = (draft.node.id(), draft.parent, draft.name.clone());
    let dependencies = draft.dependencies.clone();
    let days = |least: u32| draft.duration.unwrap_or(least).clamp(least, 3650);
    Some(match draft.node {
        PlanNode::Task(_) => {
            let old = match draft.new {
                true => Task::from(NewTask { id, name, parent }),
                false => plan.tasks().get(&id)?.clone(),
            };
            let allocations: HashMap<Worker, Workload> = draft
                .allocations
                .iter()
                .filter_map(|(w, h)| Some((w.clone(), Workload::new(*h).ok()?)))
                .collect();
            // actual workers are kept only for those still allocated
            let kept: HashMap<Worker, Assignee> = old
                .actual_workers()
                .iter()
                .filter(|(worker, _)| allocations.contains_key(worker))
                .map(|(w, a)| (w.clone(), *a))
                .collect();
            let state = old.persistent_state();
            PlanUpdate::Task(Crud::Update(TaskPatch {
                id,
                name: changed(&old.name().to_string(), draft.name.clone()),
                parent: changed(&old.parent(), parent),
                duration: changed(&old.duration(), days(1)),
                time_constraint: changed(&old.time_constraint(), draft.constraint),
                dependencies: changed(old.dependencies(), dependencies),
                allocations: changed(old.allocations(), allocations),
                affinities: changed(old.affinities(), draft.affinities.clone()),
                base_affinity: changed(&old.base_affinity(), draft.base),
                actual_workers: changed(old.actual_workers(), kept),
                persistent_state: changed(&state, draft.dates(state)),
            }))
        }
        PlanNode::Milestone(_) => {
            let old = match draft.new {
                true => Milestone::from(NewMilestone { id, name, parent }),
                false => plan.milestones().get(&id)?.clone(),
            };
            PlanUpdate::Milestone(Crud::Update(MilestonePatch {
                id,
                name: changed(&old.name().to_string(), draft.name.clone()),
                parent: changed(&old.parent(), parent),
                time_constraint: changed(&old.time_constraint(), draft.constraint.constraint),
                dependencies: changed(old.dependencies(), dependencies),
                persistent_state: None,
            }))
        }
        PlanNode::TaskGroup(_) => {
            let old = match draft.new {
                true => TaskGroup::from(NewTaskGroup { id, name, parent }),
                false => plan.task_groups().get(&id)?.clone(),
            };
            PlanUpdate::TaskGroup(Crud::Update(TaskGroupPatch {
                id,
                name: changed(&old.name().to_string(), draft.name.clone()),
                dependencies: changed(old.dependencies(), dependencies),
                parent: changed(&old.parent(), parent),
                time_constraint: changed(&old.time_constraint(), draft.constraint),
            }))
        }
        PlanNode::PlanBuffer(_) => {
            let made = NewPlanBuffer {
                id,
                parent,
                duration: NEW_DAYS,
            };
            let old = match draft.new {
                true => PlanBuffer::from(made),
                false => plan.plan_buffers().get(&id)?.clone(),
            };
            PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch {
                id,
                parent: changed(&old.parent(), parent),
                dependencies: changed(old.dependencies(), dependencies),
                set_start_day: None,
                duration: changed(old.duration(), days(0)),
                affinities: changed(old.affinities(), draft.affinities.clone()),
                base_affinity: changed(&old.base_affinity(), draft.base),
            }))
        }
        PlanNode::PlanDelay(_) => {
            // a delay with no name is shown by how long it is
            let named = Some(name).filter(|n| !n.trim().is_empty());
            let made = NewPlanDelay {
                id,
                name: named.clone(),
                parent,
                duration: NEW_DAYS,
            };
            let old = match draft.new {
                true => PlanDelay::from(made),
                false => plan.plan_delays().get(&id)?.clone(),
            };
            PlanUpdate::PlanDelay(Crud::Update(PlanDelayPatch {
                id,
                name: changed(&old.name().map(str::to_string), named),
                parent: changed(&old.parent(), parent),
                dependencies: changed(old.dependencies(), dependencies),
                duration: changed(old.duration(), days(0)),
                affinities: changed(old.affinities(), draft.affinities.clone()),
                base_affinity: changed(&old.base_affinity(), draft.base),
            }))
        }
    })
}

/// A new item is added first, and the rest is retargeted to the id it was given
pub fn save(sync: Sync, plan: ShortId, draft: &Draft) {
    let found = sync
        .tenant
        .with_untracked(|t| patch(t.as_ref()?.plans().get(&plan)?, draft));
    let Some(patch) = found else {
        return;
    };
    let (draft, node) = (draft.clone(), draft.node);
    let adding = draft.new.then(|| draft.adding());
    let finish = move |node: PlanNode| {
        sync.plan(plan, retarget(patch, node.id()));
        let waiting = sync.tenant.with_untracked(|t| {
            let plan = t.as_ref()?.plans().get(&plan)?;
            Some(draft.dependent_updates(plan, node))
        });
        for update in waiting.unwrap_or_default() {
            sync.plan(plan, update);
        }
    };
    match adding {
        None => finish(node),
        Some(adding) => sync.plan_then(plan, adding, move |created| {
            if let Some(Created::Item(id)) = created {
                finish(node.node_type().node(id));
            }
        }),
    }
}

/// Rejoins what was around the item once it is gone
pub fn remove_item(sync: Sync, plan: ShortId, node: PlanNode) {
    let updates = sync
        .tenant
        .with_untracked(|t| Some(t.as_ref()?.plans().get(&plan)?.removal(node)))
        .unwrap_or_else(|| vec![PlanUpdate::remove(node)]);
    for update in updates {
        sync.plan(plan, update);
    }
}
// }}}

// staffable {{{
pub const UNSTAFFABLE: &str =
    "Nobody works a task twice, and these workers can't each have someone of their own";

/// Whether the draft's workers can each have a different person, as saving them needs; workers
/// left as they were are not checked again
pub fn staffable(sync: Sync, plan: ShortId, draft: &Draft) -> bool {
    let PlanNode::Task(id) = draft.node else {
        return true;
    };
    sync.tenant.with_untracked(|t| {
        let Some((t, p)) = t.as_ref().and_then(|t| Some((t, t.plans().get(&plan)?))) else {
            return true;
        };
        let asked: Vec<&Worker> = draft.allocations.iter().map(|(w, _)| w).collect();
        let saved = p.tasks().get(&id).map(|task| {
            let mut was: Vec<&Worker> = task.allocations().keys().collect();
            let mut now = asked.clone();
            was.sort_by_key(|w| forms::worker_value(w));
            now.sort_by_key(|w| forms::worker_value(w));
            was == now
        });
        saved == Some(true) && !draft.new || t.staffable(p, asked)
    })
}
// }}}

// WorkersWindow {{{
/// The draft's workers and hours, for a task, and its affinities, for a task, delay or buffer
#[component]
pub fn WorkersWindow(
    plan: ShortId,
    draft: RwSignal<Option<Draft>>,
    /// The keyboard row, while the keys are on the card
    cursor: RwSignal<Option<usize>>,
    /// A row whose worker list should open
    open_row: RwSignal<Option<usize>>,
    /// Set to open the window that adds workers by collection
    collect: RwSignal<bool>,
    /// Whether the keys are on the affinities
    affine: RwSignal<bool>,
    /// Whether the window that picks the default affinity is open
    pick_base: RwSignal<bool>,
) -> impl IntoView {
    let start = draft.get_untracked();
    let task = start
        .as_ref()
        .is_some_and(|d| matches!(d.node, PlanNode::Task(_)));
    let allocations = RwSignal::new(
        start
            .as_ref()
            .map(|d| d.allocations.clone())
            .unwrap_or_default(),
    );
    let affinities = RwSignal::new(start.map(|d| d.affinities).unwrap_or_default());
    // keyboard changes to the draft flow in, and changes made here flow back
    Effect::new(move |_| {
        let asked = draft.with(|d| d.as_ref().map(|d| d.allocations.clone()));
        if let Some(asked) = asked.filter(|a| allocations.with_untracked(|was| was != a)) {
            allocations.set(asked);
        }
    });
    Effect::new(move |_| {
        let (asked, allowed) = (allocations.get(), affinities.get());
        let same = draft.with_untracked(|d| {
            d.as_ref()
                .is_none_or(|d| d.allocations == asked && d.affinities == allowed)
        });
        if !same {
            draft.update(|d| {
                if let Some(d) = d {
                    (d.allocations, d.affinities) = (asked, allowed);
                }
            });
        }
    });
    view! {
        <div class="workerwin fadein" class:keys=move || cursor.with(Option::is_some) on:click=|ev| ev.stop_propagation()>
            {task.then(|| view! { <Workers plan=plan allocations=allocations cursor=cursor open_row=open_row collect=collect /> })}
            <BaseField plan=plan draft=draft open=pick_base workers=cursor keys=affine />
            <Affinities plan=plan chosen=affinities keys=affine workers=cursor label=if task { "Additional Affinities" } else { "Affinity" } />
        </div>
    }
}

/// What the default affinity is called
pub fn base_name(plan: &Plan, base: BaseAffinity) -> String {
    match base {
        BaseAffinity::PlanDefault => "Plan default".to_string(),
        BaseAffinity::AllDays => "All days".to_string(),
        BaseAffinity::Affinity(id) => plan
            .affinities()
            .get(&id)
            .map_or_else(|| "Removed".to_string(), |a| a.name().to_string()),
    }
}

/// The default affinity, which opens a window to change it
#[component]
fn BaseField(
    plan: ShortId,
    draft: RwSignal<Option<Draft>>,
    open: RwSignal<bool>,
    workers: RwSignal<Option<usize>>,
    keys: RwSignal<bool>,
) -> impl IntoView {
    let base =
        Signal::derive(move || draft.with(|d| d.as_ref().map(|d| d.base).unwrap_or_default()));
    let name =
        Signal::derive(move || read(plan, |p| Some(base_name(p, base.get()))).unwrap_or_default());
    let pick = Callback::new(move |to: BaseAffinity| {
        open.set(false);
        draft.update(|d| {
            if let Some(d) = d {
                d.base = to;
            }
        });
    });
    view! {
        <div class="field basefield">
            <span title="The days it always keeps to, as well as the days of any affinity turned on below">
                <crate::ui::KeyLabel
                    text="Default Affinity"
                    key='d'
                    lit=Signal::derive(move || workers.get().is_some() && !keys.get())
                />
            </span>
            <button type="button" class="picker" on:click=move |_| open.set(true)>
                <span>{move || name.get()}</span>
                <span class="chevron">"▾"</span>
            </button>
        </div>
        {move || open.get().then(|| view! {
            // on the body, as the card is a layer under the editor's bar
            <leptos::portal::Portal>
                <BaseWindow plan=plan current=base.get_untracked() on_pick=pick on_close=Callback::new(move |()| open.set(false)) />
            </leptos::portal::Portal>
        })}
    }
}

/// Picks the default affinity: the plan's default days, every day, or one of the plan's
#[component]
fn BaseWindow(
    plan: ShortId,
    current: BaseAffinity,
    on_pick: Callback<BaseAffinity>,
    on_close: Callback<()>,
) -> impl IntoView {
    let all: Vec<(BaseAffinity, String, &'static str)> = read(plan, |p| {
        let mut own: Vec<(BaseAffinity, String, &'static str)> = p
            .affinities()
            .iter()
            .map(|(id, a)| (BaseAffinity::Affinity(*id), a.name().to_string(), ""))
            .collect();
        own.sort_by(|a, b| a.1.cmp(&b.1));
        let built_in = [
            (
                BaseAffinity::PlanDefault,
                "The days the plan's default hours have hours",
            ),
            (BaseAffinity::AllDays, "Every day, weekends too"),
        ];
        let built_in = built_in.map(|(b, about)| (b, base_name(p, b), about));
        Some(built_in.into_iter().chain(own).collect())
    })
    .unwrap_or_default();
    let typed = RwSignal::new(String::new());
    let shown = Memo::new(move |_| {
        let typed = typed.get();
        if typed.trim().is_empty() {
            return all.clone();
        }
        let mut found: Vec<(i32, (BaseAffinity, String, &'static str))> = all
            .iter()
            .filter_map(|a| Some((crate::fuzzy::score(&typed, &a.1)?, a.clone())))
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found.into_iter().map(|(_, a)| a).collect()
    });
    let at =
        RwSignal::new(shown.with_untracked(|s| s.iter().position(|a| a.0 == current).unwrap_or(0)));
    let search = NodeRef::<leptos::html::Input>::new();
    let list = NodeRef::<leptos::html::Div>::new();
    request_animation_frame(move || {
        if let Some(input) = search.try_get_untracked().flatten() {
            let _ = input.focus();
        }
    });
    let reveal = move || {
        request_animation_frame(move || {
            // gone if the key closed the window
            let row = list
                .try_get_untracked()
                .flatten()
                .and_then(|l| l.query_selector(".row.cursor").ok().flatten());
            if let Some(row) = row {
                row.scroll_into_view_with_bool(false);
            }
        });
    };
    let on_key = move |ev: web_sys::KeyboardEvent| {
        let count = shown.with(Vec::len);
        match ev.key().as_str() {
            "ArrowDown" => at.update(|i| *i = (*i + 1).min(count.saturating_sub(1))),
            "ArrowUp" => at.update(|i| *i = i.saturating_sub(1)),
            "Enter" => {
                if let Some(base) = shown.with(|s| s.get(at.get_untracked()).map(|a| a.0)) {
                    on_pick.run(base);
                }
            }
            _ => return,
        }
        ev.prevent_default();
        ev.stop_propagation();
        reveal();
    };
    view! {
        <crate::ui::Modal title="Default Affinity" on_close=on_close>
            <div class="basewin">
                <input
                    type="text"
                    class="search"
                    placeholder="Search affinities…"
                    node_ref=search
                    prop:value=move || typed.get()
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        at.set(0);
                    }
                    on:keydown=on_key
                />
                <div class="list" node_ref=list>
                    {move || shown.get().into_iter().enumerate().map(|(i, (base, name, about))| view! {
                        <button
                            type="button"
                            class="row"
                            class:cursor=move || at.get() == i
                            class:on=base == current
                            tabindex="-1"
                            on:click=move |_| on_pick.run(base)
                            on:pointerenter=move |_| at.set(i)
                        >
                            <span>{name}</span>
                            <span class="small">{about}</span>
                        </button>
                    }).collect_view()}
                    <Show when=move || shown.with(Vec::is_empty)>
                        <p class="none">"No affinity matches"</p>
                    </Show>
                </div>
            </div>
        </crate::ui::Modal>
    }
}

/// Yourself when you are in the plan, then the first person in it not yet allocated
pub fn next_worker(sync: Sync, plan: ShortId, asked: &[(Worker, u8)]) -> Option<Worker> {
    let me = sync.me.get_untracked().map(|m| Worker::User(m.id));
    let options = sync
        .tenant
        .with_untracked(|t| Some(worker_options_of(t.as_ref()?, plan)))
        .unwrap_or_default();
    let people: Vec<Worker> = options
        .into_iter()
        .filter_map(|(v, _)| forms::parse_worker(&v))
        .filter(|w| *w != Worker::Placeholder)
        .collect();
    let taken = |w: &Worker| asked.iter().any(|(x, _)| x == w);
    me.filter(|m| people.contains(m))
        .into_iter()
        .chain(people.iter().cloned())
        .find(|w| !taken(w))
}

fn worker_options(plan: ShortId) -> Signal<Vec<(String, String)>> {
    let sync = use_sync();
    Signal::derive(move || {
        sync.tenant
            .with(|t| t.as_ref().map(|t| worker_options_of(t, plan)))
            .unwrap_or_default()
    })
}

/// The placeholder and the plan's people. Untracked.
fn worker_options_of(
    t: &plinko::multitenancy::tenant::Tenant,
    plan: ShortId,
) -> Vec<(String, String)> {
    let mut options = vec![("placeholder".to_string(), "Placeholder".to_string())];
    let Some(p) = t.plans().get(&plan) else {
        return options;
    };
    let mut named: Vec<(String, String)> = p
        .users()
        .keys()
        .map(|id| {
            let name = t.users().get(id).map_or("Someone", |u| u.name());
            (forms::worker_value(&Worker::User(*id)), name.to_string())
        })
        .collect();
    named.sort_by(|a, b| a.1.cmp(&b.1));
    options.extend(named);
    options
}

#[component]
fn Workers(
    plan: ShortId,
    allocations: RwSignal<Vec<(Worker, u8)>>,
    cursor: RwSignal<Option<usize>>,
    open_row: RwSignal<Option<usize>>,
    collect: RwSignal<bool>,
) -> impl IntoView {
    let named = worker_options(plan);
    let sync = use_sync();
    // the collection window, for a new row or the row it changes
    let collecting = RwSignal::new(None::<Option<usize>>);
    let staffed = Memo::new(move |_| {
        let asked = allocations.get();
        sync.tenant.with(|t| {
            let Some((t, p)) = t.as_ref().and_then(|t| Some((t, t.plans().get(&plan)?))) else {
                return true;
            };
            t.staffable(p, asked.iter().map(|(w, _)| w))
        })
    });
    Effect::new(move |_| {
        if collect.get() {
            collect.set(false);
            collecting.set(Some(None));
        }
    });
    // a collection row opens the window where a person's row opens its list
    Effect::new(move |_| {
        let Some(i) = open_row.get() else {
            return;
        };
        let collection =
            allocations.with_untracked(|a| matches!(a.get(i), Some((Worker::Collection(_), _))));
        if collection {
            open_row.set(None);
            collecting.set(Some(Some(i)));
        }
    });
    let picked = Callback::new(move |c: Collection| {
        let row = collecting.get_untracked().flatten();
        collecting.set(None);
        let worker = Worker::Collection(c);
        let elsewhere = allocations.with_untracked(|a| {
            a.iter()
                .enumerate()
                .any(|(j, (w, _))| *w == worker && Some(j) != row)
        });
        if elsewhere {
            sync.notice.set(Some(
                "The task already asks for that collection".to_string(),
            ));
            return;
        }
        allocations.update(|a| match row.and_then(|i| a.get_mut(i)) {
            Some(at) => at.0 = worker,
            None => a.push((worker, 4)),
        });
    });
    // the list shows three rows and scrolls, so the row the keys are on is scrolled to
    Effect::new(move |_| {
        if cursor.get().is_none() {
            return;
        }
        request_animation_frame(|| {
            let row = document()
                .query_selector(".workerwin .row.cursor")
                .ok()
                .flatten();
            let list = row.as_ref().and_then(|r| r.closest(".list").ok().flatten());
            let (Some(row), Some(list)) = (row, list) else {
                return;
            };
            let (r, l) = (
                row.get_bounding_client_rect(),
                list.get_bounding_client_rect(),
            );
            let top = f64::from(list.scroll_top());
            if r.top() < l.top() {
                list.set_scroll_top((top - (l.top() - r.top()) - 6.0) as i32);
            } else if r.bottom() > l.bottom() {
                list.set_scroll_top((top + (r.bottom() - l.bottom()) + 6.0) as i32);
            }
        });
    });
    // clear the request once the row's list has had time to see it
    Effect::new(move |_| {
        if open_row.get().is_some() {
            set_timeout(
                move || {
                    open_row.try_set(None);
                },
                std::time::Duration::from_millis(50),
            );
        }
    });
    let choices = Signal::derive(move || {
        named
            .get()
            .into_iter()
            .map(|(v, l)| {
                let tone = if v == "placeholder" { "ghost" } else { "" };
                Choice::new(v, l, tone)
            })
            .collect::<Vec<_>>()
    });
    view! {
        <List
            label="Workers"
            empty="No workers added yet"
            add="Add Worker"
            add_key='a'
            label_key='w'
            keys_lit=Signal::derive(move || cursor.get().is_some())
            count=Signal::derive(move || allocations.with(Vec::len))
            on_add=Callback::new(move |()| {
                let next = allocations.with_untracked(|a| next_worker(use_sync(), plan, a));
                if let Some(worker) = next {
                    allocations.update(|a| a.push((worker, 4)));
                }
            })
            also=("From collection…", 'f', "Add everyone in a group, or with some tags, as one worker", Callback::new(move |()| collecting.set(Some(None))))
            extra=(
                IconKind::Placeholder,
                "Add a placeholder, for work nobody is chosen for yet",
                Callback::new(move |()| {
                    allocations.update(|a| {
                        if !a.iter().any(|(w, _)| *w == Worker::Placeholder) {
                            a.push((Worker::Placeholder, 4));
                        }
                    });
                }),
            )
        >
            <For each=move || 0..allocations.with(Vec::len) key=|i| *i children=move |i| {
                let worker = Signal::derive(move || {
                    allocations.with(|a| a.get(i).map(|(w, _)| forms::worker_value(w)).unwrap_or_default())
                });
                let collection = Signal::derive(move || {
                    allocations.with(|a| match a.get(i) {
                        Some((Worker::Collection(c), _)) => Some(c.clone()),
                        _ => None,
                    })
                });
                let hours = Signal::derive(move || {
                    allocations.with(|a| a.get(i).map_or(0, |(_, h)| i64::from(*h)))
                });
                // workers on other rows are not offered again
                let open = Signal::derive(move || {
                    let taken: Vec<String> = allocations.with(|a| {
                        a.iter()
                            .enumerate()
                            .filter(|(j, _)| *j != i)
                            .map(|(_, (w, _))| forms::worker_value(w))
                            .collect()
                    });
                    choices.with(|all| {
                        all.iter().filter(|c| !taken.contains(&c.value)).cloned().collect::<Vec<_>>()
                    })
                });
                let person = Signal::derive(move || {
                    let id = allocations.with(|a| match a.get(i) {
                        Some((Worker::User(id), _)) => Some(*id),
                        _ => None,
                    })?;
                    let name = sync.tenant.with(|t| t.as_ref()?.users().get(&id).map(|u| u.name().to_string()))?;
                    Some((id, name))
                });
                view! {
                    <div class="row" class:cursor=move || cursor.get() == Some(i)>
                        {move || match (person.get(), collection.with(Option::is_some)) {
                            (Some((id, name)), _) => view! { <crate::person::FaceButton id=id name=name size=26 /> }.into_any(),
                            (None, true) => view! { <span class="facebtn collectionmark"><Icon kind=IconKind::Users size=18 /></span> }.into_any(),
                            (None, false) => view! { <span class="facebtn"></span> }.into_any(),
                        }}
                        {move || match collection.get() {
                            Some(c) => {
                                let label = sync.tenant.with(|t| {
                                    t.as_ref().map(|t| forms::worker_label(t, &Worker::Collection(c)))
                                });
                                view! {
                                    <button type="button" class="picker" title="Change the collection" on:click=move |_| collecting.set(Some(Some(i)))>
                                        <span>{label}</span>
                                        <span class="chevron">"▾"</span>
                                    </button>
                                }.into_any()
                            }
                            None => view! {
                                <Picker
                                    value=worker
                                    choices=open
                                    placeholder="Select worker…"
                                    opener=Signal::derive(move || open_row.get() == Some(i))
                                    on_change=Callback::new(move |v: String| {
                                        if let Some(w) = forms::parse_worker(&v) {
                                            allocations.update(|a| if let Some(a) = a.get_mut(i) { a.0 = w });
                                        }
                                    })
                                />
                            }.into_any(),
                        }}
                        <Hours
                            value=hours
                            on_change=Callback::new(move |n: u8| {
                                allocations.update(|a| if let Some(a) = a.get_mut(i) { a.1 = n });
                            })
                        />
                        <button type="button" class="plain" aria-label="Remove worker" on:click=move |_| {
                            allocations.update(|a| { if i < a.len() { a.remove(i); } });
                        }>"✕"</button>
                    </div>
                }
            } />
        </List>
        <Show when=move || !staffed.get()>
            <p class="small warn">{UNSTAFFABLE}</p>
        </Show>
        {move || collecting.get().map(|row| {
            let start = row.and_then(|i| allocations.with_untracked(|a| match a.get(i) {
                Some((Worker::Collection(c), _)) => Some(c.clone()),
                _ => None,
            }));
            // on the body, as the card is a layer under the editor's bar
            view! {
                <leptos::portal::Portal>
                    <crate::collection::CollectionWindow
                        plan=plan
                        start=start.clone()
                        on_pick=picked
                        on_close=Callback::new(move |()| collecting.set(None))
                    />
                </leptos::portal::Portal>
            }
        })}
    }
}

/// The task's affinities, each on or off, with a search over them. `t` from the workers puts the
/// keys here, on the search: the arrows go up and down the list, left turns one off and right on,
/// and escape gives the keys back to the workers.
#[component]
fn Affinities(
    plan: ShortId,
    chosen: RwSignal<HashSet<Uuid>>,
    keys: RwSignal<bool>,
    workers: RwSignal<Option<usize>>,
    label: &'static str,
) -> impl IntoView {
    let all = Signal::derive(move || {
        read(plan, |p| {
            let mut all: Vec<(Uuid, String)> = p
                .affinities()
                .iter()
                .map(|(id, a)| (*id, a.name().to_string()))
                .collect();
            all.sort_by(|a, b| a.1.cmp(&b.1));
            Some(all)
        })
        .unwrap_or_default()
    });
    let typed = RwSignal::new(String::new());
    let at = RwSignal::new(0usize);
    let shown = Memo::new(move |_| {
        let typed = typed.get();
        let all = all.get();
        if typed.trim().is_empty() {
            return all;
        }
        let mut found: Vec<(i32, (Uuid, String))> = all
            .into_iter()
            .filter_map(|a| Some((crate::fuzzy::score(&typed, &a.1)?, a)))
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        found.into_iter().map(|(_, a)| a).collect()
    });
    let search = NodeRef::<leptos::html::Input>::new();
    let list = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        if keys.get() {
            at.set(0);
            if let Some(input) = search.get_untracked() {
                let _ = input.focus();
            }
        }
    });
    // leaving the workers leaves these too
    Effect::new(move |_| {
        if workers.get().is_none() {
            keys.set(false);
        }
    });
    crate::escape::on_escape(
        move || keys.get(),
        Callback::new(move |()| {
            keys.set(false);
            if let Some(input) = search.get_untracked() {
                let _ = input.blur();
            }
        }),
    );
    let set = move |id: Uuid, on: bool| {
        chosen.update(|c| {
            if on {
                c.insert(id);
            } else {
                c.remove(&id);
            }
        })
    };
    // the marked row stays in view as the arrows move through three at a time
    let reveal = move || {
        request_animation_frame(move || {
            let Some(list) = list.get_untracked() else {
                return;
            };
            let row = list.query_selector(".row.cursor").ok().flatten();
            let Some(row) = row else {
                return;
            };
            let (r, l) = (
                row.get_bounding_client_rect(),
                list.get_bounding_client_rect(),
            );
            let top = list.scroll_top();
            if r.top() < l.top() {
                list.set_scroll_top(top - (l.top() - r.top()).ceil() as i32);
            } else if r.bottom() > l.bottom() {
                list.set_scroll_top(top + (r.bottom() - l.bottom()).ceil() as i32);
            }
        });
    };
    let on_key = move |ev: web_sys::KeyboardEvent| {
        if !keys.get_untracked() {
            return;
        }
        let count = shown.with(Vec::len);
        let here = shown.with(|s| s.get(at.get_untracked()).map(|a| a.0));
        match ev.key().as_str() {
            "ArrowDown" => at.update(|i| *i = (*i + 1).min(count.saturating_sub(1))),
            "ArrowUp" => at.update(|i| *i = i.saturating_sub(1)),
            "ArrowLeft" | "ArrowRight" => {
                if let Some(id) = here {
                    set(id, ev.key() == "ArrowRight");
                }
            }
            "Enter" => {
                if let Some(id) = here {
                    set(id, !chosen.with_untracked(|c| c.contains(&id)));
                }
            }
            _ => return,
        }
        ev.prevent_default();
        ev.stop_propagation();
        reveal();
    };
    view! {
        <Show when=move || all.with(|a| !a.is_empty())>
            <div class="field affinities" class:keys=move || keys.get()>
                <span title="Limits it further, to the days every affinity turned on allows. Affinities are set in the plan settings.">
                    <crate::ui::KeyLabel
                        text=label
                        key='t'
                        lit=Signal::derive(move || workers.get().is_some() && !keys.get())
                    />
                </span>
                <input
                    type="text"
                    class="search"
                    placeholder="Search affinities…"
                    node_ref=search
                    prop:value=move || typed.get()
                    on:input=move |ev| {
                        typed.set(event_target_value(&ev));
                        at.set(0);
                    }
                    on:focus=move |_| keys.set(true)
                    on:blur=move |_| keys.set(false)
                    on:keydown=on_key
                />
                <div class="list affinitylist" node_ref=list>
                    {move || shown.get().into_iter().enumerate().map(|(i, (id, name))| {
                        let on = Signal::derive(move || chosen.with(|c| c.contains(&id)));
                        view! {
                            <div class="row" class:cursor=move || keys.get() && at.get() == i>
                                <crate::ui::Toggle on=on on_change=Callback::new(move |to| set(id, to)) label=name.clone() untabbed=true />
                                <span>{name}</span>
                            </div>
                        }
                    }).collect_view()}
                    <Show when=move || shown.with(Vec::is_empty)>
                        <p class="none">"No affinity matches"</p>
                    </Show>
                </div>
            </div>
        </Show>
    }
}
// }}}
