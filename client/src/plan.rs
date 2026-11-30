//! A plan's page: toolbar, Gantt chart or list, and the editor for the open item.

// modules {{{
use std::collections::HashSet;

use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    planner::items::{dependency::PlanNode, parent::Parent},
    scheduler::state::PlanVolatileState,
};
use uuid::Uuid;

use crate::{
    card, chart_edit,
    context::{ContextBar, InfoPanel},
    data::DataWindow,
    draft::{Draft, Pick},
    edit_keys::EditKeys,
    editor::{self, WorkersWindow},
    format,
    gantt::{
        self, Gantt, Staged,
        arrange::{Mark, Step},
        layout::Viewport,
        scene,
    },
    guard::{ConfirmLeave, Guard},
    icons::{Icon, IconKind},
    model::{self, Look, Row},
    nav::{PlanTab, Route, navigate},
    settings::PlanSettings,
    ui::{Modal, use_sync},
};
// }}}

/// How far the toolbar's colour fades into the chart's header past its buttons, as in the CSS
pub const FADE: f64 = 14.0;

// types {{{
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Creating,
    Editing,
    Adding,
    Statuses,
    Workers,
    Moving,
    Picking(Pick),
}

impl Mode {
    fn shown(self) -> (IconKind, &'static str, &'static str) {
        match self {
            Mode::Creating => (IconKind::Plus, "Creating", ""),
            Mode::Editing => (IconKind::Pencil, "Editing", ""),
            Mode::Adding => (IconKind::Plus, "Choosing what to add", ""),
            Mode::Statuses => (IconKind::Play, "Choosing its status", ""),
            Mode::Workers => (IconKind::Person, "On its workers", ""),
            Mode::Moving => (IconKind::Move, "Moving its days", ""),
            Mode::Picking(Pick::Before) => {
                (IconKind::Circle, "Picking what it waits for", "before")
            }
            Mode::Picking(Pick::After) => (IconKind::Circle, "Picking what waits for it", "after"),
            Mode::Picking(Pick::Group) => (IconKind::AddGroup, "Picking its group", ""),
            Mode::Picking(Pick::Day) => (IconKind::Timer, "Picking the day it is held to", "day"),
        }
    }
}

/// Which of an item's dates the arrow keys move
#[derive(Clone, Copy, PartialEq)]
enum Moving {
    All,
    Start,
    End,
}

