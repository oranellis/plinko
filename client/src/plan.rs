//! A plan's page: toolbar, Gantt chart or list, and the editor for the open item.

// modules {{{
use std::collections::HashSet;

use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    planner::items::{dependency::PlanNode, parent::Parent},
};
use uuid::Uuid;

use crate::model::NodeKind;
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
    guard::ConfirmLeave,
    icons::{Icon, IconKind},
    keyscope::{Action, Binding, Table, doc},
    model::{self, Look, Row},
    nav::{PlanTab, Route, Viewed, navigate},
    session::EditSession,
    ui::{Modal, use_sync},
};
// }}}

/// How far the toolbar's colour fades into the chart's header past its buttons, as in the CSS
pub const FADE: f64 = 14.0;
/// The most a search lists
const SEARCH_RESULTS: usize = 100;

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

// PlanKeys {{{
/// What the plan page's own keys act on: moving an item's days, and the add menu
#[derive(Clone, Copy)]
pub struct PlanKeys {
    moving: RwSignal<Option<(PlanNode, Moving)>>,
    menu: RwSignal<bool>,
    add: Callback<Kind>,
    move_by: Callback<i32>,
    item: Memo<Option<PlanNode>>,
    /// While a new item is made, `item` is the one selected under it, which keys leave alone
    making: Memo<bool>,
    /// Whether items can be made, as they can while one plan is shown
    can_add: bool,
}

impl PlanKeys {
    fn table(&self) -> &'static Table<PlanKeys> {
        if self.moving.with_untracked(Option::is_some) {
            &MOVING_KEYS
        } else if self.menu.get_untracked() {
            &ADD_KEYS
        } else {
            &PLAN_KEYS
        }
    }

    fn moving_as(&self, how: Moving) -> bool {
        self.moving.update(|m| *m = m.map(|(node, _)| (node, how)));
        true
    }
}

/// Keys anywhere in the plan view, the plan's settings included
#[derive(Clone, Copy)]
pub struct TabKeys {
    /// Opens the settings, or closes them when open
    settings: Callback<()>,
    can_edit: Memo<bool>,
    switcher: RwSignal<bool>,
}

pub static TAB_KEYS: Table<TabKeys> = Table {
    name: "Anywhere in the plan view",
    rows: &[
        Binding {
            keys: &["p"],
            also: &[],
            inherit: false,
            about: "The plans, to show another, or all of them",
            action: Action::Run(|k, _| {
                k.switcher.set(true);
                true
            }),
        },
        Binding {
            keys: &[","],
            also: &[],
            inherit: false,
            about: "Open the plan's settings, or close them",
            action: Action::Run(|k, _| {
                let settable = k.can_edit.get_untracked();
                if settable {
                    k.settings.run(());
                }
                settable
            }),
        },
    ],
    parent: None,
    leave: None,
};

/// After the bar's keys, so the workers card keeps its own a
pub static PLAN_KEYS: Table<PlanKeys> = Table {
    name: "Anywhere on the chart",
    rows: PLAN_ROWS,
    parent: None,
    leave: None,
};

pub static ADD_KEYS: Table<PlanKeys> = Table {
    name: "Choosing what to add",
    rows: ADD_ROWS,
    parent: None,
    leave: None,
};

pub static MOVING_KEYS: Table<PlanKeys> = Table {
    name: "Moving its days",
    rows: MOVING_ROWS,
    parent: None,
    leave: None,
};

const PLAN_ROWS: &[Binding<PlanKeys>] = &[
    Binding {
        keys: &["a"],
        also: &[],
        inherit: false,
        about: "Add an item: then t task, m milestone, g group, b buffer, d delay (one plan)",
        action: Action::Run(|k, _| {
            k.menu.set(k.can_add);
            k.can_add
        }),
    },
    Binding {
        keys: &["m"],
        also: &[],
        inherit: false,
        about: "Move the days of the item selected or open, then s its start, e its end",
        action: Action::Run(|k, _| match k.item.get_untracked() {
            Some(node) if !k.making.get_untracked() => {
                k.moving.set(Some((node, Moving::All)));
                true
            }
            _ => false,
        }),
    },
];

const ADD_ROWS: &[Binding<PlanKeys>] = &[
    Binding {
        keys: &["t", "m", "g", "b", "d"],
        also: &[],
        inherit: false,
        about: "A task, milestone, group, buffer or delay",
        action: Action::Run(|k, key| {
            let kind = match key {
                "t" => Kind::Task,
                "m" => Kind::Milestone,
                "g" => Kind::Group,
                "b" => Kind::Buffer,
                _ => Kind::Delay,
            };
            k.menu.set(false);
            k.add.run(kind);
            true
        }),
    },
    doc(&["escape"], "Add nothing"),
];

