//! Editing one item at a time, as a plan's page and the page of all plans both do: its draft,
//! what it was when opened, what the keys are on, and the guard against losing unsaved changes.
//! A page decides what to open and where things go; the session does the rest.

// modules {{{
use leptos::prelude::*;
use plinko::{common::short_id::ShortId, planner::items::dependency::PlanNode};

use crate::{
    card,
    draft::{Draft, Pick},
    edit_keys::{KeyMode, ModeFlag},
    editor,
    guard::Guard,
    sync::{Link, Sync},
};
// }}}

#[derive(Clone, Copy)]
pub struct EditSession {
    pub sync: Sync,
    pub draft: RwSignal<Option<Draft>>,
    /// The draft as it was opened, to tell changes from others' and to undo against
    pub pristine: StoredValue<Option<Draft>>,
    pub guard: Guard,
    pub mode: RwSignal<KeyMode>,
    /// A pick to start once the next item opens, asked for by a key on a selected item
    pub grabbing: StoredValue<Option<Pick>>,
    /// Whether the next item opened starts typing its days
    pub lengthening: StoredValue<bool>,
    /// The plan of the item open
    plan: StoredValue<Option<ShortId>>,
}

// impl EditSession {{{
impl EditSession {
    pub fn new(sync: Sync) -> Self {
        let session = Self {
            sync,
            draft: RwSignal::new(None),
            pristine: StoredValue::new(None),
            guard: Guard::new(),
            mode: RwSignal::new(KeyMode::Bar),
            grabbing: StoredValue::new(None),
            lengthening: StoredValue::new(false),
            plan: StoredValue::new(None),
        };
        let (draft, pristine, guard) = (session.draft, session.pristine, session.guard);
        guard.watch_clicks();
        // a lit handle alone is not an unsaved change
        Effect::new(move |_| {
            let now = draft.with(|d| {
                d.clone().map(|d| Draft {
                    pick: None,
                    aim: None,
                    ..d
                })
            });
            match pristine.with_value(|was| *was == now) {
                true => guard.clean(),
                false => guard.dirtied(),
            }
        });
        // escape ends a pick, leaving the draft as it was
        let picking =
            Memo::new(move |_| draft.with(|d| d.as_ref().is_some_and(|d| d.pick.is_some())));
        crate::keyscope::Scope::new(
            crate::keyscope::Kind::Mode,
            move || picking.get(),
            Callback::new(move |()| {
                draft.update(|d| {
                    if let Some(d) = d {
                        d.pick = None;
                        d.aim = None;
                    }
                })
            }),
        );
        session
    }

    /// Whether a card handle is lit, so a click picks
    pub fn picking(self) -> bool {
        self.draft
            .with_untracked(|d| d.as_ref().is_some_and(|d| d.pick.is_some()))
    }

    pub fn typing(self) -> ModeFlag {
        ModeFlag::new(self.mode, KeyMode::Days)
    }

    pub fn statuses(self) -> ModeFlag {
        ModeFlag::new(self.mode, KeyMode::Statuses)
    }

    /// Shows `next`, an item of `plan` or nothing, in place of what was open. It starts typing
    /// its days or picking if a key asked for that before it opened.
    /// The plan of the item open
    pub fn plan(self) -> Option<ShortId> {
        self.plan.get_value()
    }

    pub fn open(self, plan: Option<ShortId>, next: Option<Draft>) {
        match next {
            Some(_) => self.guard.opened(),
            None => self.guard.closed(),
        }
        self.mode.set(KeyMode::Bar);
        let grab = self
            .grabbing
            .get_value()
            .filter(|_| next.as_ref().is_some_and(|d| !d.new));
        self.grabbing.set_value(None);
        self.plan.set_value(plan.filter(|_| next.is_some()));
        self.pristine.set_value(next.clone());
        self.draft.set(next);
        if self.lengthening.get_value() {
            self.lengthening.set_value(false);
            let days = self
                .draft
                .with_untracked(|d| d.as_ref().is_some_and(|d| d.duration.is_some()));
            if days {
                self.typing().set(true);
            }
        }
        // the held day is held first if it is not held
        if let (Some(pick), Some(plan)) = (grab, plan) {
            let unheld = self
                .draft
                .with_untracked(|d| d.as_ref().is_some_and(|d| d.pin().is_none()));
            if pick == Pick::Day && unheld {
                crate::context::hold_next(self.sync, plan, self.draft);
            }
            self.draft.update(|d| {
                if let Some(d) = d {
                    d.pick(pick)
                }
            });
        }
    }

    /// Saves the draft, applying only what was changed here so others' changes since it opened
    /// stay. Returns false, saving nothing, while offline or while its workers cannot each have
    /// someone.
    pub fn save(self) -> bool {
        let (sync, plan) = (self.sync, self.plan.get_value());
        let Some(plan) = plan else {
            return true;
        };
        let Some(mut draft) = self.draft.get_untracked() else {
            return true;
        };
        let untouched = !draft.new
            && self.pristine.with_value(|was| {
                let now = Draft {
                    pick: None,
                    aim: None,
                    ..draft.clone()
                };
                was.as_ref() == Some(&now)
            });
        if untouched {
            return true;
        }
        if sync.link.get_untracked() != Link::Live {
            sync.notice
                .set(Some("Not connected, the change was not saved".to_string()));
            return false;
        }
        if !editor::staffable(sync, plan, &draft) {
            sync.notice.set(Some(editor::UNSTAFFABLE.to_string()));
            return false;
        }
        if !draft.new {
            let Some(now) = Draft::open(sync, plan, draft.node, None, false) else {
                sync.notice.set(Some(
                    "What was being edited was deleted, so the edit is gone".to_string(),
                ));
                return true;
            };
            if let Some(was) = self.pristine.get_value() {
                draft = draft.onto(&was, now);
            }
        }
        editor::save(sync, plan, &draft);
        true
    }

    /// While a card handle is lit, a click on an item, or on nothing, links, unlinks or places
    /// the item being edited. Returns whether the click was used.
    pub fn card_click(self, clicked: Option<PlanNode>) -> bool {
        let Some(plan) = self.plan.get_value() else {
            return false;
        };
        let (mut used, mut failure) = (false, None);
        self.sync.with_plan_untracked(plan, |p| {
            self.draft.update(|d| {
                if let Some(d) = d {
                    match card::picked(p, d, clicked) {
                        Ok(card) => used = card,
                        Err(why) => (used, failure) = (true, Some(why)),
                    }
                }
            });
            Some(())
        });
        if failure.is_some() {
            self.sync.notice.set(failure);
        }
        used
    }
}
// }}}
