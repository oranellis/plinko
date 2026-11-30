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

use crate::{
    card,
    context::{ContextBar, InfoPanel},
    data::DataWindow,
    draft::{Draft, Pick},
    edit_keys::EditKeys,
    editor::{self, WorkersWindow},
    gantt::{
        self, Gantt,
        arrange::{Mark, Step},
        layout::Viewport,
        scene::{self, Scene, Shown},
        shift::Editing,
    },
    guard::{ConfirmLeave, Guard},
    icons::{Icon, IconKind},
    model,
    nav::{PlanTab, Route, navigate},
    plan::{Mode, ModeStack, SearchWindow, on_key, on_letter, preview_of, staged_of, window_open},
    ui::{Modal, use_sync},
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
                        .map(|(id, plan)| Shown {
                            id: *id,
                            plan,
                            state: schedule.and_then(|s| s.plans.get(id)),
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
    let links = Callback::new(move |mark: Mark| {
        let found = std::cell::RefCell::new(Vec::new());
        with_plan(mark, &|plan, state| {
            *found.borrow_mut() = gantt::links::links(plan, state, mark);
        });
        found.into_inner()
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
    // a pick to start once the next item opens, asked for by a key on a selected item
    let grabbing = StoredValue::new(None::<Pick>);
    let lengthening = StoredValue::new(false);
    let draft = RwSignal::new(None::<Draft>);
    let pristine = StoredValue::new(None::<Draft>);
    let guard = Guard::new();
    guard.watch_clicks();
    let probe: card::Probe = RwSignal::new(None);
    let spot = RwSignal::new(None::<PlanNode>);
    let typing = RwSignal::new(false);
    let statuses = RwSignal::new(false);
    let workers = RwSignal::new(None::<usize>);
    let open_row = RwSignal::new(None::<usize>);
    let collect = RwSignal::new(false);
    let affine = crate::editor::AffinityKeys::new();
    let data_of = RwSignal::new(None::<PlanNode>);
    let deleting = RwSignal::new(None::<(ShortId, PlanNode)>);
    Effect::new(move |_| {
        let next = target
            .get()
            .and_then(|(plan, node)| Draft::open(sync, plan, node, None));
        match next {
            Some(_) => guard.opened(),
            None => guard.closed(),
        }
        typing.set(false);
        statuses.set(false);
        workers.set(None);
        data_of.set(None);
        if let Some(open) = target.get_untracked() {
            selected.set(Some(open));
        }
        let grab = grabbing.get_value().filter(|_| next.is_some());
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
        if let (Some(pick), Some((plan, _))) = (grab, target.get_untracked()) {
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
    let close = Callback::new(move |()| {
        guard.clean();
        target.set(None);
    });
    let on_save = Callback::new(move |()| {
        if let (Some((plan, _)), Some(d)) = (target.get_untracked(), draft.get_untracked())
            && !editor::staffable(sync, plan, &d)
        {
            sync.notice.set(Some(editor::UNSTAFFABLE.to_string()));
            return;
        }
        if let (Some((plan, _)), Some(mut edited)) = (target.get_untracked(), draft.get_untracked())
        {
            // keep others' concurrent changes; apply only what was changed here
            let now = Draft::open(sync, plan, edited.node, None);
            if let (Some(was), Some(now)) = (pristine.get_value(), now) {
                edited = edited.onto(&was, now);
            }
            editor::save(sync, plan, &edited);
        }
        close.run(());
    });
    // while a card handle is lit a click links, unlinks or places the edited item, which only
    // works within its own plan. Returns whether the click was used.
    let card_click = move |clicked: Option<PlanNode>| {
        let Some((plan, _)) = target.get_untracked() else {
            return false;
        };
        if !draft.with_untracked(|d| d.as_ref().is_some_and(|d| d.pick.is_some())) {
            return false;
        }
        if clicked.is_some_and(|c| owner(c) != Some(plan)) {
            sync.notice
                .set(Some("Links can only be made within a plan".to_string()));
            return true;
        }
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
        if failure.is_some() {
            sync.notice.set(failure);
        }
        used
    };
    let edit = Callback::new(move |item: (ShortId, PlanNode)| {
        guard.then(Callback::new(move |()| target.set(Some(item))));
    });
    // a plan's name opens the plan; a tap selects an item, or while editing switches the
    // editor to it
    let tap = Callback::new(move |node: PlanNode| {
        let Some(plan) = owner(node) else {
            return;
        };
        if node.id() == scene::plan_mark(plan) {
            navigate(Route::Plan(plan, PlanTab::Gantt, None));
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
            guard.then(close);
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
        Callback::new(move |()| guard.then(close)),
    );
    let card_picking =
        Memo::new(move |_| draft.with(|d| d.as_ref().is_some_and(|d| d.pick.is_some())));
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Mode,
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
    let jump = RwSignal::new(0u32);
    let searching = RwSignal::new(false);
    let keys = EditKeys {
        sync,
        plan: Signal::derive(move || target.get().or(selected.get()).map(|(p, _)| p)),
        draft,
        item: Signal::derive(move || target.get().or(selected.get()).map(|(_, n)| n)),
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
    on_letter(move |key| {
        if window_open() {
            return false;
        }
        if keys.letter(key) {
            return true;
        }
        // on an item only selected, e edits it and a pick opens it to edit and starts the pick
        let Some(item) = selected
            .get_untracked()
            .filter(|_| target.get_untracked().is_none())
        else {
            return false;
        };
        let pick = match key {
            'e' => None,
            'l' => {
                lengthening.set_value(true);
                None
            }
            'c' if crate::edit_keys::can_hold(item.1) => Some(Pick::Day),
            'd' => Some(Pick::Before),
            'f' => Some(Pick::After),
            'g' => Some(Pick::Group),
            _ => return false,
        };
        grabbing.set_value(pick);
        edit.run(item);
        true
    });
    on_key(
        "Enter",
        move || {
            editing_one.try_get_untracked().unwrap_or(false)
                && !window_open()
                && !keys.picking_day()
        },
        on_save,
    );
    let on_delete = Callback::new(move |()| {
        deleting.set(target.get_untracked().or(selected.get_untracked()));
    });
    let delete = Callback::new(move |()| {
        let Some((plan, node)) = deleting.get_untracked() else {
            return;
        };
        deleting.set(None);
        editor::remove_item(sync, plan, node);
        selected.set(None);
        if target.get_untracked().is_some_and(|(_, n)| n == node) {
            close.run(());
        }
    });
    on_key(
        "Enter",
        move || deleting.try_get_untracked().flatten().is_some(),
        delete,
    );
    for key in ["Delete", "Backspace"] {
        on_key(
            key,
            move || {
                (editing_one.try_get_untracked().unwrap_or(false)
                    || selected_only.try_get_untracked().unwrap_or(false))
                    && !window_open()
                    && !keys.on_workers()
            },
            on_delete,
        );
    }
    // the arrows go from item to item while nothing is being edited
    let keep_in_view = RwSignal::new(None::<Mark>);
    let browsing = move || {
        target.try_with_untracked(Option::is_none).unwrap_or(false)
            && !statuses.get_untracked()
            && !window_open()
    };
    for (key, step) in [
        ("ArrowUp", Step::Up),
        ("ArrowDown", Step::Down),
        ("ArrowLeft", Step::Left),
        ("ArrowRight", Step::Right),
    ] {
        let go = Callback::new(move |()| {
            let from = selected.get_untracked().map(|(_, node)| node);
            let ours = |mark: Mark| owner(mark).is_some();
            let to = scene.with_untracked(|s| match from {
                Some(from) => gantt::arrange::neighbour(&s.arrangement.placed, from, step, ours),
                None => gantt::arrange::first(&s.arrangement.placed, ours),
            });
            if let Some((to, plan)) = to.and_then(|to| Some((to, owner(to)?))) {
                selected.set(Some((plan, to)));
                keep_in_view.set(Some(to));
            }
        });
        on_key(key, browsing, go);
    }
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
                .map(|t| t.plans().keys().copied().collect())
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
    let search_plans = move || match (target.get_untracked(), card_picking.get_untracked()) {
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
                        staged=Signal::derive(move || draft.with(|d| d.as_ref().map(|d| {
                            let mut staged = staged_of(d);
                            staged.preview = pristine.with_value(|was| {
                                let (plan, _) = target.get()?;
                                let span = scene.with(|s| s.placed(d.node).map(|p| p.span))?;
                                sync.tenant.with(|t| preview_of(t.as_ref()?.plans().get(&plan)?, span, was.as_ref()?, d))
                            });
                            staged
                        })))
                        probe=probe
                        spot=spot
                        jump=jump
                        focus=focus
                        keep_in_view=keep_in_view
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
                            on_data=Callback::new(move |()| data_of.set(Some(node)))
                            on_save=on_save
                            on_cancel=close
                            on_delete=on_delete
                        />
                    })}
                    {move || target.get().filter(|_| workers_card.get().is_some()).map(|(plan, _)| view! {
                        <WorkersWindow plan=plan draft=draft cursor=workers open_row=open_row collect=collect affine=affine />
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
                        if workers.with(Option::is_some) {
                            modes.push(Mode::Workers);
                        }
                        modes.extend(draft.with(|d| d.as_ref().and_then(|d| d.pick)).map(Mode::Picking));
                        modes
                    }) />
                    <card::Hint draft=draft note=Signal::derive(|| None) />
                </div>
                {move || target.get().zip(data_of.get()).map(|((plan, _), node)| view! {
                    <DataWindow plan=plan node=node on_close=Callback::new(move |()| data_of.set(None)) />
                })}
            </div>
            <ConfirmLeave guard=guard on_save=on_save />
            {move || searching.get().then(|| view! {
                <SearchWindow plans=search_plans() on_found=on_found picked=picked on_close=Callback::new(move |_| searching.set(false)) />
            })}
            {move || deleting.get().map(|(plan, node)| {
                let name = sync.tenant.with_untracked(|t| {
                    let plan = t.as_ref().and_then(|t| t.plans().get(&plan));
                    plan.map(|p| model::node_name(p, node)).unwrap_or_default()
                });
                let keep = Callback::new(move |()| deleting.set(None));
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
        </div>
    }
}