const MOVING_ROWS: &[Binding<PlanKeys>] = &[
    Binding {
        keys: &["←", "→"],
        also: &["h", "l"],
        inherit: false,
        about: "A day either way, as h and l do",
        action: Action::Run(|k, key| {
            k.move_by.run(if matches!(key, "→" | "l") { 1 } else { -1 });
            true
        }),
    },
    Binding {
        keys: &["s", "e"],
        also: &[],
        inherit: false,
        about: "Its start, or its end, which for one not started is how long it lasts",
        action: Action::Run(|k, key| {
            k.moving_as(if key == "s" {
                Moving::Start
            } else {
                Moving::End
            })
        }),
    },
    Binding {
        keys: &["m"],
        also: &[],
        inherit: false,
        about: "All of its days, for a task that has started",
        action: Action::Run(|k, _| k.moving_as(Moving::All)),
    },
    Binding {
        keys: &["enter"],
        also: &[],
        inherit: false,
        about: "Stop, as escape does",
        action: Action::Run(|k, _| {
            k.moving.set(None);
            true
        }),
    },
];
// }}}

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
/// The chart, list or settings of one plan, or the chart and list of every plan you are in.
/// Each item's edits go to its own plan; items are made only while one plan is shown.
#[component]
pub fn PlanPage(viewed: Viewed) -> impl IntoView {
    let sync = use_sync();
    let route = expect_context::<RwSignal<Route>>();
    // the plan, while one is shown
    let current = viewed.one();
    let all = current.is_none();
    let tab = Memo::new(move |_| match route.get() {
        Route::Plan(_, PlanTab::Settings, _) if all => PlanTab::Gantt,
        Route::Plan(_, tab, _) => tab,
        _ => PlanTab::Gantt,
    });
    // what shows under the settings, which open over the chart as it was
    let shown_tab = Memo::new(move |_| match tab.get() {
        PlanTab::Settings => PlanTab::Gantt,
        other => other,
    });
    let open = Memo::new(move |_| match route.get() {
        Route::Plan(_, _, open) => open,
        _ => None,
    });
    let me = Memo::new(move |_| sync.me.with(|m| m.as_ref().map(|m| m.id)));
    let admin = Memo::new(move |_| sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin)));
    // someone not in the plan, looking at it as it is public, changes nothing in it; an admin can.
    // Every plan of all of them is one you are in, or as an admin may change.
    let me_in = Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| (m.id, m.admin)));
        let member = me.is_some_and(|(me, _)| match current {
            Some(plan) => sync
                .tenant
                .with(|t| t.as_ref().is_some_and(|t| t.member_of(&plan, &me))),
            None => true,
        });
        (member, me.is_some_and(|(_, admin)| admin))
    });
    let member = Memo::new(move |_| me_in.get().0);
    let can_edit = Memo::new(move |_| me_in.with(|(member, admin)| *member || *admin));
    let exists = Memo::new(move |_| {
        current.is_none_or(|plan| {
            sync.tenant
                .with(|t| t.as_ref().is_some_and(|t| t.plans().contains_key(&plan)))
        })
    });
    // the plans shown: the one, or by name every plan you are in, or for an admin every plan
    let plan_ids = Memo::new(move |_| match current {
        Some(plan) => vec![plan],
        None => sync.tenant.with(|t| {
            let Some(t) = t.as_ref() else {
                return Vec::new();
            };
            let (me, admin) = (me.get(), admin.get());
            let mut ids: Vec<(&str, ShortId)> = t
                .plans()
                .iter()
                .filter(|(id, _)| admin || me.is_some_and(|me| t.member_of(id, &me)))
                .map(|(id, plan)| (plan.name(), *id))
                .collect();
            ids.sort();
            ids.into_iter().map(|(_, id)| id).collect()
        }),
    });
    // one plan follows only its own changes and the tenant's, not other plans'
    let track = move || match current {
        Some(plan) => sync.track_plan(plan),
        None => {
            sync.tenant.track();
            sync.schedule.track();
        }
    };
    let collapsed = RwSignal::new(HashSet::<Uuid>::new());
    // all plans folds every plan, or once they all are, opens every plan and group again
    let all_folded = Memo::new(move |_| {
        plan_ids.with(|ids| {
            let folded =
                |c: &HashSet<Uuid>| ids.iter().all(|id| c.contains(&scene::plan_mark(*id)));
            !ids.is_empty() && collapsed.with(folded)
        })
    });
    let fold_all = Callback::new(move |()| match all_folded.get_untracked() {
        true => collapsed.set(HashSet::new()),
        false => {
            let marks = plan_ids.get_untracked().into_iter().map(scene::plan_mark);
            collapsed.update(|c| c.extend(marks));
        }
    });
    let (view, set_view) = crate::views::use_view(all);
    // each plan's rows, under its name
    let rows = Memo::new(move |_| {
        let ids = plan_ids.get();
        track();
        let only = me.get().filter(|_| view.get().mine);
        let dropped = view.get().dropped;
        collapsed.with(|collapsed| {
            sync.schedule.with_untracked(|s| {
                ids.iter()
                    .filter_map(|id| {
                        let state = s.as_ref().and_then(|(_, s)| s.plans.get(id));
                        sync.with_plan_untracked(*id, |p| {
                            let mut rows = model::rows(p, state, collapsed);
                            if let Some(who) = only {
                                let keep = scene::related(p, state, who);
                                rows.retain(|r| keep.contains(&r.node));
                            }
                            if !dropped {
                                rows.retain(|r| !r.dropped());
                            }
                            Some((p.name().to_string(), rows))
                        })
                    })
                    .collect::<Vec<_>>()
            })
        })
    });
    let scene = Memo::new(move |_| {
        let ids = plan_ids.get();
        track();
        let options = view.get();
        let only = me.get().filter(|_| options.mine);
        sync.schedule
            .with_untracked(|schedule| {
                let schedule = schedule.as_ref().map(|(_, s)| s);
                collapsed.with(|collapsed| {
                    sync.tenant.with_untracked(|t| {
                        let t = t.as_ref()?;
                        let shown: Vec<scene::Shown> = ids
                            .iter()
                            .filter_map(|id| {
                                let plan = t.plans().get(id)?;
                                Some(scene::Shown {
                                    id: *id,
                                    plan,
                                    state: schedule.and_then(|s| s.plans.get(id)),
                                    hours: t.plan_hours(plan),
                                })
                            })
                            .collect();
                        let split = crate::views::bands(t, &shown, me.get(), options, all);
                        let load = crate::views::load_of(t, schedule);
                        let options = scene::Options {
                            boxed: all,
                            only,
                            split,
                            faces: options.split,
                            dropped: options.dropped,
                            load: &load,
                        };
                        Some(scene::compose(&shown, &options, collapsed, t.today()))
                    })
                })
            })
            .unwrap_or_else(|| {
                scene::Scene::empty(
                    sync.tenant
                        .with_untracked(|t| t.as_ref().map(|t| t.today()).unwrap_or_default()),
                )
            })
    });
    let name = Memo::new(move |_| match current {
        Some(plan) => sync
            .with_plan(plan, |p| Some(p.name().to_string()))
            .unwrap_or_default(),
        None => "All plans".to_string(),
    });
    // the plan an item is in; while one plan is shown, that plan, even for one not made yet
    let owner = move |node: PlanNode| -> Option<ShortId> {
        current.or_else(|| scene.with_untracked(|s| s.owners.get(&node.id()).copied()))
    };
    let plan_of: chart_edit::PlanOf = Callback::new(owner);
    // a plan's own row, which leads every plan's items while they are all shown
    let plan_row =
        move |node: PlanNode| owner(node).filter(|plan| node.id() == scene::plan_mark(*plan));
    // a new item, not in the plan until saved, and the group it goes in
    let adding = RwSignal::new(None::<(PlanNode, Parent)>);
    // bumped on each add, so adding the same kind again restarts the draft
    let added = RwSignal::new(0u32);
    let node = Memo::new(move |_| {
        if let Some((node, _)) = adding.get() {
            return Some(node);
        }
        let id = open.get()?;
        let plan = current.or_else(|| scene.with(|s| s.owners.get(&id).copied()))?;
        sync.track_plan(plan);
        sync.with_plan_untracked(plan, |p| model::nodes(p).into_iter().find(|n| n.id() == id))
    });
    let session = EditSession::new(sync);
    // the item as it would be saved, and as it was when opened
    let (draft, pristine) = (session.draft, session.pristine);
    let probe: card::Probe = RwSignal::new(None);
    let spot = RwSignal::new(None::<PlanNode>);
    let today = Signal::derive(move || {
        sync.tenant
            .with(|t| t.as_ref().map(|t| t.today()).unwrap_or_default())
    });
    // the unplaced, and of them the problems: all but the dropped
    let unplaced = Memo::new(move |_| {
        scene.with(|s| {
            let problems = s.unplaced.iter().filter(|u| !u.dropped).count();
            (s.unplaced.len(), problems)
        })
    });

    let viewport = RwSignal::new(None::<Viewport>);
    // the chart opens where the one before it was, a day for a day, and is remembered as what the
    // plans show next
    let place = expect_context::<crate::nav::ChartPlace>().0;
    if let Some((left, width)) = place.get_value() {
        let origin = scene.with_untracked(|s| s.origin);
        viewport.set(Some(Viewport {
            scroll_x: (left - origin).num_days() as f64 * width,
            scroll_y: 0.0,
            day_width: width,
        }));
    }
    Effect::new(move |_| {
        let Some(vp) = viewport.get() else {
            return;
        };
        let origin = scene.with_untracked(|s| s.origin);
        let left = origin + chrono::Duration::days((vp.scroll_x / vp.day_width).round() as i64);
        place.set_value(Some((left, vp.day_width)));
    });
    Effect::new(move |_| {
        if exists.get() {
            crate::nav::remember_viewed(viewed);
        }
    });
    let jump = RwSignal::new(0u32);
    let focus = RwSignal::new(None::<Mark>);
    // an item asked for from another page is centred on the chart
    let reveal = RwSignal::new(None::<Mark>);
    let asked = expect_context::<crate::nav::Reveal>().0;
    if let Some((of, id)) = asked
        .get_untracked()
        .filter(|(of, _)| current.is_none_or(|plan| plan == *of))
    {
        let node =
            sync.with_plan_untracked(of, |p| model::nodes(p).into_iter().find(|n| n.id() == id));
        reveal.set(node);
        asked.set(None);
    }
    let revealed = reveal.get_untracked();
    let searching = RwSignal::new(false);
    let listing = RwSignal::new(false);

    // tracked, so the lines follow a change to the links
    let links = Callback::new(move |mark: Mark| {
        owner(mark)
            .and_then(|plan| sync.with_plan(plan, |p| Some(gantt::links::links(p, mark))))
            .unwrap_or_default()
    });
    let violation = Callback::new(move |mark: Mark| {
        let Some(plan) = owner(mark) else {
            return Vec::new();
        };
        sync.schedule.with(|s| {
            gantt::info::violation(s.as_ref().and_then(|(_, s)| s.plans.get(&plan)), mark)
        })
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
        // others may have deleted some since
        all.retain(|n| {
            owner(*n)
                .and_then(|plan| {
                    sync.with_plan_untracked(plan, |p| Some(model::nodes(p).contains(n)))
                })
                .unwrap_or(false)
        });
        all
    };
    let any_selected = Memo::new(move |_| selected.get().is_some());
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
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
        navigate(Route::Plan(viewed, tab, open))
    };
    // an edited item's bar docks at the bottom, even when the item is not on the chart
    let edited = Memo::new(move |_| draft.with(|d| d.as_ref().filter(|d| !d.new).map(|d| d.node)));
    let editing_one = Memo::new(move |_| edited.get().is_some());
    let bar_of = Memo::new(move |_| edited.get().or_else(|| chosen.get()));
    let making = Memo::new(move |_| draft.with(|d| d.as_ref().is_some_and(|d| d.new)));
    let docked = Memo::new(move |_| editing_one.get() || making.get());
    let bar_shown = Memo::new(move |_| docked.get() || bar_at.with(Option::is_some));
    let hovered = RwSignal::new(None::<PlanNode>);
    // a memo, as the chart reads it many times a frame
    let staged = Memo::new(move |_| {
        draft.with(|d| {
            d.as_ref().map(|d| {
                let mut staged = staged_of(d);
                staged.preview = pristine.with_value(|was| {
                    let span = scene.with(|s| s.placed(d.node).map(|p| p.span))?;
                    sync.with_tenant_plan(owner(d.node)?, |t, p| {
                        preview_of(t.plan_hours(p), span, was.as_ref()?, d)
                    })
                });
                staged
            })
        })
    });
    let guard = session.guard;
    // the item the panel is for: what is hovered, or what is selected; while editing with every
    // plan shown, only what is in the edited item's plan
    let looked = Signal::derive(move || {
        let editing = draft
            .with(Option::is_some)
            .then(|| session.plan())
            .flatten();
        let hovered = hovered
            .get()
            .filter(|h| plan_row(*h).is_none())
            .filter(|h| current.is_some() || editing.is_none() || owner(*h) == editing);
        hovered.or_else(|| chosen.get())
    });
    // its plan, and whether that plan's item is being edited
    let panel_plan = Memo::new(move |_| {
        let editing = draft
            .with(Option::is_some)
            .then(|| session.plan())
            .flatten();
        let plan = current
            .or(editing)
            .or_else(|| looked.get().and_then(owner))?;
        // with one plan the panel always has the edit, so it stays and slides as it docks
        Some((plan, current.is_some() || editing == Some(plan)))
    });
    // a pick links only within the edited item's plan
    let card_click = move |clicked: Option<PlanNode>| {
        if session.picking() && clicked.is_some_and(|c| owner(c) != session.plan()) {
            sync.notice
                .set(Some("Links can only be made within a plan".to_string()));
            return true;
        }
        session.card_click(clicked)
    };
    let at_once = chart_edit::editing(plan_of);
    // chart edits are staged for the edited item and applied at once to others
    let staged_edits = chart_edit::staging(at_once, plan_of, draft, guard);
    // a selected item dragged into a group takes the rest of the selection in its plan with it
    let edits = gantt::shift::Editing {
        moved: Callback::new(move |(node, over): (PlanNode, Option<PlanNode>)| {
            let plan = owner(node);
            let mut all = selection();
            all.retain(|n| owner(*n) == plan);
            if let Some(plan) = plan.filter(|_| {
                all.len() > 1 && all.contains(&node) && draft.with_untracked(Option::is_none)
            }) {
                chart_edit::move_all(sync, plan, &all, over);
            } else {
                staged_edits.moved.run((node, over));
            }
        }),
        ..staged_edits
    };
    // a plan's own row shows that plan alone
    let to_plan = move |plan: ShortId| {
        guard.then(move || navigate(Route::Plan(Viewed::One(plan), PlanTab::Gantt, None)));
    };
    // asks about unsaved changes before switching item
    let on_open = Callback::new(move |node: PlanNode| {
        if let Some(plan) = plan_row(node) {
            return to_plan(plan);
        }
        if !can_edit.get_untracked() {
            selected.set(Some(node));
            return;
        }
        if card_click(Some(node)) {
            return;
        }
        guard.then(move || go(PlanTab::Gantt, Some(node.id())));
    });
    // a tap selects, and while editing switches the editor to the tapped item
    let on_tap = Callback::new(move |node: PlanNode| {
        if let Some(plan) = plan_row(node) {
            return to_plan(plan);
        }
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
    let mode = session.mode;
    let (typing, statuses) = (session.typing(), session.statuses());
    Effect::new(move |_| {
        added.track();
        // before `node`, which is made from it (see AGENTS.md)
        open.track();
        // the edited item vanishing while open means someone else deleted it
        let edited = draft.with_untracked(|d| d.as_ref().filter(|d| !d.new).map(|d| d.node));
        if edited.is_some_and(|e| node.get().is_none() && open.get() == Some(e.id())) {
            sync.notice.set(Some(
                "What was being edited was deleted, so the edit is gone".to_string(),
            ));
        }
        let open = node
            .get()
            .filter(|_| tab.get() != PlanTab::Settings && can_edit.get());
        let new = adding.get_untracked().map(|(_, parent)| parent);
        let mine = view.get_untracked().mine;
        let plan = open.and_then(owner);
        let next = open
            .zip(plan)
            .and_then(|(node, plan)| Draft::open(sync, plan, node, new, mine));
        if let Some(next) = next.as_ref().filter(|d| !d.new) {
            selected.set(Some(next.node));
        }
        session.open(plan.or(current), next);
    });
    let leave = Callback::new(move |()| {
        guard.clean();
        go(tab.get_untracked(), None);
    });
    // whether it saved, as a refused save stays open
    let save = move || {
        let saved = session.save();
        if saved {
            leave.run(());
        }
        saved
    };
    let on_save = Callback::new(move |()| {
        save();
    });
    let moving = RwSignal::new(None::<(PlanNode, Moving)>);
    Effect::new(move |_| {
        let item = bar_of.get();
        if moving.with_untracked(|m| m.is_some_and(|m| Some(m.0) != item)) {
            moving.set(None);
        }
    });
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
        move || moving.with(Option::is_some),
        Callback::new(move |()| moving.set(None)),
    );
    // only a started task's dates move as a whole or by start; moving the end changes the
    // duration
    let move_by = Callback::new(move |days: i32| {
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
    });
    let menu = RwSignal::new(false);
    // Delete asks first, and Enter then confirms
    let deleting = RwSignal::new(None::<Vec<PlanNode>>);
    let delete = Callback::new(move |()| {
        let Some(nodes) = deleting.get_untracked() else {
            return;
        };
        deleting.set(None);
        // each plan's own
        let mut plans: Vec<ShortId> = nodes.iter().filter_map(|n| owner(*n)).collect();
        plans.dedup();
        for plan in plans {
            let its: Vec<PlanNode> = nodes
                .iter()
                .copied()
                .filter(|n| owner(*n) == Some(plan))
                .collect();
            editor::remove_items(sync, plan, &its);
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
    let choosing = RwSignal::new(None::<crate::editor::Choosing>);
    let affine = crate::editor::AffinityKeys::new(mode);
    let keys = EditKeys {
        sync,
        plan: Signal::derive(move || {
            let editing = draft.with(Option::is_some);
            match editing {
                true => session.plan(),
                false => bar_of.get().and_then(owner),
            }
        }),
        draft,
        item: bar_of.into(),
        also: also.into(),
        mode,
        choosing,
        affine,
        searching,
        jump,
        on_nothing: Callback::new(move |()| {
            card_click(None);
        }),
        session,
        open_selected: Callback::new(move |()| {
            if let Some(node) = chosen.get_untracked() {
                on_open.run(node);
            }
        }),
        save: on_save,
        // with nothing open to edit, the whole selection; while creating, the bar is not for
        // the selection
        delete: Callback::new(move |()| {
            if making.get_untracked() {
                return;
            }
            let many = !editing_one.get_untracked() && also.with_untracked(|a| !a.is_empty());
            deleting.set(if many {
                Some(selection())
            } else {
                bar_of.get_untracked().map(|n| vec![n])
            });
        }),
        paused: Signal::derive(move || {
            moving.with(Option::is_some)
                || menu.get()
                || tab.get() != PlanTab::Gantt
                || !can_edit.get()
        }),
    };
    keys.listen();
    let workers_card =
        Memo::new(move |_| draft.with(|d| d.as_ref().map(|d| d.node).filter(|n| n.has_card())));
    // escape is like clicking off the item
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
        move || open_node_exists.get(),
        Callback::new(move |()| guard.then(move || on_close.run(()))),
    );
    // but first it ends a pick, leaving the draft as it was
    let on_blank = Callback::new(move |()| {
        if card_click(None) {
            return;
        }
        selected.set(None);
        also.set(Vec::new());
        if node.get_untracked().is_some() {
            guard.then(move || on_close.run(()));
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
        } else if tab.get_untracked() == PlanTab::Gantt
            && let Some(plan) = owner(node)
        {
            // inside collapsed groups, or a folded plan: open them
            collapsed.update(|c| {
                c.remove(&scene::plan_mark(plan));
            });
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
        let Some(plan) = current else {
            return;
        };
        guard.then(move || {
            // with nothing open, a single selected group takes it, as does the group of a single
            // selected item in one
            let in_group = |n: &PlanNode| {
                matches!(n, PlanNode::TaskGroup(_))
                    || sync
                        .with_plan_untracked(plan, |p| {
                            Some(matches!(model::parent_of(p, *n), Parent::Node(_)))
                        })
                        .unwrap_or(false)
            };
            let group = chosen
                .get_untracked()
                .filter(in_group)
                .filter(|_| also.with_untracked(Vec::is_empty));
            let open = node
                .get_untracked()
                .filter(|_| adding.get_untracked().is_none())
                .or(group);
            let parent = sync.with_plan_untracked(plan, |p| Some(card::beside(p, open)));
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
        });
    };

    // letter shortcuts, whose meaning depends on the current mode
    // the arrows, and h j k l where the chart's own keys leave them, go from item to item while
    // nothing is being edited, moved or picked, and scroll the chart while nothing is selected
    let keep_in_view = RwSignal::new(None::<PlanNode>);
    let nudge = RwSignal::new(None::<(f64, f64)>);
    let browsing = move || {
        tab.try_get_untracked() == Some(PlanTab::Gantt)
            && draft.try_with_untracked(Option::is_none).unwrap_or(false)
            && moving.try_with_untracked(Option::is_none).unwrap_or(false)
            && !statuses.get_untracked()
            && !menu.get_untracked()
            && !window_open()
    };
    for (key, step) in ARROWS {
        let go = Callback::new(move |()| {
            let Some(from) = chosen.get_untracked() else {
                nudge.set(Some(step_of(step)));
                return;
            };
            let to = scene.with_untracked(|s| {
                gantt::arrange::neighbour(&s.arrangement.placed, from, step, |_| true)
            });
            if let Some(to) = to {
                also.set(Vec::new());
                selected.set(Some(to));
                keep_in_view.set(Some(to));
            }
        });
        on_key(key, browsing, go);
    }
    let unselected = move || browsing() && chosen.get_untracked().is_none();
    let first = Callback::new(move |()| {
        let to = scene.with_untracked(|s| gantt::arrange::first(&s.arrangement.placed, |_| true));
        if let Some(to) = to {
            selected.set(Some(to));
            keep_in_view.set(Some(to));
        }
    });
    on_key("Enter", unselected, first);
    // what the keys move stays on the chart as the schedule moves it
    Effect::new(move |_| {
        let Some((node, _)) = moving.get() else {
            return;
        };
        scene.track();
        keep_in_view.set(Some(node));
    });
    let page_keys = PlanKeys {
        moving,
        menu,
        add: Callback::new(add),
        move_by,
        item: bar_of,
        making,
        can_add: !all,
    };
    let flip_settings = move || {
        let to = match tab.get_untracked() {
            PlanTab::Settings => PlanTab::Gantt,
            _ => PlanTab::Settings,
        };
        go(to, None);
    };
    let settings = Callback::new(move |()| guard.then(flip_settings));
    // all the plans have no settings of their own
    let settable = Memo::new(move |_| !all && can_edit.get());
    // a plan picked, or made, is shown with the plans closed; `#/plans` opens them after this
    let switcher = expect_context::<crate::nav::Switcher>().0;
    switcher.set(false);
    crate::keyscope::listen_page(
        TabKeys {
            settings,
            can_edit: settable,
            switcher,
        },
        |_| Some(&TAB_KEYS),
    );
    crate::keyscope::listen_page(page_keys, move |k| {
        let charted = tab.try_get_untracked() == Some(PlanTab::Gantt);
        (charted && can_edit.try_get_untracked() == Some(true)).then(|| k.table())
    });
    // the chart's keys work only on its tab
    let charted = Signal::derive(move || tab.get() == PlanTab::Gantt);
    // the `keeps` class exempts it from asking about unsaved edits
    let keeping_button = move |label: &'static str,
                               kind: IconKind,
                               key: &'static str,
                               on: Callback<()>| {
        view! {
            <button type="button" class="toolbar-btn keeps" title=label aria-label=label on:click=move |_| on.run(())>
                <Icon kind=kind />
                <crate::ui::KeyBadge key=key of=&crate::edit_keys::CHART_KEYS lit=charted />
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
    view! {
        <Show when=move || exists.get() fallback=move || view! {
            <p class="empty">"This plan is not here, it may have been deleted. "<a href=Route::Plan(Viewed::All, PlanTab::Gantt, None).path()>"Show all plans"</a></p>
        }>
            <div class="plan" class:charted=move || shown_tab.get() == PlanTab::Gantt>
                <div class="toolbar">
                    <div class="toolbar-buttons">
                    <div class="toolbar-left" node_ref=toolbar_left>
                            <button type="button" class="toolbar-btn" class:active=move || switcher.get() title="Plans" aria-label="Plans" on:click=move |_| switcher.update(|s| *s = !*s)>
                                <Icon kind=IconKind::Menu />
                                <crate::ui::KeyBadge key="p" of=&TAB_KEYS />
                            </button>
                            <Show when=move || shown_tab.get() == PlanTab::Gantt>
                                {keeping_button("Jump to today", IconKind::Today, "t", Callback::new(move |_| jump.update(|n| *n += 1)))}
                            </Show>
                            <Show when=move || can_edit.get() && !all>
                                <AddMenu on_add=Callback::new(move |kind: Kind| add(kind)) pinned=menu charted=charted />
                            </Show>
                            // items are made in one plan, so not while all of them are shown
                            <Show when=move || all>
                                <button type="button" class="toolbar-btn" disabled title="Show one plan to add to it" aria-label="Add, with one plan shown">
                                    <Icon kind=IconKind::Plus />
                                </button>
                            </Show>
                            {keeping_button("Search", IconKind::Search, "/", Callback::new(move |_| searching.set(true)))}
                    </div>
                    <div class="toolbar-right">
                        <Show when=move || { unplaced.get().0 > 0 }>
                            // dropped tasks alone are not a problem, so they show no alert
                            <button
                                type="button"
                                class="toolbar-btn keeps"
                                class:problem=move || { unplaced.get().1 > 0 }
                                title="Not scheduled"
                                aria-label="Items that are not scheduled"
                                on:click=move |_| listing.set(true)
                            >
                                {move || match unplaced.get().1 {
                                    0 => view! { <Icon kind=IconKind::Drop /> }.into_any(),
                                    n => view! {
                                        <Icon kind=IconKind::Alert />
                                        <span class="badge">{n}</span>
                                    }
                                    .into_any(),
                                }}
                            </button>
                        </Show>
                            <crate::views::ViewButton
                                options=view
                                on_change=set_view
                                list=(
                                    Signal::derive(move || tab.get() == PlanTab::List),
                                    Callback::new(move |list: bool| guard.then(move || go(if list { PlanTab::List } else { PlanTab::Gantt }, None))),
                                )
                                fold=all.then(|| (Signal::from(all_folded), fold_all))
                            />
                        {current.map(|plan| view! {
                            <Show when=move || !member.get()>
                                <button type="button" class="primary joinplan" on:click=move |_| crate::plans::join(sync, plan)>"Join Plan"</button>
                            </Show>
                        })}
                        <Show when=move || settable.get()>
                            <button
                                type="button"
                                class="toolbar-btn"
                                class:active=move || tab.get() == PlanTab::Settings
                                title="Plan settings"
                                aria-label="Plan settings"
                                on:click=move |_| flip_settings()
                            >
                                <Icon kind=IconKind::Settings />
                                <crate::ui::KeyBadge key="," of=&TAB_KEYS />
                            </button>
                        </Show>
                    </div>
                    </div>
                </div>
                <div class="workspace">
                <div class="main" node_ref=main_box on:click=move |ev| if blank_click(&ev) { on_blank.run(()) }>
                    {move || match shown_tab.get() {
                        PlanTab::Gantt | PlanTab::Settings => view! {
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
                                editing=if can_edit.get() { edits } else { gantt::shift::Editing::none() }
                                readonly=!can_edit.get()
                                selected=Signal::derive(move || chosen.get())
                                on_toggle=on_toggle
                                on_blank=on_blank
                                reveal=reveal
                                jump=jump
                                focus=focus
                                keep_in_view=keep_in_view
                                nudge=nudge
                                staged=staged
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
                    }}
                    // the editor's parts, which become one sheet at the bottom when there is no
                    // room for them apart
                    <div class="editsheet">
                    // made again only for another plan; the edit shows in its own plan's panel
                    {move || panel_plan.get().filter(|_| shown_tab.get() == PlanTab::Gantt).map(|(plan, edited)| {
                        let panel_draft = if edited { draft } else { RwSignal::new(None::<Draft>) };
                        view! { <InfoPanel plan=plan draft=panel_draft looked=looked /> }
                    })}
                    {move || {
                        // rebuilt only for another item, so it slides when docked
                        let plan_node = bar_of.get().filter(|_| !making.get());
                        let shown = making.get() || plan_node.is_some() && bar_shown.get();
                        let plan = plan_node.and_then(owner).or(current);
                        let plan = plan.filter(|_| shown_tab.get() == PlanTab::Gantt && shown && can_edit.get());
                        plan.map(|plan| view! {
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
                        let task = workers_card.get().filter(|_| shown_tab.get() == PlanTab::Gantt);
                        task.and_then(|_| session.plan()).map(|plan| view! { <WorkersWindow plan=plan draft=draft mode=mode choosing=choosing affine=affine /> })
                    }}
                    </div>
                    <Show when=move || shown_tab.get() == PlanTab::Gantt>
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
                            if mode.get().on_card() {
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
                {move || data_of.get().and_then(|data_node| Some((owner(data_node)?, data_node))).map(|(plan, data_node)| view! {
                    <DataWindow plan=plan node=data_node on_close=Callback::new(move |()| data_of.set(None)) />
                })}
                </div>
                <ConfirmLeave guard=guard on_save=Callback::new(move |()| save()) />
                <Show when=move || switcher.get()>
                    <crate::plans::PlanSwitcher on_close=Callback::new(move |()| switcher.set(false)) />
                </Show>
                // the plan's settings, over the right of the chart
                {move || (tab.get() == PlanTab::Settings).then_some(current).flatten().map(|plan| view! {
                    <crate::settings::SettingsPane plan=plan on_close=Callback::new(move |()| go(PlanTab::Gantt, None)) />
                })}
                {move || deleting.get().map(|nodes| {
                    let name = match nodes.as_slice() {
                        [node] => owner(*node)
                            .and_then(|plan| sync.with_plan_untracked(plan, |p| Some(model::node_name(p, *node))))
                            .unwrap_or_default(),
                        many => format!("{} items", many.len()),
                    };
                    // what lists them loses them; groups pass it on, but only the item itself is listed
                    let listed: usize = sync.tenant.with_untracked(|t| {
                        let Some(t) = t.as_ref() else { return 0 };
                        let mut keys: Vec<String> = nodes
                            .iter()
                            .filter_map(|n| owner(*n).map(|plan| (plan, n.id())))
                            .flat_map(|(plan, id)| crate::spec::work::listing(t, plan, id))
                            .filter(|l| l.through.is_none())
                            .map(|l| l.key)
                            .collect();
                        keys.sort();
                        keys.dedup();
                        keys.len()
                    });
                    let name = match listed {
                        0 => name,
                        1 => format!("{name}, which a requirement lists"),
                        n => format!("{name}, which {n} requirements list"),
                    };
                    view! {
                        <crate::ui::ConfirmDelete what=name on_delete=delete on_keep=Callback::new(move |()| deleting.set(None)) />
                    }
                })}
                <Show when=move || searching.get()>
                    // while picking links, only the edited item's plan
                    <SearchWindow
                        plans=match (current, session.picking()) {
                            (Some(plan), _) => vec![plan],
                            (None, true) => session.plan().into_iter().collect(),
                            (None, false) => plan_ids.get_untracked(),
                        }
                        on_found=on_found
                        picked=picked
                        on_close=Callback::new(move |_| searching.set(false))
                    />
                </Show>
                <Show when=move || listing.get()>
                    <UnplacedWindow
                        scene=scene
                        on_open=Callback::new(move |node: PlanNode| {
                            listing.set(false);
                            guard.then(move || go(PlanTab::Gantt, Some(node.id())));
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
    /// Whether a opens it, as it does on the chart
    #[prop(into)]
    charted: Signal<bool>,
) -> impl IntoView {
    let over = RwSignal::new(false);
    // open by hover too, but its letters choose only once it is opened by key or click. Given to
    // its labels rather than provided, which would reach the rest of the page too.
    let scope = crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
        move || pinned.get() || over.get(),
        Callback::new(move |()| {
            pinned.set(false);
            over.set(false);
        }),
    );
    let shown = move || over.get() || pinned.get();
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
                    <crate::ui::KeyLabel text=label key=key lit=keyed scope=scope />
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
                <crate::ui::KeyBadge key="a" of=&PLAN_KEYS scope=crate::keyscope::PAGE lit=charted />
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
        fixed: d.shared_from.is_some(),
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
    hours: &plinko::availability::rule_set::RuleSet<plinko::availability::workload::Workload>,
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
            // far enough for any working week, and an end to a plan with no working days
            let until = start.checked_add_days(chrono::Days::new(u64::from(days) * 7 + 366))?;
            let working = hours.calendar(start, until);
            let (at, _) = working
                .values()
                .iter()
                .enumerate()
                .filter(|(_, value)| value.is_working())
                .nth(days.saturating_sub(1) as usize)?;
            start.checked_add_days(chrono::Days::new(at as u64 + 1))?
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
/// The arrows and the letters that go with them
pub const ARROWS: [(&str, Step); 8] = [
    ("ArrowUp", Step::Up),
    ("ArrowDown", Step::Down),
    ("ArrowLeft", Step::Left),
    ("ArrowRight", Step::Right),
    ("k", Step::Up),
    ("j", Step::Down),
    ("h", Step::Left),
    ("l", Step::Right),
];

/// How far a step scrolls the chart: days across and lanes down
pub fn step_of(step: Step) -> (f64, f64) {
    match step {
        Step::Up => (0.0, -1.0),
        Step::Down => (0.0, 1.0),
        Step::Left => (-1.0, 0.0),
        Step::Right => (1.0, 0.0),
    }
}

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
            within("a") || within("button") && !within(".contextbar")
        }) || !crate::keyscope::page_keys();
        if !taken {
            ev.prevent_default();
            run.run(());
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
    let input = NodeRef::<leptos::html::Input>::new();
    crate::ui::focus_when_drawn(input);
    let found = crate::searchlist::SearchList::new(move |wanted| {
        let several = plans.len() > 1;
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                // best score first, ties by name
                let mut found: Vec<(i32, PlanNode, String, Option<String>)> = plans
                    .iter()
                    .filter_map(|id| t.plans().get(id))
                    .flat_map(|p| {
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
                // the best only, as every plan's items are more than a list can draw quickly
                found.truncate(SEARCH_RESULTS);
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
                prop:value=move || found.typed.get()
                class:nothing=move || !found.typed.with(String::is_empty) && found.shown.with(Vec::is_empty)
                on:input=move |ev| found.input(&ev)
                on:keydown=move |ev| {
                    found.key(&ev, |(node, ..)| on_found.run(node));
                }
            />
            <ul class="results" node_ref=found.list>
                <Show when=move || found.shown.with(Vec::is_empty)>
                    <li class="none">"No results"</li>
                </Show>
                <For each=move || found.shown.get().into_iter().enumerate() key=|r| r.clone() children=move |(i, (node, name, plan))| {
                    let glyph = node.glyph();
                    view! {
                        <li>
                            <button
                                type="button"
                                class:at=move || found.is_at(i)
                                on:click=move |_| on_found.run(node)
                                on:pointerenter=move |_| found.at.set(i)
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
                                <span class:problem=!u.dropped class:muted=u.dropped>{u.reason.clone()}</span>
                            </button>
                        </li>
                    }
                } />
            </ul>
        </Modal>
    }
}
// }}}

// list_keys {{{
/// The list's rows, as the help shows them; `list_keys` acts on them, as a focused row is a
/// button, which the page's keys leave its arrows to
pub static LIST_KEYS: Table = Table {
    name: "The list",
    rows: &[
        doc(&["↑", "↓"], "Move between the rows, as k and j do"),
        doc(&["←"], "Fold the group with focus, as h does"),
        doc(&["→"], "Unfold the group with focus, as l does"),
        doc(&["enter"], "Edit the item with focus"),
    ],
    parent: None,
    leave: None,
};

/// Moves focus between the list's rows, and folds and unfolds the group with focus
fn list_keys() {
    use wasm_bindgen::JsCast;
    crate::ui::window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        let held = ev.ctrl_key() || ev.meta_key() || ev.alt_key() || ev.shift_key();
        if held || ev.default_prevented() || !crate::keyscope::page_keys() || window_open() {
            return;
        }
        let html = |e: web_sys::Element| e.dyn_into::<web_sys::HtmlElement>().ok();
        let Ok(found) = document().query_selector_all("ul.items button.item") else {
            return;
        };
        let rows: Vec<web_sys::HtmlElement> = (0..found.length())
            .filter_map(|i| html(found.item(i)?.dyn_into().ok()?))
            .collect();
        let active = document().active_element();
        let at = rows
            .iter()
            .position(|r| active.as_ref().is_some_and(|a| r.is_same_node(Some(a))));
        let to = match (ev.key().as_str(), at) {
            ("ArrowDown" | "j", Some(i)) => (i + 1).min(rows.len().saturating_sub(1)),
            ("ArrowUp" | "k", Some(i)) => i.saturating_sub(1),
            ("ArrowDown" | "j" | "ArrowUp" | "k", None) => 0,
            (key @ ("ArrowLeft" | "h" | "ArrowRight" | "l"), Some(i)) => {
                // its fold button shows ▾ while open and ▸ while folded
                let unfold = matches!(key, "ArrowRight" | "l");
                let toggle = rows[i]
                    .parent_element()
                    .and_then(|li| li.query_selector("button.plain").ok().flatten())
                    .and_then(html)
                    .filter(|t| (t.text_content().as_deref() == Some("▸")) == unfold);
                if let Some(toggle) = toggle {
                    ev.prevent_default();
                    toggle.click();
                    if let Some(node) = rows[i].get_attribute("data-node") {
                        crate::ui::focus_once_drawn(format!("button.item[data-node=\"{node}\"]"));
                    }
                }
                return;
            }
            _ => return,
        };
        if let Some(row) = rows.get(to) {
            ev.prevent_default();
            let _ = row.focus();
        }
    });
}
// }}}

// List {{{
#[component]
/// Each plan's rows, under its name while there are several
fn List(
    rows: Memo<Vec<(String, Vec<Row>)>>,
    on_open: Callback<PlanNode>,
    on_toggle: Callback<PlanNode>,
) -> impl IntoView {
    list_keys();
    let several = move || rows.with(|r| r.len() > 1);
    view! {
        <For each=move || rows.get() key=|(name, rows)| crate::ui::hashed(&(name, rows)) children=move |(name, rows)| view! {
            <Show when=several>
                <h3 class="listplan">{name.clone()}</h3>
            </Show>
            <PlanRows rows=rows on_open=on_open on_toggle=on_toggle />
        } />
    }
}

/// A plan's rows
#[component]
fn PlanRows(
    rows: Vec<Row>,
    on_open: Callback<PlanNode>,
    on_toggle: Callback<PlanNode>,
) -> impl IntoView {
    view! {
        <ul class="items">
            <For each=move || rows.clone() key=|r| crate::ui::hashed(r) children=move |row| {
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
                            data-node=node.id().to_string()
                            on:click=move |_| on_open.run(node)
                        >
                            <strong>{row.name.clone()}</strong>
                            {if row.dropped() {
                                view! { <span class="dates muted">"Dropped"</span> }.into_any()
                            } else {
                                view! {
                                    <span class="dates">{dates.unwrap_or_else(|| "Not scheduled".to_string())}</span>
                                    {row.unscheduled.map(|r| view! { <span class="problem">{format!("⚠ {}", model::reason(r))}</span> })}
                                }
                                .into_any()
                            }}
                            {row.violated.then(|| view! { <span class="problem">"⚠ Misses its date"</span> })}
                        </button>
                    </li>
                }
            } />
        </ul>
    }
}
// }}}
