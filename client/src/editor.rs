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
        task::{Allocation, Assignee, Collection, NewTask, Task, TaskPatch, Worker},
        task_group::{NewTaskGroup, TaskGroup, TaskGroupPatch},
    },
    planner::{
        plan::Plan,
        plan_update::PlanUpdate,
        resources::affinity::{BaseAffinity, ItemAffinitiesPatch},
    },
    protocol::Created,
};
use uuid::Uuid;

use crate::{
    draft::{Draft, NEW_DAYS},
    edit_keys::KeyMode,
    forms,
    icons::{Icon, IconKind},
    keyscope::{Action, Binding, Scope, Table, doc},
    sync::Sync,
    ui::{Choice, Hours, KeyBadge, KeyLabel, List, Picker, use_sync},
};
// }}}

// helpers {{{
fn read<R>(plan: ShortId, f: impl FnOnce(&Plan) -> Option<R>) -> Option<R> {
    use_sync().with_plan(plan, f)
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
            let allocations = draft.allocations.clone();
            // actual workers are kept only for those still allocated
            let kept: HashMap<Uuid, Assignee> = old
                .actual_workers()
                .iter()
                .filter(|(id, _)| allocations.iter().any(|a| a.id == **id))
                .map(|(id, a)| (*id, *a))
                .collect();
            let state = old.persistent_state();
            PlanUpdate::Task(Crud::Update(TaskPatch {
                id,
                name: changed(&old.name().to_string(), draft.name.clone()),
                parent: changed(&old.parent(), parent),
                duration: changed(&old.duration(), days(1)),
                time_constraint: changed(&old.time_constraint(), draft.constraint),
                dependencies: changed(old.dependencies(), dependencies),
                allocations: changed(&old.allocations().to_vec(), allocations),
                affinities: ItemAffinitiesPatch::between(old.affinities(), &draft.affinities),
                actual_workers: changed(old.actual_workers(), kept),
                persistent_state: changed(&state, draft.dates(state)),
            }))
        }
        PlanNode::Milestone(_) => {
            let old = match draft.new {
                true => Milestone::from(NewMilestone {
                    id,
                    name,
                    parent,
                    shared_from: None,
                }),
                false => plan.milestones().get(&id)?.clone(),
            };
            PlanUpdate::Milestone(Crud::Update(MilestonePatch {
                id,
                name: changed(&old.name().to_string(), draft.name.clone()),
                parent: changed(&old.parent(), parent),
                time_constraint: changed(&old.time_constraint(), draft.constraint.constraint),
                dependencies: changed(old.dependencies(), dependencies),
                ..Default::default()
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
            let named = Some(name).filter(|n| !n.trim().is_empty());
            let made = NewPlanBuffer {
                id,
                name: named.clone(),
                parent,
                duration: NEW_DAYS,
            };
            let old = match draft.new {
                true => PlanBuffer::from(made),
                false => plan.plan_buffers().get(&id)?.clone(),
            };
            PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch {
                id,
                name: changed(&old.name().map(str::to_string), named),
                parent: changed(&old.parent(), parent),
                dependencies: changed(old.dependencies(), dependencies),
                duration: changed(old.duration(), days(0)),
                affinities: ItemAffinitiesPatch::between(old.affinities(), &draft.affinities),
                ..Default::default()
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
                affinities: ItemAffinitiesPatch::between(old.affinities(), &draft.affinities),
            }))
        }
    })
}

