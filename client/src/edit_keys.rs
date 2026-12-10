//! The keys for the item being edited, shared by a plan's page and the page of all plans.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    planner::items::{
        dependency::PlanNode,
        task::{Allocation, Status},
    },
};

use crate::editor::WorkerKind;
use crate::model::NodeKind;
use crate::{
    draft::{Draft, Pick},
    editor,
    gantt::shift::Held,
    keyscope::{Action, Binding, Table, doc},
    session::EditSession,
    sync::Sync,
};
// }}}

/// A key's change to a task's workers and to the cursor row
type Staffing<'a> = dyn Fn(&mut Vec<Allocation>, &mut usize) + 'a;

// KeyMode {{{
/// What the edit bar's keys are on. One thing at a time, so entering one leaves the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyMode {
    #[default]
    Bar,
    /// The task's status list is open
    Statuses,
    /// Its days are being typed into the card
    Days,
    /// On the workers card, with this worker row marked
    Workers(usize),
    /// On the card's affinities with this row marked, going back to the worker row after
    Affinities { worker: usize, at: usize },
}

impl KeyMode {
    pub fn on_card(self) -> bool {
        matches!(self, KeyMode::Workers(_) | KeyMode::Affinities { .. })
    }

    /// The marked worker row, while the keys are on the workers
    pub fn worker(self) -> Option<usize> {
        match self {
            KeyMode::Workers(row) => Some(row),
            _ => None,
        }
    }

    /// The marked affinity row, while the keys are on the affinities
    pub fn affinity(self) -> Option<usize> {
        match self {
            KeyMode::Affinities { at, .. } => Some(at),
            _ => None,
        }
    }
}

/// One mode seen as on or off: on enters it, leaving any other, and off goes back to the bar
#[derive(Clone, Copy)]
pub struct ModeFlag {
    mode: RwSignal<KeyMode>,
    which: KeyMode,
}

impl ModeFlag {
    pub fn new(mode: RwSignal<KeyMode>, which: KeyMode) -> Self {
        Self { mode, which }
    }

    pub fn get(self) -> bool {
        self.mode.get() == self.which
    }

    pub fn get_untracked(self) -> bool {
        self.mode.get_untracked() == self.which
    }

    pub fn set(self, on: bool) {
        if on {
            self.mode.set(self.which);
        } else if self.get_untracked() {
            self.mode.set(KeyMode::Bar);
        }
    }
}
// }}}

#[derive(Clone, Copy)]
pub struct EditKeys {
    pub sync: Sync,
    /// The plan of the item being edited
    pub plan: Signal<Option<ShortId>>,
    pub draft: RwSignal<Option<Draft>>,
    /// The item the bar is for, edited or only selected
    pub item: Signal<Option<PlanNode>>,
    /// Selected along with it, whose statuses its keys set too
    pub also: Signal<Vec<PlanNode>>,
    pub mode: RwSignal<KeyMode>,
    /// A worker row being changed
    pub choosing: RwSignal<Option<editor::Choosing>>,
    /// What the affinities' keys ask of the card
    pub affine: editor::AffinityKeys,
    pub searching: RwSignal<bool>,
    pub jump: RwSignal<u32>,
    /// A click on nothing, which picks the top level while a group is picked
    pub on_nothing: Callback<()>,
    /// Where a key on a selected item asks for a pick or the days to start
    pub session: EditSession,
    /// Opens the selected item to edit
    pub open_selected: Callback<()>,
    pub save: Callback<()>,
    /// Asks to delete the item the bar is for
    pub delete: Callback<()>,
    /// While a mode of the page's own has the keys, or the chart is not showing
    pub paused: Signal<bool>,
}