impl Moving {
    fn hint(self) -> &'static str {
        match self {
            Moving::All => "Moving its days: ← → or h l, then s for its start, e for its end",
            Moving::Start => "Moving its start: ← → or h l, m for all of it, e for its end",
            Moving::End => "Moving its end: ← → or h l, m for all of it, s for its start",
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Task,
    Milestone,
    Group,
    Buffer,
    Delay,
}
// }}}

// PlanPage {{{
#[component]
pub fn PlanPage(plan: ShortId) -> impl IntoView {
    let sync = use_sync();
    let route = expect_context::<RwSignal<Route>>();
    let tab = Memo::new(move |_| match route.get() {
        Route::Plan(_, tab, _) => tab,
        _ => PlanTab::Gantt,
    });
    let open = Memo::new(move |_| match route.get() {
        Route::Plan(_, _, open) => open,
        _ => None,
    });
    let exists = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().is_some_and(|t| t.plans().contains_key(&plan)))
    });
    let collapsed = RwSignal::new(HashSet::<Uuid>::new());
    // borrows the plan's schedule in place rather than cloning it
    let with_state = move |f: &mut dyn FnMut(Option<&PlanVolatileState>)| {
        sync.schedule
            .with(|s| f(s.as_ref().and_then(|(_, s)| s.plans.get(&plan))))
    };
    let (view, set_view) = crate::views::use_view(false);
    let me = Memo::new(move |_| sync.me.with(|m| m.as_ref().map(|m| m.id)));
    let rows = Memo::new(move |_| {
        let mut rows = Vec::new();
        let only = me.get().filter(|_| view.get().mine);
        with_state(&mut |state| {
            rows = collapsed.with(|collapsed| {
                sync.tenant.with(|t| {
                    let Some(p) = t.as_ref().and_then(|t| t.plans().get(&plan)) else {
                        return Vec::new();
                    };
                    let mut rows = model::rows(p, state, collapsed);
                    if let Some(who) = only {
                        let keep = scene::related(p, state, who);
                        rows.retain(|r| keep.contains(&r.node));
                    }
                    rows
                })
            });
        });
        rows
    });
    let scene = Memo::new(move |_| {
        let options = view.get();
        let only = me.get().filter(|_| options.mine);
        sync.schedule
            .with(|schedule| {
                let schedule = schedule.as_ref().map(|(_, s)| s);
                collapsed.with(|collapsed| {
                    sync.tenant.with(|t| {
                        let t = t.as_ref()?;
                        let shown = [scene::Shown {
                            id: plan,
                            plan: t.plans().get(&plan)?,
                            state: schedule.and_then(|s| s.plans.get(&plan)),
                        }];
                        let split = crate::views::bands(t, &shown, me.get(), options, false);
                        let load = crate::views::load_of(t, schedule);
                        let options = scene::Options {
                            boxed: false,
                            only,
                            split,
                            faces: options.split,
                            load: &load,
                        };
                        Some(scene::compose(&shown, &options, collapsed, t.today()))
                    })
                })
            })
            .unwrap_or_else(|| {
                scene::Scene::empty(
                    sync.tenant
                        .with(|t| t.as_ref().map(|t| t.today()).unwrap_or_default()),
                )
            })
    });
    let name = Memo::new(move |_| {
        sync.tenant.with(|t| {
            t.as_ref()
                .and_then(|t| t.plans().get(&plan))
                .map(|p| p.name().to_string())
                .unwrap_or_default()
        })
    });
    // a new item, not in the plan until saved, and the group it goes in
    let adding = RwSignal::new(None::<(PlanNode, Parent)>);
    // bumped on each add, so adding the same kind again restarts the draft
    let added = RwSignal::new(0u32);
    let node = Memo::new(move |_| {
        if let Some((node, _)) = adding.get() {
            return Some(node);
        }
        let id = open.get()?;
        sync.tenant.with(|t| {
            let p = t.as_ref()?.plans().get(&plan)?;
            model::nodes(p).into_iter().find(|n| n.id() == id)
        })
    });
    // the item as it would be saved, and as it was when opened
    let draft = RwSignal::new(None::<Draft>);
    let pristine = StoredValue::new(None::<Draft>);
    let probe: card::Probe = RwSignal::new(None);
    let spot = RwSignal::new(None::<PlanNode>);
    let today = Signal::derive(move || {
        sync.tenant
            .with(|t| t.as_ref().map(|t| t.today()).unwrap_or_default())
    });
    let unplaced = Memo::new(move |_| scene.with(|s| s.unplaced.len()));

    let viewport = RwSignal::new(None::<Viewport>);
    let jump = RwSignal::new(0u32);
    let focus = RwSignal::new(None::<Mark>);
    // an item asked for from another page is centred on the chart
    let reveal = RwSignal::new(None::<Mark>);
    let asked = expect_context::<crate::nav::Reveal>().0;
    if let Some((_, id)) = asked.get_untracked().filter(|(of, _)| *of == plan) {
        let node = sync.tenant.with_untracked(|t| {
            let p = t.as_ref()?.plans().get(&plan)?;
            model::nodes(p).into_iter().find(|n| n.id() == id)
        });
        reveal.set(node);
        asked.set(None);
    }
    let revealed = reveal.get_untracked();
    let searching = RwSignal::new(false);
    let listing = RwSignal::new(false);

    let links = Callback::new(move |mark: Mark| {
        let mut found = Vec::new();
        with_state(&mut |state| {
            found = sync.tenant.with(|t| {
                t.as_ref()
                    .and_then(|t| t.plans().get(&plan))
                    .map(|p| gantt::links::links(p, state, mark))
                    .unwrap_or_default()
            });
        });
        found
    });
    let violation = Callback::new(move |mark: Mark| {
        let mut messages = Vec::new();
        with_state(&mut |state| messages = gantt::info::violation(state, mark));
        messages
    });

    let selected = RwSignal::new(revealed);
    // selected along with it, by shift clicks or a selection box; `selected` is the last
    let also = RwSignal::new(Vec::<PlanNode>::new());
    Effect::new(move |_| {
        if selected.with(Option::is_none) {
            also.set(Vec::new());
        }
    });
    let selection = move || {
        let mut all = also.get_untracked();
        all.extend(selected.get_untracked());
        all
    };
    let any_selected = Memo::new(move |_| selected.get().is_some());
    crate::escape::on_escape(
        move || any_selected.get(),
        Callback::new(move |()| {
            selected.set(None);
            also.set(Vec::new());
        }),
    );
    // adds an item to the selection, or takes it out, keeping the last added as the one the
    // bar is for
    let flip = move |node: PlanNode| {
        let current = selected.get_untracked();
        if current == Some(node) {
            let mut rest = also.get_untracked();
            selected.set(rest.pop());
            also.set(rest);
        } else if also.with_untracked(|a| a.contains(&node)) {
            also.update(|a| a.retain(|n| *n != node));
        } else {
            if let Some(current) = current {
                also.update(|a| a.push(current));
            }
            selected.set(Some(node));
        }
    };
    let open_node_exists = Memo::new(move |_| node.get().is_some());
    let data_of = RwSignal::new(None::<PlanNode>);
    // the selected item, while it is still on the chart
    let chosen = Memo::new(move |_| {
        let node = selected.get()?;
        scene
            .with(|s| s.arrangement.placed.iter().any(|p| p.mark == node))
            .then_some(node)
    });
    // where the context bar goes under it
    let main_box = NodeRef::<leptos::html::Div>::new();
    let bar_at = Memo::new(move |_| {
        let node = chosen.get()?;
        let vp = viewport.get().unwrap_or_default();
        let others = also.get();
        let size = main_box
            .get_untracked()
            .map(|m| (f64::from(m.client_width()), f64::from(m.client_height())));
        scene.with(|s| bar_spot(s, vp, &others, node, size))
    });
    let go = move |tab: PlanTab, open: Option<Uuid>| {
        adding.set(None);
        navigate(Route::Plan(plan, tab, open))
    };
    // an edited item's bar docks at the bottom, even when the item is not on the chart
    let edited = Memo::new(move |_| draft.with(|d| d.as_ref().filter(|d| !d.new).map(|d| d.node)));
    let editing_one = Memo::new(move |_| edited.get().is_some());
    let bar_of = Memo::new(move |_| edited.get().or_else(|| chosen.get()));
    let making = Memo::new(move |_| draft.with(|d| d.as_ref().is_some_and(|d| d.new)));
    let docked = Memo::new(move |_| editing_one.get() || making.get());
    let bar_shown = Memo::new(move |_| docked.get() || bar_at.with(Option::is_some));
    let hovered = RwSignal::new(None::<PlanNode>);
    let guard = Guard::new();
    // while a card handle is lit a click links, unlinks or places the edited item and nothing
    // else. Returns whether the click was used.
    let card_click = move |clicked: Option<PlanNode>| {
        let (mut used, mut failure) = (false, None);
        sync.tenant.with_untracked(|t| {
            let Some(p) = t.as_ref().and_then(|t| t.plans().get(&plan)) else {
                return;
            };
            draft.update(|d| {
                if let Some(d) = d {
                    match card::picked(p, d, clicked) {
                        Ok(card) => used = card,
                        Err(why) => (used, failure) = (true, Some(why)),
                    }
                }
            });
        });
        if used {
            guard.dirtied();
        }
        if failure.is_some() {
            sync.notice.set(failure);
        }
        used
    };
    let at_once = chart_edit::editing(plan);
    // chart edits are staged for the edited item and applied at once to others
    let staged_edits = chart_edit::staging(at_once, plan, draft, guard);
    // a selected item dragged into a group takes the rest of the selection with it
    let edits = gantt::shift::Editing {
        moved: Callback::new(move |(node, over): (PlanNode, Option<PlanNode>)| {
            let all = selection();
            if all.len() > 1 && all.contains(&node) && draft.with_untracked(Option::is_none) {
                chart_edit::move_all(sync, plan, &all, over);
            } else {
                staged_edits.moved.run((node, over));
            }
        }),
        ..staged_edits
    };
    // asks about unsaved changes before switching item
    let on_open = Callback::new(move |node: PlanNode| {
        if card_click(Some(node)) {
            return;
        }
        guard.then(Callback::new(move |()| go(PlanTab::Gantt, Some(node.id()))));
    });
    // a tap selects, and while editing switches the editor to the tapped item
    let on_tap = Callback::new(move |node: PlanNode| {
        if card_click(Some(node)) {
            return;
        }
        also.set(Vec::new());
        selected.set(Some(node));
        if tab.get_untracked() == PlanTab::Gantt && open_node_exists.get_untracked() {
            on_open.run(node);
        }
    });
    // shift clicks and the box only gather a selection while nothing is open to edit
    let on_shift_tap = Callback::new(move |node: PlanNode| {
        if open_node_exists.get_untracked() {
            on_tap.run(node);
        } else {
            flip(node);
        }
    });
    let on_box = Callback::new(move |nodes: Vec<PlanNode>| {
        if !open_node_exists.get_untracked() {
            nodes.into_iter().for_each(flip);
        }
    });
    let on_close = Callback::new(move |_| go(tab.get_untracked(), None));
    // a pick the next item opened starts in, asked for by a key on a selected item
    let grabbing = StoredValue::new(None::<Pick>);
    // whether the next item opened starts typing its days
    let lengthening = StoredValue::new(false);
    let typing = RwSignal::new(false);
    Effect::new(move |_| {
        added.track();
        // the edited item vanishing while open means someone else deleted it
        let edited = draft.with_untracked(|d| d.as_ref().filter(|d| !d.new).map(|d| d.node));
        if edited.is_some_and(|e| node.get().is_none() && open.get() == Some(e.id())) {
            sync.notice.set(Some(
                "What was being edited was deleted, so the edit is gone".to_string(),
            ));
        }
        let open = node.get().filter(|_| tab.get() != PlanTab::Settings);
        let new = adding.get_untracked().map(|(_, parent)| parent);
        let next = open.and_then(|node| Draft::open(sync, plan, node, new));
        match &next {
            Some(next) => {
                guard.opened();
                if !next.new {
                    selected.set(Some(next.node));
                }
            }
            None => guard.closed(),
        }
        typing.set(false);
        let grab = grabbing
            .get_value()
            .filter(|_| next.as_ref().is_some_and(|d| !d.new));
        grabbing.set_value(None);
        pristine.set_value(next.clone());
        draft.set(next);
        if lengthening.get_value() {
            lengthening.set_value(false);
            if draft.with_untracked(|d| d.as_ref().is_some_and(|d| d.duration.is_some())) {
                typing.set(true);
            }
        }
        // opened to pick at once; the held day is held first if it is not held
        if let Some(pick) = grab {
            let unheld = draft.with_untracked(|d| d.as_ref().is_some_and(|d| d.pin().is_none()));
            if pick == Pick::Day && unheld {
                crate::context::hold_next(sync, plan, draft);
            }
            draft.update(|d| {
                if let Some(d) = d {
                    d.pick(pick)
                }
            });
        }
    });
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
    let leave = Callback::new(move |()| {
        guard.clean();
        go(tab.get_untracked(), None);
    });
    let on_save = Callback::new(move |()| {
        let staffed =
            draft.with_untracked(|d| d.as_ref().is_none_or(|d| editor::staffable(sync, plan, d)));
        if !staffed {
            sync.notice.set(Some(editor::UNSTAFFABLE.to_string()));
            return;
        }
        if let Some(mut draft) = draft.get_untracked() {
            // keep others' concurrent changes; apply only what was changed here
            let was = pristine.get_value();
            let now = (!draft.new)
                .then(|| Draft::open(sync, plan, draft.node, None))
                .flatten();
            if let (Some(was), Some(now)) = (was, now) {
                draft = draft.onto(&was, now);
            }
            editor::save(sync, plan, &draft);
        }
        leave.run(());
    });
    guard.watch_clicks();
    let moving = RwSignal::new(None::<(PlanNode, Moving)>);
    Effect::new(move |_| {
        let item = bar_of.get();
        if moving.with_untracked(|m| m.is_some_and(|m| Some(m.0) != item)) {
            moving.set(None);
        }
    });
    crate::escape::on_escape(
        move || moving.with(Option::is_some),
        Callback::new(move |()| moving.set(None)),
    );
    // only a started task's dates move as a whole or by start; moving the end changes the
    // duration
    let move_by = move |days: i32| {
        let Some((node, how)) = moving.get_untracked() else {
            return;
        };
        let started = edits.dated.run(node);
        match how {
            Moving::All if started => edits.shift_dates.run((node, days)),
            Moving::Start if started => edits.restart.run((node, days)),
            Moving::End => edits.resize.run((node, days)),
            // otherwise the schedule decides
            _ => {}
        }
    };
    let on_moving =
        move || moving.try_with_untracked(Option::is_some).unwrap_or(false) && !window_open();
    on_key("ArrowLeft", on_moving, Callback::new(move |()| move_by(-1)));
    on_key("ArrowRight", on_moving, Callback::new(move |()| move_by(1)));
    on_key(
        "Enter",
        on_moving,
        Callback::new(move |()| moving.set(None)),
    );
    let picking_day = move || {
        draft
            .try_with_untracked(|d| d.as_ref().is_some_and(|d| d.pick == Some(Pick::Day)))
            .unwrap_or(false)
    };
    on_key(
        "Enter",
        move || {
            open_node_exists.try_get_untracked().unwrap_or(false)
                && !window_open()
                && !picking_day()
                && !on_moving()
        },
        on_save,
    );
    // Delete asks first, and Enter then confirms
    let deleting = RwSignal::new(None::<Vec<PlanNode>>);
    let delete = Callback::new(move |()| {
        let Some(nodes) = deleting.get_untracked() else {
            return;
        };
        deleting.set(None);
        for node in &nodes {
            editor::remove_item(sync, plan, *node);
        }
        selected.set(None);
        if draft.with_untracked(|d| d.as_ref().is_some_and(|d| nodes.contains(&d.node))) {
            leave.run(());
        }
    });
    let delete_all = Callback::new(move |()| deleting.set(Some(selection())));
    // an item not yet added is just dropped
    let on_delete = Callback::new(move |()| {
        match draft.with_untracked(|d| d.as_ref().map(|d| (d.node, d.new))) {
            Some((node, false)) => deleting.set(Some(vec![node])),
            Some((_, true)) => leave.run(()),
            None => {}
        }
    });
    let workers = RwSignal::new(None::<usize>);
    let open_row = RwSignal::new(None::<usize>);
    let collect = RwSignal::new(false);
    let affine = crate::editor::AffinityKeys::new();
    let statuses = RwSignal::new(false);
    let keys = EditKeys {
        sync,
        plan: Signal::stored(Some(plan)),
        draft,
        item: bar_of.into(),
        workers,
        open_row,
        collect,
        affine,
        statuses,
        typing,
        searching,
        jump,
        on_nothing: Callback::new(move |()| {
            card_click(None);
        }),
    };
    keys.listen();
    let on_workers = move || keys.on_workers() && !window_open();
    for key in ["Delete", "Backspace"] {
        on_key(
            key,
            move || {
                // while creating, the bar is not for the selection
                let creating = making.try_get_untracked().unwrap_or(false);
                bar_of.try_get_untracked().flatten().is_some()
                    && !creating
                    && !window_open()
                    && !on_workers()
            },
            // with nothing open to edit, the whole selection
            Callback::new(move |()| {
                let many = !editing_one.get_untracked() && also.with_untracked(|a| !a.is_empty());
                deleting.set(if many {
                    Some(selection())
                } else {
                    bar_of.get_untracked().map(|n| vec![n])
                });
            }),
        );
    }
    on_key(
        "Enter",
        move || deleting.try_get_untracked().flatten().is_some(),
        delete,
    );
    let workers_card = Memo::new(move |_| {
        draft.with(|d| {
            d.as_ref().map(|d| d.node).filter(|n| {
                matches!(
                    n,
                    PlanNode::Task(_) | PlanNode::PlanDelay(_) | PlanNode::PlanBuffer(_)
                )
            })
        })
    });
    // escape is like clicking off the item
    crate::escape::on_escape(
        move || open_node_exists.get(),
        Callback::new(move |()| guard.then(on_close)),
    );
    // but first it ends a pick, leaving the draft as it was
    let card_picking =
        Memo::new(move |_| draft.with(|d| d.as_ref().is_some_and(|d| d.pick.is_some())));
    crate::escape::on_escape(
        move || card_picking.get(),
        Callback::new(move |()| {
            draft.update(|d| {
                if let Some(d) = d {
                    d.pick = None;
                    d.aim = None;
                }
            })
        }),
    );
    let on_blank = Callback::new(move |()| {
        if card_click(None) {
            return;
        }
        selected.set(None);
        also.set(Vec::new());
        if node.get_untracked().is_some() {
            guard.then(on_close);
        }
    });
    let on_toggle = Callback::new(move |node: PlanNode| {
        if card_click(Some(node)) {
            return;
        }
        collapsed.update(|c| {
            if !c.remove(&node.id()) {
                c.insert(node.id());
            }
        });
    });
    // what is already picked, marked in the search while it is used for picking
    let picked = Signal::derive(move || {
        if let Some(d) = draft.get() {
            return match d.pick {
                Some(Pick::Before) => d.dependencies,
                Some(Pick::After) => d.dependents,
                _ => Vec::new(),
            };
        }
        Vec::new()
    });
    let on_found = Callback::new(move |node: PlanNode| {
        // during a pick a search result is picked as a click would pick it
        let picking = draft.with_untracked(|d| d.as_ref().and_then(|d| d.pick));
        if let Some(Pick::Before | Pick::After | Pick::Group) = picking
            && card_click(Some(node))
        {
            searching.set(false);
            return;
        }
        searching.set(false);
        selected.set(Some(node));
        let placed = scene.with_untracked(|s| s.arrangement.placed.iter().any(|p| p.mark == node));
        if tab.get_untracked() == PlanTab::Gantt && placed {
            focus.set(Some(node));
        } else if tab.get_untracked() == PlanTab::Gantt {
            // inside collapsed groups: expand them
            let mut inside = model::parent_of_in(sync, plan, node);
            while let Some(group) = inside {
                collapsed.update(|c| {
                    c.remove(&group);
                });
                inside = model::parent_of_in(sync, plan, PlanNode::TaskGroup(group));
            }
            set_timeout(
                move || focus.set(Some(node)),
                std::time::Duration::from_millis(50),
            );
        } else {
            go(PlanTab::Gantt, None);
            set_timeout(
                move || focus.set(Some(node)),
                std::time::Duration::from_millis(50),
            );
        }
    });

    // a new item is a draft beside the open item, added to the plan only when saved
    let add = move |kind: Kind| {
        guard.then(Callback::new(move |()| {
            // with nothing open, a single selected group takes it
            let group = chosen
                .get_untracked()
                .filter(|n| matches!(n, PlanNode::TaskGroup(_)))
                .filter(|_| also.with_untracked(Vec::is_empty));
            let open = node
                .get_untracked()
                .filter(|_| adding.get_untracked().is_none())
                .or(group);
            let parent = sync.tenant.with_untracked(|t| {
                let p = t.as_ref()?.plans().get(&plan)?;
                Some(card::beside(p, open))
            });
            // the server assigns the id
            let nil = Uuid::nil();
            let new = match kind {
                Kind::Task => PlanNode::Task(nil),
                Kind::Milestone => PlanNode::Milestone(nil),
                Kind::Group => PlanNode::TaskGroup(nil),
                Kind::Buffer => PlanNode::PlanBuffer(nil),
                Kind::Delay => PlanNode::PlanDelay(nil),
            };
            go(PlanTab::Gantt, None);
            adding.set(Some((new, parent.unwrap_or(Parent::Plan))));
            added.update(|n| *n += 1);
        }));
    };

    // letter shortcuts, whose meaning depends on the current mode
    let menu = RwSignal::new(false);
    // the arrows go from item to item while nothing is being edited, moved or picked
    let keep_in_view = RwSignal::new(None::<PlanNode>);
    let browsing = move || {
        tab.try_get_untracked() == Some(PlanTab::Gantt)
            && draft.try_with_untracked(Option::is_none).unwrap_or(false)
            && moving.try_with_untracked(Option::is_none).unwrap_or(false)
            && !statuses.get_untracked()
            && !menu.get_untracked()
            && !window_open()
    };
    for (key, step) in [
        ("ArrowUp", Step::Up),
        ("ArrowDown", Step::Down),
        ("ArrowLeft", Step::Left),
        ("ArrowRight", Step::Right),
    ] {
        let go = Callback::new(move |()| {
            let from = chosen.get_untracked();
            let to = scene.with_untracked(|s| match from {
                Some(from) => {
                    gantt::arrange::neighbour(&s.arrangement.placed, from, step, |_| true)
                }
                None => gantt::arrange::first(&s.arrangement.placed, |_| true),
            });
            if let Some(to) = to {
                also.set(Vec::new());
                selected.set(Some(to));
                keep_in_view.set(Some(to));
            }
        });
        on_key(key, browsing, go);
    }
    on_letter(move |key: char| {
        if window_open() || tab.try_get_untracked() != Some(PlanTab::Gantt) {
            return false;
        }
        if moving.get_untracked().is_some() {
            let set = |how: Moving| moving.update(|m| *m = m.map(|(node, _)| (node, how)));
            match key {
                'm' => set(Moving::All),
                's' => set(Moving::Start),
                'e' => set(Moving::End),
                'h' => move_by(-1),
                'l' => move_by(1),
                _ => return false,
            }
            return true;
        }
        if menu.get_untracked() {
            let kind = match key {
                't' => Kind::Task,
                'm' => Kind::Milestone,
                'g' => Kind::Group,
                'b' => Kind::Buffer,
                'd' => Kind::Delay,
                _ => return false,
            };
            menu.set(false);
            add(kind);
            return true;
        }
        if keys.letter(key) {
            return true;
        }
        let editing = draft.with_untracked(|d| d.as_ref().map(|d| d.node));
        let item = bar_of.get_untracked();
        // on an item only selected, a pick opens it to edit and starts the pick
        let pick_on = |pick: Pick, node: PlanNode| {
            grabbing.set_value(Some(pick));
            on_open.run(node);
        };
        match (key, editing, chosen.get_untracked()) {
            ('a', _, _) => menu.set(true),
            ('e', None, Some(node)) => on_open.run(node),
            ('m', _, _) => match item {
                Some(node) => moving.set(Some((node, Moving::All))),
                None => return false,
            },
            ('c', None, Some(node)) if crate::edit_keys::can_hold(node) => pick_on(Pick::Day, node),
            ('d', None, Some(node)) => pick_on(Pick::Before, node),
            ('f', None, Some(node)) => pick_on(Pick::After, node),
            ('g', None, Some(node)) => pick_on(Pick::Group, node),
            ('l', None, Some(node)) => {
                lengthening.set_value(true);
                on_open.run(node);
            }
            _ => return false,
        }
        true
    });
    // the `keeps` class exempts it from asking about unsaved edits
    let keeping_button = move |label: &'static str, kind: IconKind, on: Callback<()>| {
        view! {
            <button type="button" class="toolbar-btn keeps" title=label aria-label=label on:click=move |_| on.run(())>
                <Icon kind=kind />
            </button>
        }
    };
    crate::shell::use_page_title(move || name.get());
    // the buttons stand over the left of the chart's header, which keeps the month names clear
    let toolbar_left = NodeRef::<leptos::html::Div>::new();
    let header_left = RwSignal::new(0.0);
    Effect::new(move |_| {
        tab.track();
        request_animation_frame(move || {
            if let Some(el) = toolbar_left.get_untracked() {
                header_left.try_set(f64::from(el.offset_left() + el.offset_width()) + FADE);
            }
        });
    });
    let icon_button = move |label: &'static str, kind: IconKind, on: Callback<()>| {
        view! {
            <button type="button" class="toolbar-btn" title=label aria-label=label on:click=move |_| on.run(())>
                <Icon kind=kind />
            </button>
        }
    };
    view! {
        <Show when=move || exists.get() fallback=move || view! {
            <p class="empty">"This plan is not here, it may have been deleted. "<a href=Route::Plans.path()>"Back to plans"</a></p>
        }>
            <div class="plan" class:charted=move || tab.get() == PlanTab::Gantt>
                <div class="toolbar">
                    <div class="toolbar-buttons">
                    <div class="toolbar-left" node_ref=toolbar_left>
                        <Show
                            when=move || tab.get() != PlanTab::Settings
                            fallback=move || icon_button("Back", IconKind::Back, Callback::new(move |_| go(PlanTab::Gantt, None)))
                        >
                            {icon_button("Back to plans", IconKind::Back, Callback::new(move |_| navigate(Route::Plans)))}
                            <Show when=move || tab.get() == PlanTab::Gantt>
                                {keeping_button("Jump to today", IconKind::Today, Callback::new(move |_| jump.update(|n| *n += 1)))}
                            </Show>
                            <AddMenu on_add=Callback::new(move |kind: Kind| add(kind)) pinned=menu />
                            {keeping_button("Search", IconKind::Search, Callback::new(move |_| searching.set(true)))}
                        </Show>
                    </div>
                    <div class="toolbar-right">
                        <Show when=move || { unplaced.get() > 0 }>
                            <button
                                type="button"
                                class="toolbar-btn problem keeps"
                                title="Not scheduled"
                                aria-label="Items that are not scheduled"
                                on:click=move |_| listing.set(true)
                            >
                                <Icon kind=IconKind::Alert />
                                <span class="badge">{move || unplaced.get()}</span>
                            </button>
                        </Show>
                        <Show when=move || tab.get() != PlanTab::Settings>
                            <crate::views::ViewButton
                                options=view
                                on_change=set_view
                                list=(
                                    Signal::derive(move || tab.get() == PlanTab::List),
                                    Callback::new(move |list: bool| go(if list { PlanTab::List } else { PlanTab::Gantt }, None)),
                                )
                            />
                        </Show>
                        <button
                            type="button"
                            class="toolbar-btn"
                            class:active=move || tab.get() == PlanTab::Settings
                            title="Plan settings"
                            aria-label="Plan settings"
                            on:click=move |_| go(if tab.get_untracked() == PlanTab::Settings { PlanTab::Gantt } else { PlanTab::Settings }, None)
                        >
                            <Icon kind=IconKind::Settings />
                        </button>
                    </div>
                    </div>
                </div>
                <div class="workspace">
                <div class="main" node_ref=main_box on:click=move |ev| if blank_click(&ev) { on_blank.run(()) }>
                    {move || match tab.get() {
                        PlanTab::Gantt => view! {
                            <Gantt
                                scene=scene.into()
                                header_left=header_left
                                also=also
                                on_shift_tap=on_shift_tap
                                on_box=on_box
                                today=today
                                viewport=viewport
                                links=links
                                violation=violation
                                on_open=on_tap
                                on_edit=on_open
                                editing=edits
                                selected=Signal::derive(move || chosen.get())
                                on_toggle=on_toggle
                                on_blank=on_blank
                                reveal=reveal
                                jump=jump
                                focus=focus
                                keep_in_view=keep_in_view
                                staged=Signal::derive(move || draft.with(|d| d.as_ref().map(|d| {
                                    let mut staged = staged_of(d);
                                    staged.preview = pristine.with_value(|was| {
                                        let span = scene.with(|s| s.placed(d.node).map(|p| p.span))?;
                                        sync.tenant.with(|t| preview_of(t.as_ref()?.plans().get(&plan)?, span, was.as_ref()?, d))
                                    });
                                    staged
                                })))
                                spot=spot
                                probe=probe
                                hovered=hovered
                                moving=Signal::derive(move || {
                                    let (node, how) = moving.get()?;
                                    // only the ends that can move are lit
                                    let started = edits.dated.run(node);
                                    let (start, end) = match how {
                                        Moving::All => (started, started),
                                        Moving::Start => (started, false),
                                        Moving::End => (false, true),
                                    };
                                    Some((node, start, end))
                                })
                            />
                        }.into_any(),
                        PlanTab::List => view! { <List rows=rows on_open=on_open on_toggle=on_toggle /> }.into_any(),
                        PlanTab::Settings => view! { <PlanSettings plan=plan /> }.into_any(),
                    }}
                    // the editor's parts, which become one sheet at the bottom when there is no
                    // room for them apart
                    <div class="editsheet">
                    <Show when=move || tab.get() == PlanTab::Gantt>
                        <InfoPanel
                            plan=plan
                            draft=draft
                            looked=Signal::derive(move || hovered.get().or_else(|| chosen.get()))
                            on_save=on_save
                        />
                    </Show>
                    {move || {
                        // rebuilt only for another item, so it slides when docked
                        let plan_node = bar_of.get().filter(|_| !making.get());
                        let shown = making.get() || plan_node.is_some() && bar_shown.get();
                        (tab.get() == PlanTab::Gantt && shown).then(|| view! {
                            <ContextBar
                                plan=plan
                                node=plan_node
                                at=bar_at
                                docked=docked
                                draft=draft
                                probe=probe
                                spot=spot
                                typing=typing
                                statuses=statuses
                                on_change=Callback::new(move |()| guard.dirtied())
                                on_edit=Callback::new(move |()| if let Some(node) = plan_node { on_open.run(node) })
                                on_data=Callback::new(move |()| data_of.set(plan_node))
                                on_save=on_save
                                on_cancel=leave
                                on_delete=on_delete
                                others=Signal::derive(move || also.get())
                                on_delete_all=delete_all
                            />
                        })
                    }}
                    // rebuilt per task, as it starts from the task's workers
                    {move || {
                        let task = workers_card.get().filter(|_| tab.get() == PlanTab::Gantt);
                        task.map(|_| view! { <WorkersWindow plan=plan draft=draft cursor=workers open_row=open_row collect=collect affine=affine /> })
                    }}
                    </div>
                    <Show when=move || tab.get() == PlanTab::Gantt>
                        <ModeStack modes=Signal::derive(move || {
                            let mut modes = Vec::new();
                            let (pick, editing) = draft.with(|d| match d {
                                Some(d) => (d.pick, Some(d.new)),
                                None => (None, None),
                            });
                            match editing {
                                Some(true) => modes.push(Mode::Creating),
                                Some(false) => modes.push(Mode::Editing),
                                None => {}
                            }
                            if menu.get() {
                                modes.push(Mode::Adding);
                            }
                            if statuses.get() {
                                modes.push(Mode::Statuses);
                            }
                            if workers.with(Option::is_some) {
                                modes.push(Mode::Workers);
                            }
                            if moving.with(Option::is_some) {
                                modes.push(Mode::Moving);
                            }
                            modes.extend(pick.map(Mode::Picking));
                            modes
                        }) />
                        <card::Hint
                            draft=draft
                            note=Signal::derive(move || moving.get().map(|(_, how)| how.hint()))
                        />
                    </Show>
                </div>
                {move || data_of.get().map(|data_node| view! {
                    <DataWindow plan=plan node=data_node on_close=Callback::new(move |()| data_of.set(None)) />
                })}
                </div>
                <ConfirmLeave guard=guard on_save=on_save />
                {move || deleting.get().map(|nodes| {
                    let name = match nodes.as_slice() {
                        [node] => sync.tenant.with_untracked(|t| {
                            let plan = t.as_ref().and_then(|t| t.plans().get(&plan));
                            plan.map(|p| model::node_name(p, *node)).unwrap_or_default()
                        }),
                        many => format!("{} items", many.len()),
                    };
                    let keep = Callback::new(move |()| deleting.set(None));
                    // closing it any other way keeps the item
                    view! {
                        <Modal title=format!("Delete {name}?") on_close=keep>
                            <div class="choices">
                                <button type="button" class="ctx" title="Keep it" aria-label="Keep it" on:click=move |_| keep.run(())>
                                    <Icon kind=IconKind::Close size=40 />
                                </button>
                                <button type="button" class="ctx cancel" title="Delete it" aria-label="Delete it" on:click=move |_| delete.run(())>
                                    <Icon kind=IconKind::Bin size=48 />
                                </button>
                            </div>
                        </Modal>
                    }
                })}
                <Show when=move || searching.get()>
                    <SearchWindow plans=vec![plan] on_found=on_found picked=picked on_close=Callback::new(move |_| searching.set(false)) />
                </Show>
                <Show when=move || listing.get()>
                    <UnplacedWindow
                        scene=scene
                        on_open=Callback::new(move |node: PlanNode| {
                            listing.set(false);
                            go(PlanTab::Gantt, Some(node.id()));
                        })
                        on_close=Callback::new(move |_| listing.set(false))
                    />
                </Show>
            </div>
        </Show>
    }
}
// }}}

