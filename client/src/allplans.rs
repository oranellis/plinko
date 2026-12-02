//! Every visible plan on one chart. Clicking an item edits it in place; the chart itself is not
//! dragged, and new items are added in their plan.

// modules {{{
use std::collections::HashSet;

use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId, planner::items::dependency::PlanNode,
    scheduler::state::PlanVolatileState,
};
use uuid::Uuid;

use crate::model::NodeKind;
use crate::{
    card,
    context::{ContextBar, InfoPanel},
    data::DataWindow,
    draft::{Draft, Pick},
    edit_keys::EditKeys,
    editor::{self, WorkersWindow},
    gantt::{
        self, Gantt,
        arrange::Mark,
        layout::Viewport,
        scene::{self, Scene, Shown},
        shift::Editing,
    },
    guard::ConfirmLeave,
    icons::{Icon, IconKind},
    model,
    nav::{PlanTab, Route, navigate},
    plan::{Mode, ModeStack, SearchWindow, on_key, preview_of, staged_of, window_open},
    session::EditSession,
    ui::use_sync,
    views::{ViewButton, bands, load_of, use_view},
};
// }}}

#[component]
pub fn AllPlans() -> impl IntoView {
    let sync = use_sync();
    let (view, set_view) = use_view(true);
    let me = Memo::new(move |_| sync.me.with(|m| m.as_ref().map(|m| m.id)));
    let collapsed = RwSignal::new(HashSet::<Uuid>::new());
    let today = Signal::derive(move || {
        sync.tenant
            .with(|t| t.as_ref().map(|t| t.today()).unwrap_or_default())
    });
    // the plans someone is in, or every plan for an admin, not public plans they only look at
    let admin = Memo::new(move |_| sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin)));
    let shows = move |t: &plinko::multitenancy::tenant::Tenant, plan: &ShortId| {
        admin.get() || me.get().is_some_and(|me| t.member_of(plan, &me))
    };
    let scene = Memo::new(move |_| {
        let options = view.get();
        sync.schedule.with(|schedule| {
            let schedule = schedule.as_ref().map(|(_, s)| s);
            collapsed.with(|collapsed| {
                sync.tenant.with(|t| {
                    let Some(t) = t.as_ref() else {
                        return Scene::empty(today.get_untracked());
                    };
                    let mut shown: Vec<Shown> = t
                        .plans()
                        .iter()
                        .filter(|(id, _)| shows(t, id))
                        .map(|(id, plan)| Shown {
                            id: *id,
                            plan,
                            state: schedule.and_then(|s| s.plans.get(id)),
                            hours: t.plan_hours(plan),
                        })
                        .collect();
                    shown.sort_by(|a, b| (a.plan.name(), a.id).cmp(&(b.plan.name(), b.id)));
                    let split = bands(t, &shown, me.get(), options, true);
                    let load = load_of(t, schedule);
                    let options = scene::Options {
                        boxed: true,
                        only: me.get().filter(|_| options.mine),
                        split,
                        faces: options.split,
                        load: &load,
                    };
                    scene::compose(&shown, &options, collapsed, t.today())
                })
            })
        })
    });
    let owner = move |mark: Mark| scene.with_untracked(|s| s.owners.get(&mark.id()).copied());
    let with_plan =
        move |mark: Mark, f: &dyn Fn(&plinko::planner::plan::Plan, Option<&PlanVolatileState>)| {
            let Some(id) = owner(mark) else {
                return;
            };
            sync.schedule.with_untracked(|schedule| {
                sync.tenant.with_untracked(|t| {
                    if let Some(plan) = t.as_ref().and_then(|t| t.plans().get(&id)) {
                        f(plan, schedule.as_ref().and_then(|(_, s)| s.plans.get(&id)));
                    }
                })
            })
        };
    // tracked, as the plan's page reads them, so the lines follow a change to the links
    let links = Callback::new(move |mark: Mark| {
        let Some(id) = owner(mark) else {
            return Vec::new();
        };
        sync.with_plan(id, |plan| Some(gantt::links::links(plan, mark)))
            .unwrap_or_default()
    });
    let violation = Callback::new(move |mark: Mark| {
        let said = std::cell::RefCell::new(Vec::new());
        with_plan(mark, &|_, state| {
            *said.borrow_mut() = gantt::info::violation(state, mark);
        });
        said.into_inner()
    });
    // the item being edited, and the one selected with its bar under it, each in its plan
    let target = RwSignal::new(None::<(ShortId, PlanNode)>);
    let selected = RwSignal::new(None::<(ShortId, PlanNode)>);
    let session = EditSession::new(sync);
    let (draft, pristine, guard) = (session.draft, session.pristine, session.guard);
    let mode = session.mode;
    let probe: card::Probe = RwSignal::new(None);
    let spot = RwSignal::new(None::<PlanNode>);
    let (typing, statuses) = (session.typing(), session.statuses());
    let open_row = RwSignal::new(None::<usize>);
    let collect = RwSignal::new(false);
    let affine = crate::editor::AffinityKeys::new(mode);
    let data_of = RwSignal::new(None::<(ShortId, PlanNode)>);
    let deleting = RwSignal::new(None::<(ShortId, PlanNode)>);
    Effect::new(move |_| {
        let next = target
            .get()
            .and_then(|(plan, node)| Draft::open(sync, plan, node, None));
        data_of.set(None);
        if let Some(open) = target.get_untracked() {
            selected.set(Some(open));
        }
        session.open(target.get_untracked().map(|(plan, _)| plan), next);
    });
    let close = Callback::new(move |()| {
        guard.clean();
        target.set(None);
    });
    let target_gone = Memo::new(move |_| {
        target.get().is_some_and(|(plan, node)| {
            sync.with_plan(plan, |p| Some(model::nodes(p).contains(&node))) != Some(true)
        })
    });
    Effect::new(move |_| {
        if target_gone.get() {
            sync.notice.set(Some(
                "What was being edited was deleted, so the edit is gone".to_string(),
            ));
            close.run(());
        }
    });
    // whether it saved, as a refused save stays open
    let save = move || {
        let saved = session.save();
        if saved {
            close.run(());
        }
        saved
    };
    let on_save = Callback::new(move |()| {
        save();
    });
    // while a card handle is lit a click links, unlinks or places the edited item, which only
    // works within its own plan. Returns whether the click was used.
    let card_click = move |clicked: Option<PlanNode>| {
        let Some((plan, _)) = target.get_untracked() else {
            return false;
        };
        if !session.picking() {
            return false;
        }
        if clicked.is_some_and(|c| owner(c) != Some(plan)) {
            sync.notice
                .set(Some("Links can only be made within a plan".to_string()));
            return true;
        }
        session.card_click(clicked)
    };
    let edit = Callback::new(move |item: (ShortId, PlanNode)| {
        guard.then(move || target.set(Some(item)));
    });
    // a plan's name opens the plan; a tap selects an item, or while editing switches the
    // editor to it
    let tap = Callback::new(move |node: PlanNode| {
        let Some(plan) = owner(node) else {
            return;
        };
        if node.id() == scene::plan_mark(plan) {
            guard.then(move || navigate(Route::Plan(plan, PlanTab::Gantt, None)));
            return;
        }
        if card_click(Some(node)) {
            return;
        }
        if target.get_untracked().is_some() {
            edit.run((plan, node));
        } else {
            selected.set(Some((plan, node)));
        }
    });
    let open = Callback::new(move |node: PlanNode| {
        if card_click(Some(node)) {
            return;
        }
        if let Some(plan) = owner(node).filter(|p| node.id() != scene::plan_mark(*p)) {
            edit.run((plan, node));
        }
    });
    let on_blank = Callback::new(move |()| {
        if card_click(None) {
            return;
        }
        selected.set(None);
        if target.get_untracked().is_some() {
            guard.then(move || close.run(()));
        }
    });
    let selected_only =
        Memo::new(move |_| target.with(Option::is_none) && selected.with(Option::is_some));
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
        move || selected_only.get(),
        Callback::new(move |()| selected.set(None)),
    );
    let editing_one = Memo::new(move |_| target.with(Option::is_some));
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
        move || editing_one.get(),
        Callback::new(move |()| guard.then(move || close.run(()))),
    );
    let jump = RwSignal::new(0u32);
    let searching = RwSignal::new(false);
    let on_delete = Callback::new(move |()| {
        deleting.set(target.get_untracked().or(selected.get_untracked()));
    });
    let delete = Callback::new(move |()| {
        let Some((plan, node)) = deleting.get_untracked() else {
            return;
        };
        deleting.set(None);
        editor::remove_items(sync, plan, &[node]);
        selected.set(None);
        if target.get_untracked().is_some_and(|(_, n)| n == node) {
            close.run(());
        }
    });
    let keys = EditKeys {
        sync,
        plan: Signal::derive(move || target.get().or(selected.get()).map(|(p, _)| p)),
        draft,
        item: Signal::derive(move || target.get().or(selected.get()).map(|(_, n)| n)),
        also: Signal::stored(Vec::new()),
        mode,
        open_row,
        collect,
        affine,
        searching,
        jump,
        on_nothing: Callback::new(move |()| {
            card_click(None);
        }),
        session,
        open_selected: Callback::new(move |()| {
            if let Some(item) = selected.get_untracked() {
                edit.run(item);
            }
        }),
        save: on_save,
        delete: on_delete,
        paused: Signal::stored(false),
    };
    keys.listen();
    // the arrows, and h j k l where the chart's own keys leave them, go from item to item while
    // nothing is being edited, and scroll the chart while nothing is selected
    let keep_in_view = RwSignal::new(None::<Mark>);
    let nudge = RwSignal::new(None::<(f64, f64)>);
    let browsing = move || {
        target.try_with_untracked(Option::is_none).unwrap_or(false)
            && !statuses.get_untracked()
            && !window_open()
    };
    let ours = move |mark: Mark| owner(mark).is_some();
    for (key, step) in crate::plan::ARROWS {
        let go = Callback::new(move |()| {
            let Some((_, from)) = selected.get_untracked() else {
                nudge.set(Some(crate::plan::step_of(step)));
                return;
            };
            let to = scene.with_untracked(|s| {
                gantt::arrange::neighbour(&s.arrangement.placed, from, step, ours)
            });
            if let Some((to, plan)) = to.and_then(|to| Some((to, owner(to)?))) {
                selected.set(Some((plan, to)));
                keep_in_view.set(Some(to));
            }
        });
        on_key(key, browsing, go);
    }
    let unselected = move || browsing() && selected.with_untracked(Option::is_none);
    let first = Callback::new(move |()| {
        let to = scene.with_untracked(|s| gantt::arrange::first(&s.arrangement.placed, ours));
        if let Some((to, plan)) = to.and_then(|to| Some((to, owner(to)?))) {
            selected.set(Some((plan, to)));
            keep_in_view.set(Some(to));
        }
    });
    on_key("Enter", unselected, first);
    let workers_card =
        Memo::new(move |_| draft.with(|d| d.as_ref().map(|d| d.node).filter(|n| n.has_card())));
    // the bar is the edited item's, docked once its draft is there as parts of it are chosen
    // from the draft, or the selected item's under it on the chart
    let drafted = Memo::new(move |_| draft.with(|d| d.as_ref().map(|d| d.node)));
    let bar_of = Memo::new(move |_| target.get().or(selected.get()));
    let docked = Memo::new(move |_| target.get().is_some_and(|(_, n)| drafted.get() == Some(n)));
    let on_toggle = Callback::new(move |node: PlanNode| {
        collapsed.update(|c| {
            if !c.remove(&node.id()) {
                c.insert(node.id());
            }
        })
    });
    let viewport = RwSignal::new(None::<Viewport>);
    // where the bar goes under the selected item
    let main_box = NodeRef::<leptos::html::Div>::new();
    let bar_at = Memo::new(move |_| {
        let (_, node) = bar_of.get()?;
        let vp = viewport.get().unwrap_or_default();
        let size = main_box
            .get_untracked()
            .map(|m| (f64::from(m.client_width()), f64::from(m.client_height())));
        scene.with(|s| crate::plan::bar_spot(s, vp, &[], node, size))
    });
    let bar_item = Memo::new(move |_| {
        bar_of
            .get()
            .filter(|_| target.with(Option::is_some) || bar_at.with(Option::is_some))
    });
    let focus = RwSignal::new(None::<Mark>);
    let plan_ids = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let mut ids: Vec<ShortId> = t
                .as_ref()
                .map(|t| {
                    t.plans()
                        .keys()
                        .filter(|id| shows(t, id))
                        .copied()
                        .collect()
                })
                .unwrap_or_default();
            ids.sort();
            ids
        })
    });
    // what a search finds is picked while picking, otherwise edited and put in the middle,
    // opening anything folded round it
    let on_found = Callback::new(move |node: PlanNode| {
        searching.set(false);
        if card_click(Some(node)) {
            return;
        }
        let Some(plan) = owner(node) else {
            return;
        };
        collapsed.update(|c| {
            c.remove(&scene::plan_mark(plan));
            let mut inside = model::parent_of_in(sync, plan, node);
            while let Some(group) = inside {
                c.remove(&group);
                inside = model::parent_of_in(sync, plan, PlanNode::TaskGroup(group));
            }
        });
        selected.set(Some((plan, node)));
        if target.get_untracked().is_some() {
            edit.run((plan, node));
        }
        set_timeout(
            move || focus.set(Some(node)),
            std::time::Duration::from_millis(50),
        );
    });
    // while picking links, only the edited item's plan is searched
    let search_plans = move || match (target.get_untracked(), session.picking()) {
        (Some((plan, _)), true) => vec![plan],
        _ => plan_ids.get_untracked(),
    };
    let picked = Signal::derive(move || {
        draft.with(|d| match d.as_ref().and_then(|d| d.pick.map(|p| (p, d))) {
            Some((Pick::Before, d)) => d.dependencies.clone(),
            Some((Pick::After, d)) => d.dependents.clone(),
            _ => Vec::new(),
        })
    });
    let hovered = RwSignal::new(None::<PlanNode>);
    // a memo, as the chart reads it many times a frame
    let staged = Memo::new(move |_| {
        draft.with(|d| {
            d.as_ref().map(|d| {
                let mut staged = staged_of(d);
                staged.preview = pristine.with_value(|was| {
                    let (plan, _) = target.get()?;
                    let span = scene.with(|s| s.placed(d.node).map(|p| p.span))?;
                    sync.with_tenant_plan(plan, |t, p| {
                        preview_of(t.plan_hours(p), span, was.as_ref()?, d)
                    })
                });
                staged
            })
        })
    });
    // the panel is for what is hovered, or while editing for the edited item and what is hovered
    // in its plan
    let looked_plan = Memo::new(move |_| {
        let hovered = hovered.get().and_then(|node| {
            let plan = scene.with(|s| s.owners.get(&node.id()).copied())?;
            (node.id() != scene::plan_mark(plan)).then_some((plan, node))
        });
        match target.get() {
            Some((plan, node)) => {
                Some((plan, hovered.filter(|h| h.0 == plan).map_or(node, |h| h.1)))
            }
            None => hovered.or(selected.get()),
        }
    });
    let plan_of_look = Memo::new(move |_| looked_plan.get().map(|(p, _)| p));
    crate::shell::use_page_title(|| "All plans".to_string());
    let toolbar_left = NodeRef::<leptos::html::Div>::new();
    let header_left = RwSignal::new(0.0);
    Effect::new(move |_| {
        if let Some(el) = toolbar_left.get() {
            header_left.set(f64::from(el.offset_left() + el.offset_width()) + crate::plan::FADE);
        }
    });
    view! {
        <div class="plan charted">
            <div class="toolbar">
                <div class="toolbar-buttons">
                    <div class="toolbar-left" node_ref=toolbar_left>
                        <button type="button" class="toolbar-btn" title="Back to plans" aria-label="Back to plans" on:click=move |_| navigate(Route::Plans)>
                            <Icon kind=IconKind::Back />
                        </button>
                        <button type="button" class="toolbar-btn" title="Jump to today" aria-label="Jump to today" on:click=move |_| jump.update(|n| *n += 1)>
                            <Icon kind=IconKind::Today />
                        </button>
                        <button type="button" class="toolbar-btn keeps" title="Search" aria-label="Search" on:click=move |_| searching.set(true)>
                            <Icon kind=IconKind::Search />
                        </button>
                    </div>
                    <div class="toolbar-right">
                        <ViewButton options=view on_change=set_view />
                    </div>
                </div>
            </div>
            <div class="workspace">
                <div class="main" node_ref=main_box>
                    <Gantt
                        scene=scene.into()
                        header_left=header_left
                        today=today
                        viewport=viewport
                        links=links
                        violation=violation
                        on_open=tap
                        on_edit=open
                        editing=Editing::none()
                        selected=Signal::derive(move || bar_of.get().map(|(_, n)| n))
                        on_toggle=on_toggle
                        on_blank=on_blank
                        staged=staged
                        probe=probe
                        spot=spot
                        jump=jump
                        focus=focus
                        keep_in_view=keep_in_view
                        nudge=nudge
                        hovered=hovered
                        readonly=true
                    />
                    // the editor's parts, which become one sheet at the bottom when there is no
                    // room for them apart
                    <div class="editsheet">
                    {move || plan_of_look.get().map(|plan: ShortId| {
                        let edited = target.get().is_some_and(|(p, _)| p == plan);
                        let panel_draft = if edited { draft } else { RwSignal::new(None::<Draft>) };
                        view! {
                            <InfoPanel
                                plan=plan
                                draft=panel_draft
                                looked=Signal::derive(move || looked_plan.get().map(|(_, n)| n))
                                on_save=on_save
                            />
                        }
                    })}
                    // made again for each item, as these are for one plan; the same one docks so
                    // it slides
                    {move || bar_item.get().map(|(plan, node)| view! {
                        <ContextBar
                            plan=plan
                            node=Some(node)
                            at=bar_at
                            docked=docked
                            draft=draft
                            probe=probe
                            spot=spot
                            typing=typing
                            statuses=statuses
                            on_change=Callback::new(move |()| guard.dirtied())
                            on_edit=Callback::new(move |()| edit.run((plan, node)))
                            on_data=Callback::new(move |()| data_of.set(Some((plan, node))))
                            on_save=on_save
                            on_cancel=close
                            on_delete=on_delete
                        />
                    })}
                    {move || target.get().filter(|_| workers_card.get().is_some()).map(|(plan, _)| view! {
                        <WorkersWindow plan=plan draft=draft mode=mode open_row=open_row collect=collect affine=affine />
                    })}
                    </div>
                    <ModeStack modes=Signal::derive(move || {
                        let mut modes = Vec::new();
                        if target.with(Option::is_some) {
                            modes.push(Mode::Editing);
                        }
                        if statuses.get() {
                            modes.push(Mode::Statuses);
                        }
                        if mode.get().on_card() {
                            modes.push(Mode::Workers);
                        }
                        modes.extend(draft.with(|d| d.as_ref().and_then(|d| d.pick)).map(Mode::Picking));
                        modes
                    }) />
                    <card::Hint draft=draft note=Signal::derive(|| None) />
                </div>
                {move || data_of.get().map(|(plan, node)| view! {
                    <DataWindow plan=plan node=node on_close=Callback::new(move |()| data_of.set(None)) />
                })}
            </div>
            <ConfirmLeave guard=guard on_save=Callback::new(move |()| save()) />
            {move || searching.get().then(|| view! {
                <SearchWindow plans=search_plans() on_found=on_found picked=picked on_close=Callback::new(move |_| searching.set(false)) />
            })}
            {move || deleting.get().map(|(plan, node)| {
                let name = sync
                    .with_plan_untracked(plan, |p| Some(model::node_name(p, node)))
                    .unwrap_or_default();
                view! {
                    <crate::ui::ConfirmDelete what=name on_delete=delete on_keep=Callback::new(move |()| deleting.set(None)) />
                }
            })}
        </div>
    }
}