// impl EditKeys {{{
impl EditKeys {
    /// The arrow, delete and escape keys that go with the letters, registered once per page
    pub fn listen(self) {
        let mode = self.mode;
        let draft = self.draft;
        Effect::new(move |_| {
            let card = draft.with(|d| d.as_ref().is_some_and(|d| d.node.has_card()));
            if !card && mode.get_untracked().on_card() {
                mode.set(KeyMode::Bar);
            }
        });
        let statuses = ModeFlag::new(mode, KeyMode::Statuses);
        Effect::new(move |_| {
            self.item.track();
            statuses.set(false);
        });
        crate::keyscope::Scope::new(
            crate::keyscope::Kind::Mode,
            move || statuses.get(),
            Callback::new(move |()| statuses.set(false)),
        );
        // the keys of the mode the bar is in, then those that work anywhere on the chart
        crate::ui::window_capture("keydown", move |ev: web_sys::KeyboardEvent| {
            let Some(name) = crate::keyscope::page_key(&ev) else {
                return;
            };
            if self.paused.try_get_untracked().unwrap_or(true) {
                return;
            }
            if self.table().is_some_and(|table| table.run(&self, &name)) {
                ev.prevent_default();
            }
        });
    }

    /// The keys of what the bar is doing
    fn table(&self) -> Option<&'static Table<EditKeys>> {
        if self.paused.try_get_untracked().unwrap_or(true) {
            return None;
        }
        let (open, pick) = self
            .draft
            .try_with_untracked(|d| (d.is_some(), d.as_ref().and_then(|d| d.pick)))?;
        Some(match self.mode.try_get_untracked()? {
            KeyMode::Statuses if open => &STATUS_EDITING,
            KeyMode::Statuses => &STATUS_KEYS,
            KeyMode::Workers(_) => &WORKER_KEYS,
            KeyMode::Affinities { .. } => &AFFINITY_KEYS,
            KeyMode::Days => return None,
            KeyMode::Bar => match (open, pick) {
                (_, Some(Pick::Day)) => &DAY_KEYS,
                (_, Some(_)) => &PICK_KEYS,
                (true, None) => &EDIT_KEYS,
                (false, None) => &SELECTED_KEYS,
            },
        })
    }

    fn affinity_rows(&self) -> usize {
        let Some(plan) = self.plan.get_untracked() else {
            return 0;
        };
        self.sync
            .with_plan_untracked(plan, |p| {
                self.draft
                    .with_untracked(|d| Some(d.as_ref()?.affinity_rows(p).len()))
            })
            .unwrap_or(0)
    }

    fn mark_affinity(&self, by: i32) {
        let last = self.affinity_rows().saturating_sub(1);
        self.mode.update(|m| {
            if let KeyMode::Affinities { at, .. } = m {
                *at = at.saturating_add_signed(by as isize).min(last);
            }
        });
    }

    fn remove_affinity(&self) {
        let Some(plan) = self.plan.get_untracked() else {
            return;
        };
        let Some(at) = self.mode.get_untracked().affinity() else {
            return;
        };
        self.sync.with_plan_untracked(plan, |p| {
            self.draft.update(|d| {
                if let Some(d) = d {
                    d.remove_affinity_row(p, at);
                }
            });
            Some(())
        });
    }

    fn staff(&self, f: &Staffing<'_>) {
        let Some(mut at) = self.mode.get_untracked().worker() else {
            return;
        };
        self.draft.update(|d| {
            if let Some(d) = d {
                f(&mut d.allocations, &mut at);
                at = at.min(d.allocations.len().saturating_sub(1));
            }
        });
        self.mode.set(KeyMode::Workers(at));
    }

    fn light(&self, pick: Pick) {
        self.draft.update(|d| {
            if let Some(d) = d {
                d.pick(pick)
            }
        });
    }
}
// }}}

// the modes' keys {{{
impl EditKeys {
    fn on_task(&self) -> bool {
        self.draft.with_untracked(|d| {
            d.as_ref()
                .is_some_and(|d| matches!(d.node, PlanNode::Task(_)))
        })
    }

    /// A task's workers only: a delay or buffer has its affinities alone
    fn staff_task(&self, f: &Staffing<'_>) -> bool {
        if !self.on_task() {
            return false;
        }
        self.staff(f);
        true
    }

    /// A new row, its kinds listed
    fn add_worker(&self) -> bool {
        if !self.on_task() {
            return false;
        }
        let row = editor::add_row(self.draft, self.choosing);
        self.mode.set(KeyMode::Workers(row));
        true
    }