// ModeStack {{{
/// The nested modes the page is in, stacked at the top left of the chart
#[component]
pub fn ModeStack(modes: Signal<Vec<Mode>>) -> impl IntoView {
    view! {
        <div class="modestack" aria-live="polite">
            <For each=move || modes.get().into_iter().enumerate() key=|m| *m children=move |(i, mode)| {
                let (icon, said, tone) = mode.shown();
                view! {
                    <div class=format!("mode fadein {tone}") style=format!("--i:{i}") title=said aria-label=said>
                        <Icon kind=icon size=40 />
                    </div>
                }
            } />
        </div>
    }
}
// }}}

// AddMenu {{{
/// Opens on hover, and stays open once clicked
#[component]
fn AddMenu(
    on_add: Callback<Kind>,
    /// Kept open by a click or a key
    pinned: RwSignal<bool>,
) -> impl IntoView {
    let over = RwSignal::new(false);
    crate::escape::on_escape(
        move || pinned.get() || over.get(),
        Callback::new(move |()| {
            pinned.set(false);
            over.set(false);
        }),
    );
    let shown = move || over.get() || pinned.get();
    // the letters choose only once it is opened by key or click, not by hover
    let keyed = Signal::derive(move || pinned.get());
    let item =
        move |kind: Kind, icon: IconKind, label: &'static str, key: char, title: &'static str| {
            view! {
                <button
                    type="button"
                    class="additem"
                    title=title
                    aria-label=title
                    on:click=move |_| {
                        over.set(false);
                        pinned.set(false);
                        on_add.run(kind);
                    }
                >
                    <Icon kind=icon size=20 />
                    <crate::ui::KeyLabel text=label key=key lit=keyed />
                </button>
            }
        };
    view! {
        // hover opens it for a mouse only: touch sends a hover that nothing ends
        <div
            class="addmenu keeps"
            on:pointerenter=move |ev| over.set(ev.pointer_type() == "mouse")
            on:pointerleave=move |_| over.set(false)
        >
            <button
                type="button"
                class="toolbar-btn"
                class:active=shown
                title="Add"
                aria-label="Add"
                aria-expanded=move || shown().to_string()
                on:click=move |_| pinned.update(|p| *p = !*p)
            >
                <Icon kind=IconKind::Plus />
            </button>
            <Show when=shown>
                <div class="addpop">
                    {item(Kind::Task, IconKind::AddTask, "Task", 't', "Add task")}
                    {item(Kind::Milestone, IconKind::AddMilestone, "Milestone", 'm', "Add milestone")}
                    {item(Kind::Group, IconKind::AddGroup, "Group", 'g', "Add task group")}
                    {item(Kind::Buffer, IconKind::AddBuffer, "Buffer", 'b', "Add buffer")}
                    {item(Kind::Delay, IconKind::AddDelay, "Delay", 'd', "Add delay")}
                </div>
            </Show>
            <Show when=move || pinned.get()>
                <div class="menu-backdrop" on:click=move |_| {
                    pinned.set(false);
                    over.set(false);
                }></div>
            </Show>
        </div>
    }
}
// }}}

