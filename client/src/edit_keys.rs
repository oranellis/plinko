//! The keys for the item being edited, shared by a plan's page and the page of all plans.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    planner::items::{
        dependency::PlanNode,
        task::{Status, Worker},
    },
};

use crate::model::NodeKind;
use crate::{
    draft::{Draft, Pick},
    editor,
    gantt::shift::Held,
    keyscope::{Binding, doc},
    session::EditSession,
    sync::Sync,
};
// }}}

/// A key's change to a task's workers and to the cursor row
type Staffing<'a> = dyn Fn(&mut Vec<(Worker, u8)>, &mut usize) + 'a;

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
    /// A worker row whose list should open
    pub open_row: RwSignal<Option<usize>>,
    /// Opens the window that adds workers by collection
    pub collect: RwSignal<bool>,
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
            let mode = self.mode.try_get_untracked();
            // a selected item's keys still open it from its status list
            let used = self
                .table()
                .is_some_and(|table| crate::keyscope::run(table, &self, &name))
                || (mode == Some(KeyMode::Statuses)
                    && crate::keyscope::run(SELECTED_KEYS, &self, &name))
                || (mode == Some(KeyMode::Bar) && crate::keyscope::run(CHART_KEYS, &self, &name));
            if used {
                ev.prevent_default();
            }
        });
    }

    /// The keys of what the bar is doing
    fn table(&self) -> Option<&'static [Binding<EditKeys>]> {
        if self.paused.try_get_untracked().unwrap_or(true) {
            return None;
        }
        match self.mode.try_get_untracked()? {
            KeyMode::Statuses => Some(STATUS_KEYS),
            KeyMode::Workers(_) => Some(WORKER_KEYS),
            KeyMode::Affinities { .. } => Some(AFFINITY_KEYS),
            KeyMode::Days => None,
            KeyMode::Bar => {
                let (open, pick) = self
                    .draft
                    .with_untracked(|d| (d.is_some(), d.as_ref().and_then(|d| d.pick)));
                Some(match (open, pick) {
                    (_, Some(Pick::Day)) => DAY_KEYS,
                    (_, Some(_)) => PICK_KEYS,
                    (true, None) => EDIT_KEYS,
                    (false, None) => SELECTED_KEYS,
                })
            }
        }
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

    fn add_worker(&self) -> bool {
        if !self.on_task() {
            return false;
        }
        let Some(plan) = self.plan.get_untracked() else {
            return false;
        };
        let asked = self.draft.with_untracked(|d| {
            d.as_ref()
                .map(|d| d.allocations.clone())
                .unwrap_or_default()
        });
        let Some(next) = editor::next_worker(self.sync, plan, &asked) else {
            self.sync
                .notice
                .set(Some("Everyone in the plan already works on it".to_string()));
            return true;
        };
        self.staff(&|a, at| {
            a.push((next.clone(), 4));
            *at = a.len() - 1;
        });
        self.open_row.set(self.mode.get_untracked().worker());
        true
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
        let Some((node, held)) = editing.filter(|(node, _)| node.can_hold()) else {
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

/// Anywhere on the chart, after the keys of whatever the bar is doing
pub const CHART_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["/"],
        also: &[],
        about: "Search the plan, or while picking, search for one to pick",
        run: Some(|k, _| {
            k.searching.set(true);
            true
        }),
    },
    doc(
        &["↑", "↓", "←", "→"],
        "Select the nearest item that way, or with nothing selected the first",
    ),
    Binding {
        keys: &["t"],
        also: &[],
        about: "Jump to today",
        run: Some(|k, _| {
            k.jump.update(|n| *n += 1);
            true
        }),
    },
    doc(
        &["v"],
        "View options: then l list, m my items, s split by person",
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

pub const SELECTED_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["e"],
        also: &[],
        about: "Edit it",
        run: Some(|k, _| k.open_picking(None)),
    },
    Binding {
        keys: &["s"],
        also: &[],
        about: "List its statuses (a task), or pin or unpin its start (a buffer)",
        run: Some(|k, _| k.statuses_or_pin()),
    },
    Binding {
        keys: &["d"],
        also: &[],
        about: "Pick what it waits for, with clicks or the search",
        run: Some(|k, _| k.open_picking(Some(Pick::Before))),
    },
    Binding {
        keys: &["f"],
        also: &[],
        about: "Pick what waits for it",
        run: Some(|k, _| k.open_picking(Some(Pick::After))),
    },
    Binding {
        keys: &["g"],
        also: &[],
        about: "Pick its group: click a group, or nothing for the top level",
        run: Some(|k, _| k.open_picking(Some(Pick::Group))),
    },
    Binding {
        keys: &["c"],
        also: &[],
        about: "Edit it and take hold of the day it is held to",
        run: Some(|k, _| {
            k.selected().is_some_and(|n| n.can_hold()) && k.open_picking(Some(Pick::Day))
        }),
    },
    Binding {
        keys: &["l"],
        also: &[],
        about: "Edit it, typing its days",
        run: Some(|k, _| {
            k.session.lengthening.set_value(k.selected().is_some());
            k.open_picking(None)
        }),
    },
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        about: "Delete it, after asking, as backspace does",
        run: Some(|k, _| {
            k.delete.run(());
            true
        }),
    },
    doc(&["escape"], "Let go of it"),
];