    /// The marked row, or a new one when there are none
    fn marked_row(&self) -> Option<(usize, bool)> {
        if !self.on_task() {
            return None;
        }
        let rows = self
            .draft
            .with_untracked(|d| d.as_ref().map_or(0, |d| d.allocations.len()));
        let at = self.mode.get_untracked().worker().filter(|at| *at < rows);
        Some(match at {
            Some(at) => (at, false),
            None => {
                let row = editor::add_row(self.draft, self.choosing);
                self.mode.set(KeyMode::Workers(row));
                (row, true)
            }
        })
    }

    /// Makes the marked row a placeholder, or picks a person or a collection for it
    fn make(&self, key: &str) -> bool {
        let Some(kind) = WorkerKind::ALL.into_iter().find(|k| k.key() == key) else {
            return false;
        };
        let Some((row, fresh)) = self.marked_row() else {
            return false;
        };
        editor::choose(self.draft, self.choosing, row, kind, fresh);
        true
    }

    /// Lists the kinds of the marked row
    fn list_kinds(&self) -> bool {
        let Some((row, fresh)) = self.marked_row() else {
            return false;
        };
        self.choosing.set(Some(editor::Choosing {
            row,
            step: editor::Step::Kinds,
            fresh,
        }));
        true
    }

    /// Picks again who the marked row is: its person or its collection
    fn edit_worker(&self) -> bool {
        let Some(at) = self.mode.get_untracked().worker() else {
            return false;
        };
        let kind = self.draft.with_untracked(|d| {
            let a = d.as_ref()?.allocations.get(at)?;
            Some(WorkerKind::of(&a.worker))
        });
        match kind {
            Some(kind @ (WorkerKind::Person | WorkerKind::Collection)) => {
                editor::choose(self.draft, self.choosing, at, kind, false);
                true
            }
            _ => false,
        }
    }

    fn set_status(&self, key: &str) -> bool {
        let (Some(PlanNode::Task(task)), Some(plan)) = (self.bar_item(), self.plan.get_untracked())
        else {
            return false;
        };
        let now = self.sync.with_plan_untracked(plan, |p| {
            Some(p.tasks().get(&task)?.persistent_state().status)
        });
        let to = match key {
            "s" => now.map(crate::context::next),
            "n" => Some(Status::NotStarted),
            "i" => Some(Status::InProgress),
            "o" => Some(Status::OnHold),
            "c" => Some(Status::Completed),
            "d" => Some(Status::Dropped),
            _ => return false,
        };
        self.mode.set(KeyMode::Bar);
        let Some(to) = to else {
            return true;
        };
        crate::mine::set_status_with(self.sync, plan, task, to);
        // a selection's statuses go together, as a click on one does
        if self.draft.with_untracked(Option::is_none) {
            for other in self.also.get_untracked() {
                if let PlanNode::Task(other) = other
                    && other != task
                {
                    crate::mine::set_status_with(self.sync, plan, other, to);
                }
            }
        }
        true
    }

    fn leave_card(&self) -> bool {
        self.mode.set(KeyMode::Bar);
        true
    }

    /// Ends picking, or holding the day
    fn stop_picking(&self) {
        self.edit_draft(|d| {
            if let Some(pick) = d.pick {
                d.pick(pick);
            }
        });
    }
}

impl EditKeys {
    /// The item the bar is for, unless another is being edited, as a new one is while the one
    /// selected under it keeps the bar
    fn bar_item(&self) -> Option<PlanNode> {
        let item = self.item.get_untracked()?;
        let other = self
            .draft
            .with_untracked(|d| d.as_ref().is_some_and(|d| d.node != item));
        (!other).then_some(item)
    }

    /// The item the bar is for, while it is only selected
    fn selected(&self) -> Option<PlanNode> {
        let open = self.draft.with_untracked(Option::is_some);
        self.item.get_untracked().filter(|_| !open)
    }

    /// Opens the selected item, starting `pick` once it is open
    fn open_picking(&self, pick: Option<Pick>) -> bool {
        if self.selected().is_none() {
            return false;
        }
        self.session.grabbing.set_value(pick);
        self.open_selected.run(());
        true
    }