// helpers {{{

/// Where the bar under an item goes: below it, else to its right, above it or to its left, the
/// first that covers no other item, kept under the chart's header and on the screen. For several
/// selected, then under the lowest of them, then the bottom middle of the chart.
pub fn bar_spot(
    s: &scene::Scene,
    vp: Viewport,
    others: &[PlanNode],
    node: PlanNode,
    size: Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    use gantt::layout::{HEADER_HEIGHT, ROW_HEIGHT};
    // the bar's size: its buttons, fewer while several are selected
    let (wide, high) = if others.is_empty() {
        (150.0, 52.0)
    } else {
        (110.0, 52.0)
    };
    let offset = |d: chrono::NaiveDate| (d - s.origin).num_days() as f64;
    let rect_of = |p: &gantt::arrange::Placed| {
        let (from, to) = (
            offset(p.span.0),
            offset(p.span.1).max(offset(p.span.0) + 1.0),
        );
        match p.kind {
            gantt::arrange::Kind::Milestone => {
                let (cx, cy) = vp.start_centre(from, p.lane);
                gantt::layout::Rect {
                    x: cx - 10.0,
                    y: cy - 10.0,
                    w: 20.0,
                    h: 20.0,
                }
            }
            _ => vp.bar(from, to, p.lane),
        }
    };
    let item = s.placed(node)?;
    let at = rect_of(item);
    let (width, height) = size.unwrap_or((f64::MAX, f64::MAX));
    let fit = |(x, y): (f64, f64)| {
        let x = x.clamp(4.0, (width - wide - 4.0).max(4.0));
        let y = y.clamp(
            HEADER_HEIGHT + 4.0,
            (height - high - 4.0).max(HEADER_HEIGHT + 4.0),
        );
        (x, y)
    };
    let covers = |(x, y): (f64, f64)| {
        s.arrangement.placed.iter().any(|p| {
            p.kind != gantt::arrange::Kind::Group && {
                let r = rect_of(p);
                r.x < x + wide && r.x + r.w > x && r.y < y + high && r.y + r.h > y
            }
        })
    };
    let lane_top = vp.lane_top(item.lane);
    let middle = lane_top + (ROW_HEIGHT - high) / 2.0;
    let mut spots = vec![
        (at.x, lane_top + ROW_HEIGHT),
        (at.x + at.w + 8.0, middle),
        (at.x, lane_top - high),
        (at.x - wide - 8.0, middle),
    ];
    if !others.is_empty() {
        let chosen: Vec<_> = others
            .iter()
            .chain([&node])
            .filter_map(|m| s.placed(*m))
            .collect();
        let lowest = chosen
            .iter()
            .map(|p| p.lane + p.lanes)
            .max()
            .unwrap_or(item.lane + 1);
        let left = chosen.iter().map(|p| rect_of(p).x).fold(f64::MAX, f64::min);
        spots.extend((lowest..lowest + 40).map(|lane| (left, vp.lane_top(lane) + 4.0)));
        if width < f64::MAX {
            spots.push(((width - wide) / 2.0, height - high - 8.0));
        }
    }
    let first = fit(spots[0]);
    Some(
        spots
            .into_iter()
            .map(fit)
            .find(|spot| !covers(*spot))
            .unwrap_or(first),
    )
}