pub const EDIT_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["n"],
        also: &[],
        about: "Type in its name, at the end",
        run: Some(|_, _| {
            name_box_end();
            true
        }),
    },
    doc(&["tab"], "Leave the name for these keys"),
    Binding {
        keys: &["l"],
        also: &[],
        about: "Type its days",
        run: Some(|k, _| {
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
        about: "Put the keys on its workers card: a task's workers, or the affinities of a task, delay or buffer",
        run: Some(|k, _| {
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
        about: "Pick what it waits for, what waits for it, or its group",
        run: Some(|k, key| k.light_on(key)),
    },
    Binding {
        keys: &["c"],
        also: &[],
        about: "Take hold of its day, holding it first; again goes round start, end and none",
        run: Some(|k, _| k.take_hold()),
    },
    Binding {
        keys: &["s"],
        also: &[],
        about: "List its statuses (a task), or pin or unpin its start (a buffer)",
        run: Some(|k, _| k.statuses_or_pin()),
    },
    Binding {
        keys: &["enter"],
        also: &[],
        about: "Save it",
        run: Some(|k, _| {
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
        about: "Delete it, after asking, as backspace does",
        run: Some(|k, _| {
            k.delete.run(());
            true
        }),
    },
];

pub const PICK_KEYS: &[Binding<EditKeys>] = &[
    doc(
        &["click"],
        "Link it, or take the link away; a group puts it in it",
    ),
    Binding {
        keys: &["/"],
        also: &[],
        about: "Search for one to pick, enter picking it",
        run: Some(|k, _| {
            k.searching.set(true);
            true
        }),
    },
    Binding {
        keys: &["t"],
        also: &[],
        about: "Picking its group, the top level",
        run: Some(|k, _| {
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

pub const DAY_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["←", "→"],
        also: &["h", "l"],
        about: "Move the day a day either way, as h and l do, or move the pointer",
        run: Some(|k, key| {
            k.edit_draft(|d| d.aim_by(if matches!(key, "→" | "l") { 1 } else { -1 }))
        }),
    },
    Binding {
        keys: &["enter"],
        also: &[],
        about: "Put it there, as a click on a day does",
        run: Some(|k, _| k.edit_draft(Draft::aimed)),
    },
    Binding {
        keys: &["e", "f", "d"],
        also: &[],
        about: "Hold it no earlier, exactly, or no later (a deadline)",
        run: Some(|k, key| {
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
        about: "Go round holding its start, its end, or nothing",
        run: Some(|k, _| {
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

pub const STATUS_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["s"],
        also: &[],
        about: "The next status, as the button shows",
        run: Some(|k, key| k.set_status(key)),
    },
    Binding {
        keys: &["n", "i", "o", "c", "d"],
        also: &[],
        about: "Not started, in progress, on hold, complete, dropped",
        run: Some(|k, key| k.set_status(key)),
    },
    doc(&["escape"], "Close them"),
];

pub const WORKER_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["↑", "↓"],
        also: &["k", "j"],
        about: "Move along them, as k and j do",
        run: Some(|k, key| match down(key) {
            true => k.staff_task(&|_, at| *at += 1),
            false => k.staff_task(&|_, at| *at = at.saturating_sub(1)),
        }),
    },
    Binding {
        keys: &["←", "→"],
        also: &["h", "l"],
        about: "Fewer or more hours a day, as h and l do",
        run: Some(|k, key| match matches!(key, "→" | "l") {
            true => k.staff_task(&|a, at| hours_by(a, *at, 1)),
            false => k.staff_task(&|a, at| hours_by(a, *at, -1)),
        }),
    },
    Binding {
        keys: &["a"],
        also: &[],
        about: "Add a person, their list open to search",
        run: Some(|k, _| k.add_worker()),
    },
    Binding {
        keys: &["f"],
        also: &[],
        about: "Add from a collection: a group, or everyone, and tags they all have",
        run: Some(|k, _| {
            let task = k.on_task();
            if task {
                k.collect.set(true);
            }
            task
        }),
    },
    Binding {
        keys: &["c"],
        also: &[],
        about: "Change who the marked one is, from its list or window",
        run: Some(|k, _| {
            let task = k.on_task();
            let rows = k
                .draft
                .with_untracked(|d| d.as_ref().map_or(0, |d| d.allocations.len()));
            if task {
                k.open_row
                    .set(k.mode.get_untracked().worker().filter(|at| *at < rows));
            }
            task
        }),
    },
    Binding {
        keys: &["p"],
        also: &[],
        about: "Add a placeholder",
        run: Some(|k, _| {
            k.staff_task(
                &|a, at| match a.iter().position(|(w, _)| *w == Worker::Placeholder) {
                    Some(there) => *at = there,
                    None => {
                        a.push((Worker::Placeholder, 4));
                        *at = a.len() - 1;
                    }
                },
            )
        }),
    },
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        about: "Take the marked one away, as backspace does",
        run: Some(|k, _| {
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
        about: "Put the keys on the affinities",
        run: Some(|k, _| match k.mode.get_untracked() {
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
        about: "Leave them, as escape does",
        run: Some(|k, _| k.leave_card()),
    },
];

pub const AFFINITY_KEYS: &[Binding<EditKeys>] = &[
    Binding {
        keys: &["↑", "↓"],
        also: &["k", "j"],
        about: "Move along them, as k and j do",
        run: Some(|k, key| {
            k.mark_affinity(if down(key) { 1 } else { -1 });
            true
        }),
    },
    Binding {
        keys: &["c"],
        also: &[],
        about: "Change the marked one, from its list",
        run: Some(|k, _| {
            k.affine.open.set(k.mode.get_untracked().affinity());
            true
        }),
    },
    Binding {
        keys: &["a"],
        also: &[],
        about: "Add another, its list open to search",
        run: Some(|k, _| {
            k.affine.add();
            true
        }),
    },
    Binding {
        keys: &["delete"],
        also: &["backspace"],
        about: "Take the marked one away, as backspace does; the next takes the place of the first",
        run: Some(|k, _| {
            k.remove_affinity();
            true
        }),
    },
    Binding {
        keys: &["w"],
        also: &[],
        about: "Leave the card",
        run: Some(|k, _| k.leave_card()),
    },
    doc(&["escape"], "Back to the workers"),
];
// }}}

// helpers {{{

/// Clamped to 0..=8 hours a day
fn hours_by(asked: &mut [(Worker, u8)], at: usize, by: i8) {
    if let Some((_, hours)) = asked.get_mut(at) {
        *hours = hours.saturating_add_signed(by).min(8);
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