    /// A task lists its statuses; a buffer pins or unpins its start
    fn statuses_or_pin(&self) -> bool {
        match (self.bar_item(), self.plan.get_untracked()) {
            (Some(PlanNode::Task(_)), _) => self.mode.set(KeyMode::Statuses),
            (Some(PlanNode::PlanBuffer(buffer)), Some(plan)) => {
                crate::context::toggle_pin(self.sync, plan, buffer)
            }
            _ => return false,
        }
        true
    }

    fn light_on(&self, key: &str) -> bool {
        let pick = match key {
            "d" => Pick::Before,
            "f" => Pick::After,
            _ => Pick::Group,
        };
        self.light(pick);
        true
    }

    /// Its day, held first if it is not
    fn take_hold(&self) -> bool {
        let editing = self
            .draft
            .with_untracked(|d| d.as_ref().map(|d| (d.node, d.pin().is_some())));
        let copy = self
            .draft
            .with_untracked(|d| d.as_ref().is_some_and(|d| d.shared_from.is_some()));
        let Some((node, held)) = editing.filter(|(node, _)| node.can_hold() && !copy) else {
            return false;
        };
        if !held && let Some(plan) = self.plan.get_untracked() {
            crate::context::hold_next(self.sync, plan, self.draft);
        }
        let _ = node;
        self.light(Pick::Day);
        true
    }

    fn edit_draft(&self, f: impl FnOnce(&mut Draft)) -> bool {
        self.draft.update(|d| {
            if let Some(d) = d {
                f(d)
            }
        });
        true
    }
}

// the tables {{{
pub static CHART_KEYS: Table<EditKeys> = Table {
    name: "Anywhere on the chart",
    rows: CHART_ROWS,
    parent: None,
    leave: None,
};

pub static SELECTED_KEYS: Table<EditKeys> = Table {
    name: "With an item selected",
    rows: SELECTED_ROWS,
    parent: Some(&CHART_KEYS),
    leave: None,
};

pub static EDIT_KEYS: Table<EditKeys> = Table {
    name: "Creating or editing",
    rows: EDIT_ROWS,
    parent: Some(&CHART_KEYS),
    leave: None,
};

pub static PICK_KEYS: Table<EditKeys> = Table {
    name: "Picking what it waits for, what waits for it, or its group",
    rows: PICK_ROWS,
    parent: Some(&EDIT_KEYS),
    leave: Some(EditKeys::stop_picking),
};

pub static DAY_KEYS: Table<EditKeys> = Table {
    name: "With its day taken hold of",
    rows: DAY_ROWS,
    parent: Some(&EDIT_KEYS),
    leave: Some(EditKeys::stop_picking),
};

fn close_statuses(k: &EditKeys) {
    k.mode.set(KeyMode::Bar);
}

/// Listed for an item only selected
pub static STATUS_KEYS: Table<EditKeys> = Table {
    name: "With the statuses listed",
    rows: STATUS_ROWS,
    parent: Some(&SELECTED_KEYS),
    leave: Some(close_statuses),
};

/// Listed for the item being edited
pub static STATUS_EDITING: Table<EditKeys> = Table {
    name: "With the statuses listed",
    rows: STATUS_ROWS,
    parent: Some(&EDIT_KEYS),
    leave: Some(close_statuses),
};

pub static WORKER_KEYS: Table<EditKeys> = Table {
    name: "On the workers",
    rows: WORKER_ROWS,
    parent: Some(&EDIT_KEYS),
    leave: Some(|k| {
        k.leave_card();
    }),
};

pub static AFFINITY_KEYS: Table<EditKeys> = Table {
    name: "On the affinities",
    rows: AFFINITY_ROWS,
    parent: Some(&WORKER_KEYS),
    leave: Some(|k| {
        if let KeyMode::Affinities { worker, .. } = k.mode.get_untracked() {
            k.mode.set(KeyMode::Workers(worker));
        }
    }),
};
// }}}