/// What the chart outlines for the item being edited
pub fn staged_of(d: &Draft) -> Staged {
    let group = match d.parent {
        Parent::Node(id) => Some(PlanNode::TaskGroup(id)),
        Parent::Plan => None,
    };
    // how far the actual dates are from the scheduled ones
    let offsets: Vec<String> = [("start", d.moved.0), ("end", d.moved.1)]
        .into_iter()
        .filter(|(_, by)| *by != 0)
        .map(|(which, by)| format!("{which} {by:+}"))
        .collect();
    let days = Some(offsets.join("  ")).filter(|s| !s.is_empty());
    Staged {
        before: d.dependencies.clone(),
        after: d.dependents.clone(),
        group,
        item: Some(d.node),
        days,
        pin: d.pin(),
        daying: d.pick == Some(Pick::Day),
        grouping: d.pick == Some(Pick::Group),
        aim: d.aim,
        pick: match d.pick {
            Some(Pick::Before) => Some(false),
            Some(Pick::After) => Some(true),
            _ => None,
        },
        preview: None,
    }
}

/// Where an item's days would be once its draft is saved, from `span` where they are now, and
/// what changed; `None` while they are the same. A new length is counted in the plan's working
/// days, as the scheduler would before it looks at who works when.
pub fn preview_of(
    plan: &plinko::planner::plan::Plan,
    span: (chrono::NaiveDate, chrono::NaiveDate),
    was: &Draft,
    now: &Draft,
) -> Option<(chrono::NaiveDate, chrono::NaiveDate, String)> {
    use plinko::availability::day_value::DayValue;
    let by = |days: i32| chrono::Duration::days(i64::from(days));
    let start = span.0 + by(now.moved.0 - was.moved.0);
    let resized = now.duration.filter(|_| now.duration != was.duration);
    let end = match resized {
        Some(days) => {
            let working = plan.default_availability();
            let last = start
                .iter_days()
                .filter(|d| working.value_on(*d).is_working())
                .nth(days.saturating_sub(1) as usize)?;
            last.succ_opt()?
        }
        None => span.1 + by(now.moved.1 - was.moved.1),
    };
    if (start, end) == span {
        return None;
    }
    let label = match resized {
        Some(days) => format!("{days}d"),
        None => [("start", start - span.0), ("end", end - span.1)]
            .into_iter()
            .filter(|(_, by)| by.num_days() != 0)
            .map(|(which, by)| format!("{which} {:+}", by.num_days()))
            .collect::<Vec<_>>()
            .join("  "),
    };
    Some((start, end, label))
}

