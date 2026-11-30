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
    keyscope::{Binding, doc},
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
        // the keys of the mode the bar is in, ahead of the page's own
        crate::ui::window_capture("keydown", move |ev: web_sys::KeyboardEvent| {
            use wasm_bindgen::JsCast;
            let held = ev.ctrl_key() || ev.meta_key() || ev.alt_key();
            if held || ev.default_prevented() || !crate::keyscope::page_keys() {
                return;
            }
            let table = match mode.try_get_untracked() {
                Some(KeyMode::Statuses) => STATUS_KEYS,
                Some(KeyMode::Workers(_)) => WORKER_KEYS,
                Some(KeyMode::Affinities { .. }) => AFFINITY_KEYS,
                _ => return,
            };
            let name = crate::keyscope::key_name(&ev.key());
            let letter = name.chars().count() == 1 && !name.starts_with(['↑', '↓', '←', '→']);
            // shift letters are the chart's, and a focused button keeps its own other keys
            let on_button = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .is_some_and(|t| {
                    let within = |what: &str| t.closest(what).ok().flatten().is_some();
                    within("a") || within("button") && !within(".contextbar")
                });
            if (letter && ev.shift_key()) || (!letter && on_button) {
                return;
            }
            if crate::keyscope::run(table, &self, &name) {
                ev.prevent_default();
            }
        });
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
        // a mode's own table had the key first; the bar's letters wait until it is left
        if self.mode.get_untracked() != KeyMode::Bar && self.mode.get_untracked() != KeyMode::Days {
            return false;
        }
        let sync = self.sync;
        let plan = self.plan.get_untracked();
        let draft = self.draft;
        let item = self.item.get_untracked();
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
        let (Some(PlanNode::Task(task)), Some(plan)) =
            (self.item.get_untracked(), self.plan.get_untracked())
        else {
            return false;
        };
        let now = self.sync.tenant.with_untracked(|t| {
            let task = t.as_ref()?.plans().get(&plan)?.tasks().get(&task)?;
            Some(task.persistent_state().status)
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
        if let Some(to) = to {
            crate::mine::set_status_with(self.sync, plan, task, to);
        }
        true
    }

    fn leave_card(&self) -> bool {
        self.mode.set(KeyMode::Bar);
        true
    }
}

fn down(key: &str) -> bool {
    matches!(key, "↓" | "j")
}

pub const STATUS_KEYS: &[Binding] = &[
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

pub const WORKER_KEYS: &[Binding] = &[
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
            if task {
                k.open_row.set(k.mode.get_untracked().worker());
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

pub const AFFINITY_KEYS: &[Binding] = &[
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
