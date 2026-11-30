//! Saving a draft, and the workers card. Only changed fields are sent, so two people editing
//! different fields of an item do not undo each other.

// modules {{{
use std::collections::HashMap;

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
    affine: AffinityKeys,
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
    // keyboard changes to the draft flow in, and changes made here flow back
    Effect::new(move |_| {
        let asked = draft.with(|d| d.as_ref().map(|d| d.allocations.clone()));
        if let Some(asked) = asked.filter(|a| allocations.with_untracked(|was| was != a)) {
            allocations.set(asked);
        }
    });
    Effect::new(move |_| {
        let asked = allocations.get();
        let same = draft.with_untracked(|d| d.as_ref().is_none_or(|d| d.allocations == asked));
        if !same {
            draft.update(|d| {
                if let Some(d) = d {
                    d.allocations = asked;
                }
            });
        }
    });
    // the keys are on the card while it has a row marked
    crate::keyscope::provide(crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
        move || cursor.with(Option::is_some),
    ));
    view! {
        <div class="workerwin fadein" class:keys=move || cursor.with(Option::is_some) on:click=|ev| ev.stop_propagation()>
            {task.then(|| view! { <Workers plan=plan allocations=allocations cursor=cursor open_row=open_row collect=collect /> })}
            <Affinities plan=plan draft=draft keys=affine workers=cursor />
        </div>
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

/// The keys on an item's affinities, a focus nested in the workers card
#[derive(Clone, Copy)]
pub struct AffinityKeys {
    pub on: RwSignal<bool>,
    /// The marked row, while there is more than one
    pub at: RwSignal<usize>,
    /// A row whose list should open
    pub open: RwSignal<Option<usize>>,
    /// A new row, its list open, until it is picked from or closed
    pub adding: RwSignal<bool>,
    pub scope: crate::keyscope::Scope,
}

impl AffinityKeys {
    pub fn new() -> Self {
        let on = RwSignal::new(false);
        Self {
            on,
            scope: crate::keyscope::Scope::new(crate::keyscope::Kind::Mode, move || on.get()),
            at: RwSignal::new(0),
            open: RwSignal::new(None),
            adding: RwSignal::new(false),
        }
    }

    pub fn add(self) {
        self.adding.set(true);
    }
}

fn base_value(base: BaseAffinity) -> String {
    match base {
        BaseAffinity::PlanDefault => "plan".to_string(),
        BaseAffinity::AllDays => "all".to_string(),
        BaseAffinity::Affinity(id) => id.to_string(),
    }
}

fn parse_base(value: &str) -> Option<BaseAffinity> {
    match value {
        "plan" => Some(BaseAffinity::PlanDefault),
        "all" => Some(BaseAffinity::AllDays),
        id => id.parse().ok().map(BaseAffinity::Affinity),
    }
}

/// The days the item keeps to: the first row any of the built in ones or one of the plan's, and
/// the rest more of the plan's, each limiting it further
#[component]
fn Affinities(
    plan: ShortId,
    draft: RwSignal<Option<Draft>>,
    keys: AffinityKeys,
    workers: RwSignal<Option<usize>>,
) -> impl IntoView {
    let rows = Memo::new(move |_| {
        draft
            .with(|d| read(plan, |p| Some(d.as_ref()?.affinity_rows(p))))
            .unwrap_or_default()
    });
    let own = Signal::derive(move || {
        read(plan, |p| {
            let mut own: Vec<(Uuid, String)> = p
                .affinities()
                .iter()
                .map(|(id, a)| (*id, a.name().to_string()))
                .collect();
            own.sort_by(|a, b| a.1.cmp(&b.1));
            Some(own)
        })
        .unwrap_or_default()
    });
    // the plan's affinities on no other row, after the built in ones on the first
    let choices = move |row: Option<usize>| {
        let taken: Vec<Uuid> = rows.with(|r| {
            r.iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != row)
                .filter_map(|(_, b)| b.affinity())
                .collect()
        });
        let built_in = (row == Some(0)).then(|| {
            [
                (BaseAffinity::PlanDefault, "Plan default"),
                (BaseAffinity::AllDays, "All days"),
            ]
            .map(|(b, name)| Choice::new(base_value(b), name, ""))
        });
        built_in
            .into_iter()
            .flatten()
            .chain(
                own.get()
                    .into_iter()
                    .filter(|(id, _)| !taken.contains(id))
                    .map(|(id, name)| Choice::new(id.to_string(), name, "")),
            )
            .collect::<Vec<_>>()
    };
    let change = move |row: usize, value: String| {
        let Some(to) = parse_base(&value) else {
            return;
        };
        draft.update(|d| {
            if let Some(d) = d {
                read(plan, |p| {
                    d.set_affinity_row(p, row, to);
                    Some(())
                });
            }
        });
    };
    let remove = move |row: usize| {
        draft.update(|d| {
            if let Some(d) = d {
                read(plan, |p| {
                    d.remove_affinity_row(p, row);
                    Some(())
                });
            }
        });
    };
    let several = move || rows.with(Vec::len) + usize::from(keys.adding.get()) > 1;
    // leaving the workers leaves these too
    Effect::new(move |_| {
        if workers.get().is_none() {
            keys.on.set(false);
        }
    });
    Effect::new(move |_| {
        let last = rows.with(Vec::len).saturating_sub(1);
        if keys.at.get() > last {
            keys.at.set(last);
        }
    });
    // clear the request once the row's list has had time to see it
    Effect::new(move |_| {
        if keys.open.get().is_some() {
            set_timeout(
                move || {
                    keys.open.try_set(None);
                },
                std::time::Duration::from_millis(50),
            );
        }
    });
    view! {
        <div class="field affinities" class:keys=move || keys.on.get()>
            <span title="Every one limits it further, to the days they all allow. Affinities are set in the plan settings.">
                <crate::ui::KeyLabel text="Affinities" key='i' />
            </span>
            <div class="list">
                <For each=move || 0..rows.with(Vec::len) key=|i| *i children=move |i| {
                    let value = Signal::derive(move || rows.with(|r| r.get(i).map(|b| base_value(*b)).unwrap_or_default()));
                    view! {
                        <div class="row" class:cursor=move || keys.on.get() && several() && keys.at.get() == i>
                            <Picker
                                value=value
                                choices=Signal::derive(move || choices(Some(i)))
                                placeholder="Removed"
                                opener=Signal::derive(move || keys.open.get() == Some(i))
                                on_change=Callback::new(move |v: String| change(i, v))
                            />
                            <Show when=several>
                                <button type="button" class="plain" aria-label="Remove affinity" on:click=move |_| remove(i)>"✕"</button>
                            </Show>
                        </div>
                    }
                } />
                <Show when=move || keys.adding.get()>
                    <div class="row">
                        <Picker
                            value=Signal::stored(String::new())
                            choices=Signal::derive(move || choices(None))
                            placeholder="Select affinity…"
                            opener=Signal::stored(true)
                            on_change=Callback::new(move |v: String| {
                                if let Ok(id) = v.parse::<Uuid>() {
                                    draft.update(|d| if let Some(d) = d { d.affinities.insert(id); });
                                }
                            })
                            on_close=Callback::new(move |()| keys.adding.set(false))
                        />
                        <button type="button" class="plain" aria-label="Remove affinity" on:click=move |_| keys.adding.set(false)>"✕"</button>
                    </div>
                </Show>
            </div>
            <div class="adds">
                <button type="button" class="add" on:click=move |_| keys.add()>
                    "+ "
                    <crate::ui::KeyLabel text="Add Additional Affinity" key='a' scope=keys.scope />
                </button>
            </div>
        </div>
    }
}
// }}}