pub fn window_open() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(".modal").ok().flatten())
        .is_some()
}

/// Ignored while typing in a field or focused on a button outside the context bar
pub fn on_key(key: &'static str, active: impl Fn() -> bool + 'static, run: Callback<()>) {
    use wasm_bindgen::JsCast;
    crate::ui::window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        if ev.key() != key || ev.default_prevented() || !active() {
            return;
        }
        let target = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        // a context bar button keeps focus after a click, but the key is not for it: Enter would
        // press it again
        let taken = target.is_some_and(|t| {
            let within = |what: &str| t.closest(what).ok().flatten().is_some();
            within("input, textarea, select, a, .modal")
                || within("button") && !within(".contextbar")
        }) || window_open();
        if !taken {
            ev.prevent_default();
            run.run(());
        }
    });
}

/// A letter typed outside any field, without modifiers. `run` returns whether it was used.
pub fn on_letter(run: impl Fn(char) -> bool + 'static) {
    use wasm_bindgen::JsCast;
    crate::ui::window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        let held = ev.ctrl_key() || ev.meta_key() || ev.alt_key();
        let key = ev.key();
        let mut letters = key.chars();
        let (Some(letter), None, false) = (letters.next(), letters.next(), held) else {
            return;
        };
        let target = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        // a window's keys are its own, even with focus fallen out of it
        let typing = target.is_some_and(|t| {
            t.closest("input, textarea, select, .modal")
                .ok()
                .flatten()
                .is_some()
        }) || window_open();
        // shift letters are for the chart's handles
        let capital = letter.is_ascii_uppercase() && ev.shift_key();
        if !typing && !capital && !ev.default_prevented() && run(letter.to_ascii_lowercase()) {
            ev.prevent_default();
        }
    });
}