const CHART_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["/"],
        also: &[],
        inherit: true,
        about: "Search the plan, or while picking, search for one to pick",
        action: Action::Run(|k, _| {
            k.searching.set(true);
            true
        }),
    },
    doc(
        &["↑", "↓", "←", "→"],
        "Select the nearest item that way, or with nothing selected scroll the chart; k j h l \
         too, where nothing else takes them",
    ),
    doc(&["enter"], "With nothing selected, select the first item"),
    Binding {
        keys: &["t"],
        also: &[],
        inherit: true,
        about: "Jump to today",
        action: Action::Run(|k, _| {
            k.jump.update(|n| *n += 1);
            true
        }),
    },
    doc(
        &["v"],
        "View options: then l list, a collapse or expand all plans, m my items, s split by person, \
         d dropped items",
    ),
    doc(
        &["shift"],
        "Hold to show the handles of the item the pointer is near",
    ),
    doc(&["?"], "This help"),
    doc(
        &["ctrl", "k"],
        "Go to a page or plan, from anywhere in the app",
    ),
];

const SELECTED_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["e"],
        also: &[],
        inherit: true,
        about: "Edit it",
        action: Action::Run(|k, _| k.open_picking(None)),
    },
    Binding {
        keys: &["s"],
        also: &[],
        inherit: true,
        about: "List its statuses (a task), or pin or unpin its start (a buffer)",
        action: Action::Run(|k, _| k.statuses_or_pin()),
    },
    Binding {
        keys: &["d"],
        also: &[],
        inherit: true,
        about: "Pick what it waits for, with clicks or the search",
        action: Action::Run(|k, _| k.open_picking(Some(Pick::Before))),
    },
    Binding {
        keys: &["f"],
        also: &[],
        inherit: true,
        about: "Pick what waits for it",
        action: Action::Run(|k, _| k.open_picking(Some(Pick::After))),
    },
    Binding {
        keys: &["g"],
        also: &[],
        inherit: true,
        about: "Pick its group: click a group, or nothing for the top level",
        action: Action::Run(|k, _| k.open_picking(Some(Pick::Group))),
    },
    Binding {
        keys: &["c"],
        also: &[],
        inherit: true,
        about: "Edit it and take hold of the day it is held to",
        action: Action::Run(|k, _| {
            k.selected().is_some_and(|n| n.can_hold()) && k.open_picking(Some(Pick::Day))
        }),
    },
    Binding {
        keys: &["l"],
        also: &[],
        inherit: true,
        about: "Edit it, typing its days",
        action: Action::Run(|k, _| {
            k.session.lengthening.set_value(k.selected().is_some());
            k.open_picking(None)
        }),
    },
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        inherit: false,
        about: "Delete it, after asking, as backspace does",
        action: Action::Run(|k, _| {
            k.delete.run(());
            true
        }),
    },
    doc(&["escape"], "Let go of it"),
];

const EDIT_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["n"],
        also: &[],
        inherit: true,
        about: "Type in its name, at the end",
        action: Action::Run(|_, _| {
            name_box_end();
            true
        }),
    },
    doc(&["tab"], "Leave the name for these keys"),
    Binding {
        keys: &["l"],
        also: &[],
        inherit: true,
        about: "Type its days",
        action: Action::Run(|k, _| {
            let lasts = k
                .draft
                .with_untracked(|d| d.as_ref().is_some_and(|d| d.duration.is_some()));
            if lasts {
                k.mode.set(KeyMode::Days);
            }
            lasts
        }),
    },
    Binding {
        keys: &["w"],
        also: &[],
        inherit: true,
        about: "Put the keys on its workers card: a task's workers, or the affinities of a task, delay or buffer",
        action: Action::Run(|k, _| {
            let card = k
                .draft
                .with_untracked(|d| d.as_ref().is_some_and(|d| d.node.has_card()));
            if card {
                k.mode.set(KeyMode::Workers(0));
            }
            card
        }),
    },
    Binding {
        keys: &["d", "f", "g"],
        also: &[],
        inherit: true,
        about: "Pick what it waits for, what waits for it, or its group",
        action: Action::Run(|k, key| k.light_on(key)),
    },
    Binding {
        keys: &["c"],
        also: &[],
        inherit: true,
        about: "Take hold of its day, holding it first; again goes round start, end and none",
        action: Action::Run(|k, _| k.take_hold()),
    },
    Binding {
        keys: &["s"],
        also: &[],
        inherit: true,
        about: "List its statuses (a task), or pin or unpin its start (a buffer)",
        action: Action::Run(|k, _| k.statuses_or_pin()),
    },
    Binding {
        keys: &["enter"],
        also: &[],
        inherit: true,
        about: "Save it",
        action: Action::Run(|k, _| {
            k.save.run(());
            true
        }),
    },
    doc(
        &["escape"],
        "End a pick, then leave it, asking first when there are changes",
    ),
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        inherit: false,
        about: "Delete it, after asking, as backspace does",
        action: Action::Run(|k, _| {
            k.delete.run(());
            true
        }),
    },
];

