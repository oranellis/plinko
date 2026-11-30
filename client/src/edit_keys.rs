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

use crate::{
    draft::{Draft, Pick},
    editor,
    gantt::shift::Held,
    plan::{on_key, window_open},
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
}

// impl EditKeys {{{
impl EditKeys {
    /// The arrow, delete and escape keys that go with the letters, registered once per page
    pub fn listen(self) {
        let mode = self.mode;
        let draft = self.draft;
        Effect::new(move |_| {
            let card = draft.with(|d| d.as_ref().is_some_and(|d| has_card(d.node)));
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
        let now = move || mode.try_get_untracked().unwrap_or_default();
        let on_affinities = move || now().affinity().is_some() && !window_open();
        on_key(
            "ArrowDown",
            on_affinities,
            Callback::new(move |()| self.mark_affinity(1)),
        );
        on_key(
            "ArrowUp",
            on_affinities,
            Callback::new(move |()| self.mark_affinity(-1)),
        );
        for key in ["Delete", "Backspace"] {
            on_key(
                key,
                on_affinities,
                Callback::new(move |()| self.remove_affinity()),
            );
        }
        let on_workers = move || now().worker().is_some() && !window_open();
        let worker_key = move |f: fn(&mut Vec<(Worker, u8)>, &mut usize)| {
            Callback::new(move |()| self.staff(&f))
        };
        on_key("ArrowDown", on_workers, worker_key(|_, at| *at += 1));
        on_key(
            "ArrowUp",
            on_workers,
            worker_key(|_, at| *at = at.saturating_sub(1)),
        );
        on_key(
            "ArrowLeft",
            on_workers,
            worker_key(|a, at| hours_by(a, *at, -1)),
        );
        on_key(
            "ArrowRight",
            on_workers,
            worker_key(|a, at| hours_by(a, *at, 1)),
        );
        for key in ["Delete", "Backspace"] {
            on_key(
                key,
                on_workers,
                worker_key(|a, at| {
                    if *at < a.len() {
                        a.remove(*at);
                    }
                }),
            );
        }
        // while picking the held day, arrows move the aim and Enter places it, as a click would
        let picking_day = move || self.picking_day() && !window_open();
        let aim = move |days: i64| {
            Callback::new(move |()| {
                draft.update(|d| {
                    if let Some(d) = d {
                        d.aim_by(days)
                    }
                })
            })
        };
        on_key("ArrowLeft", picking_day, aim(-1));
        on_key("ArrowRight", picking_day, aim(1));
        on_key(
            "Enter",
            picking_day,
            Callback::new(move |()| {
                draft.update(|d| {
                    if let Some(d) = d {
                        d.aimed()
                    }
                })
            }),
        );
    }

    fn affinity_rows(&self) -> usize {
        let Some(plan) = self.plan.get_untracked() else {
            return 0;
        };
        self.sync.tenant.with_untracked(|t| {
            let p = t.as_ref().and_then(|t| t.plans().get(&plan));
            self.draft.with_untracked(|d| match (p, d) {
                (Some(p), Some(d)) => d.affinity_rows(p).len(),
                _ => 0,
            })
        })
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
        self.sync.tenant.with_untracked(|t| {
            let Some(p) = t.as_ref().and_then(|t| t.plans().get(&plan)) else {
                return;
            };
            self.draft.update(|d| {
                if let Some(d) = d {
                    d.remove_affinity_row(p, at);
                }
            });
        });
    }

    pub fn picking_day(&self) -> bool {
        self.draft
            .try_with_untracked(|d| d.as_ref().is_some_and(|d| d.pick == Some(Pick::Day)))
            .unwrap_or(false)
    }

    pub fn on_workers(&self) -> bool {
        self.mode
            .try_get_untracked()
            .is_some_and(|m| m.worker().is_some())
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

    /// A letter for the item being edited, or for the page; returns whether it was used
    pub fn letter(&self, key: char) -> bool {
        let sync = self.sync;
        let plan = self.plan.get_untracked();
        let draft = self.draft;
        let mode = self.mode.get_untracked();
        if let KeyMode::Affinities { at, .. } = mode {
            match key {
                'j' => self.mark_affinity(1),
                'k' => self.mark_affinity(-1),
                'c' => self.affine.open.set(Some(at)),
                'a' => self.affine.add(),
                'w' => self.mode.set(KeyMode::Bar),
                _ => return false,
            }
            return true;
        }
        if let KeyMode::Workers(worker) = mode {
            let task = draft.with_untracked(|d| {
                d.as_ref()
                    .is_some_and(|d| matches!(d.node, PlanNode::Task(_)))
            });
            match key {
                'i' => self.mode.set(KeyMode::Affinities { worker, at: 0 }),
                'w' => self.mode.set(KeyMode::Bar),
                // the rest are a task's workers
                _ if !task => return false,
                'j' => self.staff(&|_, at| *at += 1),
                'k' => self.staff(&|_, at| *at = at.saturating_sub(1)),
                'h' => self.staff(&|a, at| hours_by(a, *at, -1)),
                'l' => self.staff(&|a, at| hours_by(a, *at, 1)),
                'a' => {
                    let asked = draft.with_untracked(|d| {
                        d.as_ref()
                            .map(|d| d.allocations.clone())
                            .unwrap_or_default()
                    });
                    let Some(next) = plan.and_then(|p| editor::next_worker(sync, p, &asked)) else {
                        sync.notice
                            .set(Some("Everyone in the plan already works on it".to_string()));
                        return true;
                    };
                    self.staff(&|a, at| {
                        a.push((next.clone(), 4));
                        *at = a.len() - 1;
                    });
                    self.open_row.set(self.mode.get_untracked().worker());
                }
                'p' => self.staff(&|a, at| match a
                    .iter()
                    .position(|(w, _)| *w == Worker::Placeholder)
                {
                    Some(there) => *at = there,
                    None => {
                        a.push((Worker::Placeholder, 4));
                        *at = a.len() - 1;
                    }
                }),
                // open the row's worker list with the cursor in its search
                'c' => self.open_row.set(Some(worker)),
                'f' => self.collect.set(true),
                _ => return false,
            }
            return true;
        }
        let item = self.item.get_untracked();
        if let (true, Some(PlanNode::Task(task)), Some(plan)) =
            (mode == KeyMode::Statuses, item, plan)
        {
            let now = sync.tenant.with_untracked(|t| {
                let task = t.as_ref()?.plans().get(&plan)?.tasks().get(&task)?;
                Some(task.persistent_state().status)
            });
            let to = match key {
                's' => now.map(crate::context::next),
                'n' => Some(Status::NotStarted),
                'i' => Some(Status::InProgress),
                'o' => Some(Status::OnHold),
                'c' => Some(Status::Completed),
                'd' => Some(Status::Dropped),
                _ => return false,
            };
            self.mode.set(KeyMode::Bar);
            if let Some(to) = to {
                crate::mine::set_status_with(sync, plan, task, to);
            }
            return true;
        }
        let pick = draft.with_untracked(|d| d.as_ref().and_then(|d| d.pick));
        // picking a group, t picks the top level, as a click on nothing does
        if key == 't' && pick == Some(Pick::Group) {
            self.on_nothing.run(());
            return true;
        }
        if pick == Some(Pick::Day) {
            let held = match key {
                'h' | 'l' => {
                    let by = if key == 'h' { -1 } else { 1 };
                    draft.update(|d| {
                        if let Some(d) = d {
                            d.aim_by(by)
                        }
                    });
                    return true;
                }
                'e' => Held::Earliest,
                'f' => Held::Fixed,
                'd' => Held::Latest,
                // cycles: the other end, then not held
                'c' => {
                    if let Some(plan) = plan {
                        crate::context::hold_next(sync, plan, draft);
                    }
                    return true;
                }
                _ => return false,
            };
            draft.update(|d| {
                if let Some(d) = d {
                    d.hold_as(held)
                }
            });
            return true;
        }
        let editing = draft.with_untracked(|d| d.as_ref().map(|d| (d.node, d.pin().is_some())));
        let lasts = draft.with_untracked(|d| d.as_ref().is_some_and(|d| d.duration.is_some()));
        let affine = matches!(
            editing,
            Some((
                PlanNode::Task(_) | PlanNode::PlanDelay(_) | PlanNode::PlanBuffer(_),
                _
            ))
        );
        match (key, editing) {
            // a task opens its status list; a buffer toggles its pin
            ('s', _) => match (item, plan) {
                (Some(PlanNode::Task(_)), _) => self.mode.set(KeyMode::Statuses),
                (Some(PlanNode::PlanBuffer(buffer)), Some(plan)) => {
                    crate::context::toggle_pin(sync, plan, buffer)
                }
                _ => return false,
            },
            ('/', _) => self.searching.set(true),
            ('t', _) => self.jump.update(|n| *n += 1),
            ('d', Some(_)) => self.light(Pick::Before),
            ('f', Some(_)) => self.light(Pick::After),
            ('g', Some(_)) => self.light(Pick::Group),
            ('l', Some(_)) if lasts => self.mode.set(KeyMode::Days),
            ('n', Some(_)) => name_box_end(),
            ('w', Some(_)) if affine => self.mode.set(KeyMode::Workers(0)),
            ('c', Some((node, held))) if can_hold(node) => {
                if !held && let Some(plan) = plan {
                    crate::context::hold_next(sync, plan, draft);
                }
                self.light(Pick::Day);
            }
            _ => return false,
        }
        true
    }
}
// }}}

// helpers {{{
/// Whether it has a workers card, for its workers or its affinities
fn has_card(node: PlanNode) -> bool {
    matches!(
        node,
        PlanNode::Task(_) | PlanNode::PlanDelay(_) | PlanNode::PlanBuffer(_)
    )
}

pub fn can_hold(node: PlanNode) -> bool {
    !matches!(node, PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_))
}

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