/// Whether a click missed everything that handles clicks itself
pub fn blank_click(ev: &leptos::ev::MouseEvent) -> bool {
    use wasm_bindgen::JsCast;
    ev.target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|t| {
            t.closest(
                "button, a, input, select, canvas, .name, .contextbar, .infopanel, .workerwin",
            )
            .ok()
            .flatten()
            .is_none()
        })
}
// }}}

// SearchWindow {{{
#[component]
pub fn SearchWindow(
    /// Each result is named with its plan when there is more than one
    plans: Vec<ShortId>,
    on_found: Callback<PlanNode>,
    /// Marked in the list while the search is used for picking
    picked: Signal<Vec<PlanNode>>,
    on_close: Callback<()>,
) -> impl IntoView {
    let sync = use_sync();
    let filter = RwSignal::new(String::new());
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = input.get() {
            let _ = input.focus();
        }
    });
    let highlighted = RwSignal::new(0usize);
    let results = Memo::new(move |_| {
        let wanted = filter.get();
        let several = plans.len() > 1;
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                // best score first, ties by name
                let mut found: Vec<(i32, PlanNode, String, Option<String>)> = plans
                    .iter()
                    .filter_map(|id| t.plans().get(id))
                    .flat_map(|p| {
                        let wanted = &wanted;
                        let in_plan = several.then(|| p.name().to_string());
                        model::nodes(p).into_iter().filter_map(move |n| {
                            let name = model::node_name(p, n);
                            Some((
                                crate::fuzzy::score(wanted, &name)?,
                                n,
                                name,
                                in_plan.clone(),
                            ))
                        })
                    })
                    .collect();
                found.sort_by(|a, b| {
                    b.0.cmp(&a.0)
                        .then(a.2.cmp(&b.2))
                        .then(a.1.id().cmp(&b.1.id()))
                });
                Some(
                    found
                        .into_iter()
                        .map(|(_, n, name, plan)| (n, name, plan))
                        .collect(),
                )
            })
            .unwrap_or_default()
    });
    view! {
        <Modal title="Search" on_close=on_close>
            <input
                type="text"
                class="search"
                node_ref=input
                placeholder="Filter tasks and milestones…"
                prop:value=move || filter.get()
                class:nothing=move || !filter.with(String::is_empty) && results.with(Vec::is_empty)
                on:input=move |ev| {
                    highlighted.set(0);
                    filter.set(event_target_value(&ev));
                }
                on:keydown=move |ev| {
                    let count = results.with(Vec::len);
                    match ev.key().as_str() {
                        "ArrowDown" if count > 0 => {
                            ev.prevent_default();
                            highlighted.update(|a| *a = (*a + 1).min(count - 1));
                        }
                        "ArrowUp" => {
                            ev.prevent_default();
                            highlighted.update(|a| *a = a.saturating_sub(1));
                        }
                        "Enter" => {
                            ev.prevent_default();
                            let picked = results.with(|r| r.get(highlighted.get_untracked()).map(|(n, ..)| *n));
                            if let Some(node) = picked {
                                on_found.run(node);
                            }
                        }
                        _ => {}
                    }
                }
            />
            <ul class="results">
                <Show when=move || results.with(Vec::is_empty)>
                    <li class="none">"No results"</li>
                </Show>
                <For each=move || results.get().into_iter().enumerate() key=|r| r.clone() children=move |(i, (node, name, plan))| {
                    let glyph = match node {
                        PlanNode::Task(_) => "▬",
                        PlanNode::Milestone(_) => "◇",
                        PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => "▭",
                        PlanNode::TaskGroup(_) => "▢",
                    };
                    view! {
                        <li>
                            <button
                                type="button"
                                class:at=move || highlighted.get() == i
                                on:click=move |_| on_found.run(node)
                                on:pointerenter=move |_| highlighted.set(i)
                            >
                                <span class="glyph">{glyph}</span>
                                {name}
                                {plan.map(|plan| view! { <span class="inplan">{plan}</span> })}
                                {move || picked.with(|p| p.contains(&node)).then(|| view! { <span class="picked">"✓"</span> })}
                            </button>
                        </li>
                    }
                } />
            </ul>
        </Modal>
    }
}
// }}}