const PICK_ROWS: &[Binding<EditKeys>] = &[
    doc(
        &["click"],
        "Link it, or take the link away; a group puts it in it",
    ),
    Binding {
        keys: &["d", "f", "g"],
        also: &[],
        inherit: false,
        about: "Pick the other side or the group instead; the same again stops picking",
        action: Action::Run(|k, key| k.light_on(key)),
    },
    Binding {
        keys: &["/"],
        also: &[],
        inherit: false,
        about: "Search for one to pick, enter picking it",
        action: Action::Run(|k, _| {
            k.searching.set(true);
            true
        }),
    },
    Binding {
        keys: &["t"],
        also: &[],
        inherit: false,
        about: "Picking its group, the top level",
        action: Action::Run(|k, _| {
            let group = k
                .draft
                .with_untracked(|d| d.as_ref().is_some_and(|d| d.pick == Some(Pick::Group)));
            if group {
                k.on_nothing.run(());
            }
            group
        }),
    },
    doc(&["escape"], "Stop picking, as a click on nothing does"),
];

const DAY_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["←", "→"],
        also: &["h", "l"],
        inherit: false,
        about: "Move the day a day either way, as h and l do, or move the pointer",
        action: Action::Run(|k, key| {
            k.edit_draft(|d| d.aim_by(if matches!(key, "→" | "l") { 1 } else { -1 }))
        }),
    },
    Binding {
        keys: &["enter"],
        also: &[],
        inherit: false,
        about: "Put it there, as a click on a day does",
        action: Action::Run(|k, _| k.edit_draft(Draft::aimed)),
    },
    Binding {
        keys: &["e", "f", "d"],
        also: &[],
        inherit: false,
        about: "Hold it no earlier, exactly, or no later (a deadline)",
        action: Action::Run(|k, key| {
            let held = match key {
                "e" => Held::Earliest,
                "f" => Held::Fixed,
                _ => Held::Latest,
            };
            k.edit_draft(|d| d.hold_as(held))
        }),
    },
    Binding {
        keys: &["c"],
        also: &[],
        inherit: false,
        about: "Go round holding its start, its end, or nothing",
        action: Action::Run(|k, _| {
            if let Some(plan) = k.plan.get_untracked() {
                crate::context::hold_next(k.sync, plan, k.draft);
            }
            true
        }),
    },
    doc(&["escape"], "Leave it where it was"),
];

fn down(key: &str) -> bool {
    matches!(key, "↓" | "j")
}

const STATUS_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["s"],
        also: &[],
        inherit: false,
        about: "The next status, as the button shows",
        action: Action::Run(|k, key| k.set_status(key)),
    },
    Binding {
        keys: &["n", "i", "o", "c", "d"],
        also: &[],
        inherit: false,
        about: "Not started, in progress, on hold, complete, dropped",
        action: Action::Run(|k, key| k.set_status(key)),
    },
    doc(&["escape"], "Close them"),
];