/// A new item is added first, and the rest is retargeted to the id it was given
pub fn save(sync: Sync, plan: ShortId, draft: &Draft) {
    let found = sync.with_plan_untracked(plan, |p| patch(p, draft));
    let Some(patch) = found else {
        return;
    };
    let (draft, node) = (draft.clone(), draft.node);
    let adding = draft.new.then(|| draft.adding());
    let finish = move |node: PlanNode| {
        let (released, linked) = sync
            .with_plan_untracked(plan, |plan| Some(draft.dependent_updates(plan, node)))
            .unwrap_or_default();
        for update in released {
            sync.plan(plan, update);
        }
        sync.plan(plan, retarget(patch, node.id()));
        for update in linked {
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

/// Rejoins what was around the items once they are gone
pub fn remove_items(sync: Sync, plan: ShortId, nodes: &[PlanNode]) {
    let updates = sync
        .with_plan_untracked(plan, |p| Some(p.removal_all(nodes)))
        .unwrap_or_default();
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
    sync.with_tenant_plan_untracked(plan, |t, p| {
        let asked: Vec<&Worker> = draft.allocations.iter().map(|a| &a.worker).collect();
        let saved = p.tasks().get(&id).map(|task| {
            let mut was: Vec<&Worker> = task.allocations().iter().map(|a| &a.worker).collect();
            let mut now = asked.clone();
            was.sort_by_key(|w| forms::worker_value(w));
            now.sort_by_key(|w| forms::worker_value(w));
            was == now
        });
        Some(saved == Some(true) && !draft.new || t.staffable(p, asked))
    })
    .unwrap_or(true)
}
// }}}

// Allocations {{{
/// The draft's workers and their hours, read and changed where they are
#[derive(Clone, Copy)]
struct Allocations(RwSignal<Option<Draft>>);

type Staff = Vec<Allocation>;

impl Allocations {
    fn with<R>(self, f: impl FnOnce(&Staff) -> R) -> R {
        self.0.with(|d| match d {
            Some(d) => f(&d.allocations),
            None => f(&Vec::new()),
        })
    }

    fn with_untracked<R>(self, f: impl FnOnce(&Staff) -> R) -> R {
        self.0.with_untracked(|d| match d {
            Some(d) => f(&d.allocations),
            None => f(&Vec::new()),
        })
    }

    fn get(self) -> Staff {
        self.with(Clone::clone)
    }

    fn update(self, f: impl FnOnce(&mut Staff)) {
        self.0.update(|d| {
            if let Some(d) = d {
                f(&mut d.allocations);
            }
        });
    }

    fn set_worker(self, row: usize, worker: Worker) {
        self.update(|a| {
            if let Some(a) = a.get_mut(row) {
                a.worker = worker;
            }
        });
    }
}
// }}}

// choosing {{{
/// What a worker row asks for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerKind {
    Placeholder,
    Person,
    Collection,
}

impl WorkerKind {
    /// As listed, the placeholder first
    pub const ALL: [WorkerKind; 3] = [
        WorkerKind::Placeholder,
        WorkerKind::Person,
        WorkerKind::Collection,
    ];

    pub fn of(worker: &Worker) -> Self {
        match worker {
            Worker::Placeholder => WorkerKind::Placeholder,
            Worker::User(_) => WorkerKind::Person,
            Worker::Collection(_) => WorkerKind::Collection,
        }
    }

    fn label(self) -> &'static str {
        match self {
            WorkerKind::Placeholder => "Placeholder",
            WorkerKind::Person => "Person",
            WorkerKind::Collection => "Collection",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            WorkerKind::Placeholder => "p",
            WorkerKind::Person => "o",
            WorkerKind::Collection => "l",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            WorkerKind::Placeholder => IconKind::Placeholder,
            WorkerKind::Person => IconKind::Person,
            WorkerKind::Collection => IconKind::Users,
        }
    }
}

/// A worker row being changed: its kinds listed, or a person or a collection being picked
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choosing {
    pub row: usize,
    pub step: Step,
    /// Added to be chosen for, so taken away again when nothing is
    pub fresh: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Kinds,
    Person,
    Collection,
}

/// Makes the row that kind: a placeholder at once, a person or a collection once picked
pub fn choose(
    draft: RwSignal<Option<Draft>>,
    choosing: RwSignal<Option<Choosing>>,
    row: usize,
    kind: WorkerKind,
    fresh: bool,
) {
    let step = match kind {
        WorkerKind::Placeholder => {
            Allocations(draft).set_worker(row, Worker::Placeholder);
            choosing.set(None);
            return;
        }
        WorkerKind::Person => Step::Person,
        WorkerKind::Collection => Step::Collection,
    };
    choosing.set(Some(Choosing { row, step, fresh }));
}

/// Leaves the row as it was, taking away one added for the choice
pub fn give_up(draft: RwSignal<Option<Draft>>, choosing: RwSignal<Option<Choosing>>) {
    let Some(was) = choosing.get_untracked() else {
        return;
    };
    choosing.set(None);
    if was.fresh {
        Allocations(draft).update(|a| {
            if was.row < a.len() {
                a.remove(was.row);
            }
        });
    }
}

/// A placeholder row with its kinds listed, the placeholder first; returns its row
pub fn add_row(draft: RwSignal<Option<Draft>>, choosing: RwSignal<Option<Choosing>>) -> usize {
    let mut row = 0;
    Allocations(draft).update(|a| {
        a.push(Allocation::new(Worker::Placeholder, 4));
        row = a.len() - 1;
    });
    choosing.set(Some(Choosing {
        row,
        step: Step::Kinds,
        fresh: true,
    }));
    row
}
// }}}

// KindMenu {{{
#[derive(Clone, Copy)]
pub struct KindKeys {
    at: RwSignal<usize>,
    pick: Callback<WorkerKind>,
}

pub static KIND_KEYS: Table<KindKeys> = Table {
    name: "With a worker's kinds listed",
    rows: &[
        Binding {
            keys: &["p", "o", "l"],
            also: &[],
            about: "A placeholder, a person picked from the list, or a collection picked in its window",
            action: Action::Run(|k, key| {
                let kind = WorkerKind::ALL.into_iter().find(|w| w.key() == key);
                if let Some(kind) = kind {
                    k.pick.run(kind);
                }
                kind.is_some()
            }),
            inherit: false,
        },
        Binding {
            keys: &["↑", "↓"],
            also: &["k", "j"],
            about: "Move along them, as k and j do",
            action: Action::Run(|k, key| {
                let down = matches!(key, "↓" | "j");
                k.at.update(|at| {
                    *at = match down {
                        true => (*at + 1).min(WorkerKind::ALL.len() - 1),
                        false => at.saturating_sub(1),
                    }
                });
                true
            }),
            inherit: false,
        },
        Binding {
            keys: &["enter"],
            also: &[],
            about: "Pick the marked one",
            action: Action::Run(|k, _| {
                k.pick.run(WorkerKind::ALL[k.at.get_untracked()]);
                true
            }),
            inherit: false,
        },
        doc(&["escape"], "Leave the worker as it was"),
    ],
    parent: None,
    leave: None,
};

/// The kinds a worker can be, under the row's mark
#[component]
fn KindMenu(
    anchor: NodeRef<leptos::html::Button>,
    /// Marked first
    now: WorkerKind,
    on_pick: Callback<WorkerKind>,
    on_close: Callback<()>,
) -> impl IntoView {
    let scope = Scope::new(crate::keyscope::Kind::Own, || true, on_close);
    crate::keyscope::provide(scope);
    let at = RwSignal::new(WorkerKind::ALL.iter().position(|k| *k == now).unwrap_or(0));
    crate::keyscope::listen_page(KindKeys { at, pick: on_pick }, |_| Some(&KIND_KEYS));
    let place = RwSignal::new(None::<(f64, f64)>);
    Effect::new(move |_| {
        if let Some(b) = anchor.get() {
            let r = b.get_bounding_client_rect();
            place.set(Some((r.left(), r.bottom() + 4.0)));
        }
    });
    view! {
        <leptos::portal::Portal>
            <div class="picker-backdrop" on:click=move |_| on_close.run(())></div>
            <div
                class="popover kindmenu"
                style=move || place.get().map_or("visibility:hidden".to_string(), |(x, y)| format!("left:{x}px;top:{y}px"))
            >
                <ul>
                    {WorkerKind::ALL.into_iter().enumerate().map(|(i, kind)| {
                        let key = kind.key().chars().next().unwrap_or(' ');
                        view! {
                            <li><button
                                type="button"
                                class:at=move || at.get() == i
                                on:pointerenter=move |_| at.set(i)
                                on:click=move |_| on_pick.run(kind)
                            >
                                <Icon kind=kind.icon() size=18 />
                                <KeyLabel text=kind.label() key=key />
                            </button></li>
                        }
                    }).collect_view()}
                </ul>
            </div>
        </leptos::portal::Portal>
    }
}
// }}}

// WorkersWindow {{{
/// The draft's workers and hours, for a task, and its affinities, for a task, delay or buffer
#[component]
pub fn WorkersWindow(
    plan: ShortId,
    draft: RwSignal<Option<Draft>>,
    /// Whether the keys are on the card, and on which row
    mode: RwSignal<KeyMode>,
    /// A worker row being changed
    choosing: RwSignal<Option<Choosing>>,
    affine: AffinityKeys,
) -> impl IntoView {
    let start = draft.get_untracked();
    let task = start
        .as_ref()
        .is_some_and(|d| matches!(d.node, PlanNode::Task(_)));
    // a choice begun and not finished would carry on to the next item's card
    on_cleanup(move || {
        choosing.try_set(None);
        affine.open.try_set(None);
        affine.adding.try_set(false);
    });
    // the keys are on the card while it has a row marked
    crate::keyscope::provide(Scope::new(
        crate::keyscope::Kind::Mode,
        move || mode.get().on_card(),
        Callback::new(move |()| mode.set(KeyMode::Bar)),
    ));
    view! {
        <div class="workerwin fadein" class:keys=move || mode.get().on_card() on:click=|ev| ev.stop_propagation()>
            {task.then(|| view! { <Workers plan=plan draft=draft mode=mode choosing=choosing /> })}
            <Affinities plan=plan draft=draft keys=affine />
        </div>
    }
}

/// The plan's people, by name. Untracked.
fn people_of(t: &plinko::multitenancy::tenant::Tenant, plan: ShortId) -> Vec<Choice> {
    let Some(p) = t.plans().get(&plan) else {
        return Vec::new();
    };
    let mut named: Vec<Choice> = p
        .users()
        .keys()
        .map(|id| {
            let name = t.users().get(id).map_or("Someone", |u| u.name());
            Choice::new(forms::worker_value(&Worker::User(*id)), name, "")
        })
        .collect();
    named.sort_by(|a, b| a.label.cmp(&b.label));
    named
}

#[component]
fn Workers(
    plan: ShortId,
    draft: RwSignal<Option<Draft>>,
    mode: RwSignal<KeyMode>,
    choosing: RwSignal<Option<Choosing>>,
) -> impl IntoView {
    let allocations = Allocations(draft);
    let cursor = move || mode.get().worker();
    let sync = use_sync();
    let people = Signal::derive(move || {
        sync.tenant
            .with(|t| t.as_ref().map(|t| people_of(t, plan)))
            .unwrap_or_default()
    });
    let staffed = Memo::new(move |_| {
        let asked = allocations.get();
        sync.with_tenant_plan(plan, |t, p| {
            Some(t.staffable(p, asked.iter().map(|a| &a.worker)))
        })
        .unwrap_or(true)
    });
    let collected = Callback::new(move |c: Collection| {
        let Some(at) = choosing.get_untracked() else {
            return;
        };
        let worker = Worker::Collection(c);
        let elsewhere = allocations.with_untracked(|a| {
            a.iter()
                .enumerate()
                .any(|(j, other)| other.worker == worker && j != at.row)
        });
        if elsewhere {
            sync.notice.set(Some(
                "The task already asks for that collection".to_string(),
            ));
            return;
        }
        choosing.set(None);
        allocations.set_worker(at.row, worker);
    });
    // the list shows three rows and scrolls, so the row the keys are on is scrolled to
    Effect::new(move |_| {
        if cursor().is_none() {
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
    view! {
        <List
            label="Workers"
            empty="No workers added yet"
            add="Add Worker"
            add_key='a'
            label_key='w'
            count=Signal::derive(move || allocations.with(Vec::len))
            on_add=Callback::new(move |()| {
                let row = add_row(draft, choosing);
                mode.set(KeyMode::Workers(row));
            })
        >
            <For each=move || 0..allocations.with(Vec::len) key=|i| *i children=move |i| {
                let kind = Memo::new(move |_| {
                    allocations.with(|a| a.get(i).map(|a| WorkerKind::of(&a.worker)))
                });
                // memos, so the row's picker and face stay as they are while the rest of the
                // draft changes
                let worker = Memo::new(move |_| {
                    allocations.with(|a| a.get(i).map(|a| a.worker.clone()))
                });
                let value = Signal::derive(move || {
                    worker.with(|w| w.as_ref().map(forms::worker_value).unwrap_or_default())
                });
                let hours = Signal::derive(move || {
                    allocations.with(|a| a.get(i).map_or(0, |a| i64::from(a.hours.get())))
                });
                // people on other rows are not offered again
                let open = Signal::derive(move || {
                    let taken: Vec<String> = allocations.with(|a| {
                        a.iter()
                            .enumerate()
                            .filter(|(j, _)| *j != i)
                            .map(|(_, a)| forms::worker_value(&a.worker))
                            .collect()
                    });
                    people.with(|all| {
                        all.iter().filter(|c| !taken.contains(&c.value)).cloned().collect::<Vec<_>>()
                    })
                });
                let step = Memo::new(move |_| choosing.get().filter(|c| c.row == i).map(|c| (c.step, c.fresh)));
                let here = Signal::derive(move || cursor() == Some(i));
                let mark = NodeRef::<leptos::html::Button>::new();
                let label = move || {
                    let w = worker.get()?;
                    sync.tenant.with(|t| t.as_ref().map(|t| forms::worker_label(t, &w)))
                };
                let set_person = Callback::new(move |v: String| {
                    if let Some(w) = forms::parse_worker(&v) {
                        choosing.set(None);
                        allocations.set_worker(i, w);
                    }
                });
                view! {
                    <div class="row" class:cursor=here>
                        <button
                            type="button"
                            class="facebtn kindbtn"
                            node_ref=mark
                            title="What kind of worker it is"
                            aria-label="What kind of worker it is"
                            on:click=move |_| choosing.set(Some(Choosing { row: i, step: Step::Kinds, fresh: false }))
                        >
                            {move || match (worker.get(), kind.get()) {
                                (Some(Worker::User(id)), _) => {
                                    let name = Signal::derive(move || {
                                        sync.tenant.with(|t| t.as_ref().and_then(|t| t.users().get(&id).map(|u| u.name().to_string())).unwrap_or_default())
                                    });
                                    view! { <crate::person::Face id=id name=name size=26 /> }.into_any()
                                }
                                (_, Some(kind)) => view! { <span class="kindmark"><Icon kind=kind.icon() size=16 /></span> }.into_any(),
                                _ => ().into_any(),
                            }}
                            <KeyBadge key="t" of=&crate::edit_keys::WORKER_KEYS lit=here />
                        </button>
                        {move || match (step.get(), kind.get()) {
                            (Some((Step::Person, _)), _) => view! {
                                <Picker
                                    value=value
                                    choices=open
                                    placeholder="Select person…"
                                    open_now=true
                                    on_change=set_person
                                    on_close=Callback::new(move |()| {
                                        if choosing.get_untracked().is_some_and(|c| c.row == i && c.step == Step::Person) {
                                            give_up(draft, choosing);
                                        }
                                    })
                                />
                            }.into_any(),
                            (_, Some(WorkerKind::Person)) => view! {
                                <Picker value=value choices=open placeholder="Select person…" on_change=set_person />
                            }.into_any(),
                            (_, Some(WorkerKind::Collection)) => view! {
                                <button type="button" class="picker" title="Change the collection" on:click=move |_| choose(draft, choosing, i, WorkerKind::Collection, false)>
                                    <span>{label}</span>
                                    <span class="chevron">"▾"</span>
                                </button>
                            }.into_any(),
                            _ => view! { <span class="picker ghost">{label}</span> }.into_any(),
                        }}
                        <Hours
                            value=hours
                            on_change=Callback::new(move |n: u8| {
                                allocations.update(|a| if let Some(a) = a.get_mut(i) { a.hours = Workload::new_const(n.min(8)) });
                            })
                        />
                        <button type="button" class="plain" aria-label="Remove worker" on:click=move |_| {
                            allocations.update(|a| { if i < a.len() { a.remove(i); } });
                        }>"✕"</button>
                        {move || matches!(step.get(), Some((Step::Kinds, _))).then(|| {
                            let (fresh, now) = (step.get_untracked().is_some_and(|s| s.1), kind.get_untracked().unwrap_or(WorkerKind::Placeholder));
                            view! {
                                <KindMenu
                                    anchor=mark
                                    now=if fresh { WorkerKind::Placeholder } else { now }
                                    on_pick=Callback::new(move |k: WorkerKind| choose(draft, choosing, i, k, fresh))
                                    on_close=Callback::new(move |()| give_up(draft, choosing))
                                />
                            }
                        })}
                    </div>
                }
            } />
        </List>
        <Show when=move || !staffed.get()>
            <p class="small warn">{UNSTAFFABLE}</p>
        </Show>
        {move || choosing.get().filter(|c| c.step == Step::Collection).map(|c| {
            let start = allocations.with_untracked(|a| match a.get(c.row).map(|a| &a.worker) {
                Some(Worker::Collection(c)) => Some(c.clone()),
                _ => None,
            });
            // on the body, as the card is a layer under the editor's bar
            view! {
                <leptos::portal::Portal>
                    <crate::collection::CollectionWindow
                        plan=plan
                        start=start.clone()
                        on_pick=collected
                        on_close=Callback::new(move |()| give_up(draft, choosing))
                    />
                </leptos::portal::Portal>
            }
        })}
    }
}
// }}}

/// What the keys ask of an item's affinities, a focus nested in the workers card
#[derive(Clone, Copy)]
pub struct AffinityKeys {
    pub mode: RwSignal<KeyMode>,
    /// A row whose list should open
    pub open: RwSignal<Option<usize>>,
    /// A new row, its list open, until it is picked from or closed
    pub adding: RwSignal<bool>,
    pub scope: crate::keyscope::Scope,
}

impl AffinityKeys {
    pub fn new(mode: RwSignal<KeyMode>) -> Self {
        Self {
            mode,
            // escape goes back to the worker row the keys came from
            scope: crate::keyscope::Scope::new(
                crate::keyscope::Kind::Mode,
                move || mode.get().affinity().is_some(),
                Callback::new(move |()| {
                    if let KeyMode::Affinities { worker, .. } = mode.get_untracked() {
                        mode.set(KeyMode::Workers(worker));
                    }
                }),
            ),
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
fn Affinities(plan: ShortId, draft: RwSignal<Option<Draft>>, keys: AffinityKeys) -> impl IntoView {
    let mode = keys.mode;
    let marked = move || mode.get().affinity();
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
    Effect::new(move |_| {
        let last = rows.with(Vec::len).saturating_sub(1);
        mode.update(|m| {
            if let KeyMode::Affinities { at, .. } = m
                && *at > last
            {
                *at = last;
            }
        });
    });
    view! {
        <div class="field affinities" class:keys=move || marked().is_some()>
            <span title="Every one limits it further, to the days they all allow. Affinities are set in the plan settings.">
                <crate::ui::KeyLabel text="Affinities" key='i' />
            </span>
            <div class="list">
                <For each=move || 0..rows.with(Vec::len) key=|i| *i children=move |i| {
                    let value = Signal::derive(move || rows.with(|r| r.get(i).map(|b| base_value(*b)).unwrap_or_default()));
                    view! {
                        <div class="row" class:cursor=move || several() && marked() == Some(i)>
                            <Picker
                                value=value
                                choices=Signal::derive(move || choices(Some(i)))
                                placeholder="Removed"
                                opener=(keys.open, i)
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
                            open_now=true
                            on_change=Callback::new(move |v: String| {
                                if let Ok(id) = v.parse::<Uuid>() {
                                    draft.update(|d| if let Some(d) = d { d.affinities.others.insert(id); });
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