// UnplacedWindow {{{
#[component]
fn UnplacedWindow(
    scene: Memo<scene::Scene>,
    on_open: Callback<PlanNode>,
    on_close: Callback<()>,
) -> impl IntoView {
    view! {
        <Modal title="Not scheduled" on_close=on_close>
            <p class="small">"These have no place on the chart. Open one to fix what is stopping it."</p>
            <ul class="results">
                <For each=move || scene.with(|s| s.unplaced.clone()) key=|u| format!("{u:?}") children=move |u| {
                    let node = u.node;
                    view! {
                        <li>
                            <button type="button" on:click=move |_| on_open.run(node)>
                                <strong>{u.name.clone()}</strong>
                                <span class="problem">{u.reason.clone()}</span>
                            </button>
                        </li>
                    }
                } />
            </ul>
        </Modal>
    }
}
// }}}

// List {{{
#[component]
fn List(
    rows: Memo<Vec<Row>>,
    on_open: Callback<PlanNode>,
    on_toggle: Callback<PlanNode>,
) -> impl IntoView {
    view! {
        <ul class="items">
            <For each=move || rows.get() key=|r| crate::ui::hashed(r) children=move |row| {
                let node = row.node;
                let look = match row.look {
                    Look::NotStarted => "not-started",
                    Look::InProgress => "in-progress",
                    Look::OnHold => "on-hold",
                    Look::Completed => "completed",
                };
                let dates = row.span.map(|(from, to)| {
                    let last = to.pred_opt().unwrap_or(from);
                    if last == from {
                        format::day(from)
                    } else {
                        format!("{} → {}", format::day(from), format::day(last))
                    }
                });
                view! {
                    <li style=format!("margin-left: {}px", row.depth * 16)>
                        {row.has_members.then(|| view! {
                            <button type="button" class="plain" aria-label="Show or hide what is in the group" on:click=move |_| on_toggle.run(node)>
                                {if row.collapsed { "▸" } else { "▾" }}
                            </button>
                        })}
                        <button
                            class=format!("item {look}")
                            on:click=move |_| on_open.run(node)
                        >
                            <strong>{row.name.clone()}</strong>
                            <span class="dates">{dates.unwrap_or_else(|| "Not scheduled".to_string())}</span>
                            {row.unscheduled.map(|r| view! { <span class="problem">{format!("⚠ {}", model::reason(r))}</span> })}
                            {row.violated.then(|| view! { <span class="problem">"⚠ Misses its date"</span> })}
                        </button>
                    </li>
                }
            } />
        </ul>
    }
}
// }}}