const WORKER_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["↑", "↓"],
        also: &["k", "j"],
        inherit: false,
        about: "Move along them, as k and j do",
        action: Action::Run(|k, key| match down(key) {
            true => k.staff_task(&|_, at| *at += 1),
            false => k.staff_task(&|_, at| *at = at.saturating_sub(1)),
        }),
    },
    Binding {
        keys: &["←", "→"],
        also: &[],
        inherit: false,
        about: "Fewer or more hours a day",
        action: Action::Run(|k, key| match key == "→" {
            true => k.staff_task(&|a, at| hours_by(a, *at, 1)),
            false => k.staff_task(&|a, at| hours_by(a, *at, -1)),
        }),
    },
    Binding {
        keys: &["a"],
        also: &[],
        inherit: false,
        about: "Add a worker, its kinds listed with the placeholder first",
        action: Action::Run(|k, _| k.add_worker()),
    },
    Binding {
        keys: &["p", "o", "l"],
        also: &[],
        inherit: false,
        about: "Make the marked one a placeholder, a person picked from the list, or a collection picked in its window; giving up leaves it as it was",
        action: Action::Run(|k, key| k.make(key)),
    },
    Binding {
        keys: &["t"],
        also: &[],
        inherit: false,
        about: "List the kinds the marked one can be",
        action: Action::Run(|k, _| k.list_kinds()),
    },
    Binding {
        keys: &["e"],
        also: &[],
        inherit: false,
        about: "Pick again who the marked one is, from its list or window",
        action: Action::Run(|k, _| k.edit_worker()),
    },
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        inherit: false,
        about: "Take the marked one away, as backspace does",
        action: Action::Run(|k, _| {
            k.staff_task(&|a, at| {
                if *at < a.len() {
                    a.remove(*at);
                }
            })
        }),
    },
    Binding {
        keys: &["i"],
        also: &[],
        inherit: false,
        about: "Put the keys on the affinities",
        action: Action::Run(|k, _| match k.mode.get_untracked() {
            KeyMode::Workers(worker) => {
                k.mode.set(KeyMode::Affinities { worker, at: 0 });
                true
            }
            _ => false,
        }),
    },
    Binding {
        keys: &["w"],
        also: &[],
        inherit: false,
        about: "Leave them, as escape does",
        action: Action::Run(|k, _| k.leave_card()),
    },
];

const AFFINITY_ROWS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["↑", "↓"],
        also: &["k", "j"],
        inherit: false,
        about: "Move along them, as k and j do",
        action: Action::Run(|k, key| {
            k.mark_affinity(if down(key) { 1 } else { -1 });
            true
        }),
    },
    Binding {
        keys: &["e"],
        also: &[],
        inherit: false,
        about: "Change the marked one, from its list",
        action: Action::Run(|k, _| {
            k.affine.open.set(k.mode.get_untracked().affinity());
            true
        }),
    },
    Binding {
        keys: &["a"],
        also: &[],
        inherit: false,
        about: "Add another, its list open to search",
        action: Action::Run(|k, _| {
            k.affine.add();
            true
        }),
    },
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        inherit: false,
        about: "Take the marked one away, as backspace does; the next takes the place of the first",
        action: Action::Run(|k, _| {
            k.remove_affinity();
            true
        }),
    },
    Binding {
        keys: &["w"],
        also: &[],
        inherit: false,
        about: "Leave the card",
        action: Action::Run(|k, _| k.leave_card()),
    },
    doc(&["escape"], "Back to the workers"),
];
// }}}

// helpers {{{

/// Clamped to 0..=8 hours a day
fn hours_by(asked: &mut [Allocation], at: usize, by: i8) {
    if let Some(a) = asked.get_mut(at) {
        let hours = a.hours.get().saturating_add_signed(by).min(8);
        a.hours = plinko::availability::workload::Workload::new_const(hours);
    }
}

fn name_box_end() {
    use wasm_bindgen::JsCast;
    let input = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector("textarea.namebox").ok().flatten())
        .and_then(|i| i.dyn_into::<web_sys::HtmlTextAreaElement>().ok());
    if let Some(input) = input {
        let _ = input.focus();
        let end = input.value().encode_utf16().count() as u32;
        let _ = input.set_selection_range(end, end);
    }
}
// }}}
