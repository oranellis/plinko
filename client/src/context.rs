//! The button bar and info panel for the item selected or edited on the chart.

// modules {{{
use leptos::{html, prelude::*};
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    planner::items::{
        dependency::PlanNode,
        parent::Parent,
        plan_buffer::PlanBufferPatch,
        task::{Status, Worker},
    },
    planner::plan_update::PlanUpdate,
};
use uuid::Uuid;

use crate::model::NodeKind;
use crate::{
    card::{Card, Probe},
    data::blocks_said,
    draft::Draft,
    edit_keys::{EDIT_KEYS, SELECTED_KEYS, STATUS_KEYS},
    format,
    gantt::shift::Held,
    icons::{Icon, IconKind},
    mine::set_status,
    model,
    person::PersonButton,
    sync::Sync,
    ui::{KeyBadge, use_sync},
};
// }}}

// constants {{{
/// (status, label, icon, colour), in the order they are listed
pub(crate) const STATUSES: [(Status, &str, IconKind, &str); 5] = [
    (
        Status::NotStarted,
        "Not started",
        IconKind::Circle,
        "#9e9e9e",
    ),
    (Status::InProgress, "In progress", IconKind::Play, "#ff9800"),
    (Status::OnHold, "On hold", IconKind::Pause, "#b39ddb"),
    (Status::Completed, "Completed", IconKind::Tick, "#43c463"),
    (Status::Dropped, "Dropped", IconKind::Drop, "#8d6e63"),
];
// }}}

// helpers {{{
/// The status a click on the status button moves a task to, on towards done
pub fn next(status: Status) -> Status {
    match status {
        Status::NotStarted | Status::OnHold => Status::InProgress,
        Status::InProgress | Status::Completed => Status::Completed,
        Status::Dropped => Status::NotStarted,
    }
}

fn position(status: Status) -> usize {
    STATUSES.iter().position(|s| s.0 == status).unwrap_or(0)
}
// }}}

/// Distances from the bar under an item at which it starts to fade, and is gone
const FADE_FROM: f64 = 80.0;
const FADE_TO: f64 = 260.0;

// ContextBar {{{
/// Placed at `at` on the chart, or `docked` at the bottom beside the `InfoPanel` while its item
/// is edited or created
#[component]
pub fn ContextBar(
    plan: ShortId,
    /// `None` for an item still being created
    node: Option<PlanNode>,
    at: Memo<Option<(f64, f64)>>,
    docked: Memo<bool>,
    draft: RwSignal<Option<Draft>>,
    probe: Probe,
    spot: RwSignal<Option<PlanNode>>,
    typing: crate::edit_keys::ModeFlag,
    on_change: Callback<()>,
    /// Whether the status list is open; a key can open it too
    statuses: crate::edit_keys::ModeFlag,
    on_edit: Callback<()>,
    on_data: Callback<()>,
    on_save: Callback<()>,
    on_cancel: Callback<()>,
    on_delete: Callback<()>,
    /// The rest of the selection, whose tasks take the same status and which a bin deletes with it
    #[prop(optional, into)]
    others: Option<Signal<Vec<PlanNode>>>,
    #[prop(optional)] on_delete_all: Option<Callback<()>>,
) -> impl IntoView {
    let others = others.unwrap_or_else(|| Signal::stored(Vec::new()));
    let sync = use_sync();
    let shared = Signal::derive(move || {
        sync.tenant
            .with(|t| t.as_ref().and_then(|t| crate::shared::note(t, plan, node?)))
    });
    let copy_of = Memo::new(move |_| {
        sync.tenant.with(|t| {
            t.as_ref()
                .and_then(|t| crate::shared::shared_from(t, plan, node?))
        })
    });
    let task_of = |n: PlanNode| match n {
        PlanNode::Task(id) => Some(id),
        _ => None,
    };
    // under an item the bar fades as the pointer goes away from it, and is gone past a distance
    let bar = NodeRef::<html::Div>::new();
    let near = RwSignal::new(1.0_f64);
    crate::ui::window_listener("pointermove", move |ev: web_sys::PointerEvent| {
        let Some(el) = bar.try_get_untracked().flatten() else {
            return;
        };
        let r = el.get_bounding_client_rect();
        let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let dx = (r.left() - x).max(x - r.right()).max(0.0);
        let dy = (r.top() - y).max(y - r.bottom()).max(0.0);
        let away = dx.hypot(dy);
        let shown = (1.0 - (away - FADE_FROM) / (FADE_TO - FADE_FROM)).clamp(0.0, 1.0);
        if near.get_untracked() != shown {
            near.try_set(shown);
        }
    });
    view! {
        <div
            class="contextbar"
            node_ref=bar
            class:docked=move || docked.get()
            class:fadein=node.is_none()
            style=move || match (docked.get(), at.get()) {
                (false, Some((left, top))) => {
                    // while its statuses are open for the keys it shows in full, wherever the pointer is
                    let shown = if statuses.get() { 1.0 } else { near.get() };
                    let gone = if shown == 0.0 { "pointer-events:none;" } else { "" };
                    format!("left:{left}px;top:{top}px;opacity:{shown};{gone}")
                }
                _ => String::new(),
            }
            on:click=|ev| ev.stop_propagation()
        >
            // docked, the bar is the right of the card the item's panel makes with it
            <Show when=move || docked.get()>
                <Marks leaf=Signal::derive(move || draft.with(|d| d.as_ref().is_some_and(|d| d.dependents.is_empty()))) shared=shared />
            </Show>
            <Show when=move || docked.get()>
                <Card plan=plan draft=draft probe=probe spot=spot typing=typing on_change=on_change />
            </Show>
            <div class="stripbuttons">
            // a status for every task in the selection, shown by the first of them
            {move || {
                let mut tasks: Vec<Uuid> = node.and_then(task_of).into_iter().collect();
                tasks.extend(others.get().into_iter().filter_map(task_of));
                match (node, tasks.split_first()) {
                    (_, Some((first, rest))) => view! { <StatusSwitch plan=plan task=*first open=statuses also=rest.to_vec() /> }.into_any(),
                    (Some(PlanNode::PlanBuffer(id)), None) => view! { <SetStart plan=plan buffer=id /> }.into_any(),
                    _ => ().into_any(),
                }
            }}
            {move || (!docked.get() && others.with(|o| !o.is_empty())).then_some(on_delete_all).flatten().map(|delete_all| view! {
                <button type="button" class="ctx" title="Delete the selected items" aria-label="Delete the selected items" on:click=move |_| delete_all.run(())>
                    <Icon kind=IconKind::Bin size=20 />
                    <KeyBadge key="delete" of=&SELECTED_KEYS />
                </button>
            })}
            {move || match (node, copy_of.get()) {
                (_, Some(from)) => view! { <crate::shared::OriginalButton from=from /> }.into_any(),
                (Some(PlanNode::Milestone(id)), None) if others.with(Vec::is_empty) => {
                    view! { <crate::shared::ShareButton plan=plan milestone=id /> }.into_any()
                }
                _ => ().into_any(),
            }}
            // data and editing are for one item, so they go while several are selected; a copy's
            // data is its original's
            {move || (node.is_some_and(NodeKind::has_data) && copy_of.get().is_none() && others.with(Vec::is_empty)).then(|| view! {
                <button type="button" class="ctx" title="Data" aria-label="Data" on:click=move |_| on_data.run(())>
                    <Icon kind=IconKind::Data size=20 />
                </button>
            })}
            <Show
                when=move || docked.get()
                fallback=move || others.with(Vec::is_empty).then(|| view! {
                    <button type="button" class="ctx" title="Edit" aria-label="Edit" on:click=move |_| on_edit.run(())>
                        <Icon kind=IconKind::Pencil size=20 />
                        <KeyBadge key="e" of=&SELECTED_KEYS />
                    </button>
                })
            >
                <Extras plan=plan draft=draft />
                {match node {
                    Some(_) => view! { <EditSwitch on_save=on_save on_cancel=on_cancel on_delete=on_delete /> }.into_any(),
                    None => view! { <EditSwitch on_save=on_save on_cancel=on_cancel /> }.into_any(),
                }}
            </Show>
            </div>
        </div>
    }
}
// }}}

// InfoPanel {{{
/// An item's name over its facts: in the chart's corner for the item looked at, or beside the
/// docked bar for the one being edited, whose name is then editable in place
#[component]
pub fn InfoPanel(
    plan: ShortId,
    draft: RwSignal<Option<Draft>>,
    #[prop(into)] looked: Signal<Option<PlanNode>>,
) -> impl IntoView {
    let sync = use_sync();
    let edited = Memo::new(move |_| draft.with(|d| d.as_ref().map(|d| d.node)));
    let seen = Memo::new(move |_| {
        let node = looked.get().filter(|_| edited.get().is_none())?;
        sync.with_plan(plan, |p| Draft::of(p, node))
    });
    let shown = Signal::derive(move || draft.get().or_else(|| seen.get()));
    let shared = Signal::derive(move || {
        let node = shown.with(|d| d.as_ref().map(|d| d.node))?;
        sync.tenant
            .with(|t| t.as_ref().and_then(|t| crate::shared::note(t, plan, node)))
    });
    let tied = Signal::derive(move || {
        let node = shown.with(|d| d.as_ref().map(|d| d.node))?;
        sync.tenant
            .with(|t| t.as_ref().and_then(|t| crate::ties::fact(t, plan, node)))
    });
    let name = move || {
        seen.with(|d| {
            d.as_ref().map(|d| match (d.name.is_empty(), d.node) {
                (false, _) => d.name.clone(),
                (true, PlanNode::PlanBuffer(_)) => "Buffer".to_string(),
                (true, _) => "Delay".to_string(),
            })
        })
    };
    view! {
        <div
            class="infopanel"
            class:docked=move || edited.get().is_some()
            class:gone=move || shown.with(Option::is_none)
            on:click=|ev| ev.stop_propagation()
        >
            <Show when=move || edited.get().is_none()>
                <Marks leaf=Signal::derive(move || seen.with(|d| d.as_ref().is_some_and(|d| d.dependents.is_empty()))) shared=shared tied=tied />
            </Show>
            // rebuilt for each item edited, so a new one's name is selected to type over
            {move || match edited.get() {
                Some(_) => view! { <NameBox draft=draft /> }.into_any(),
                None => view! { <p class="infoname">{name}</p> }.into_any(),
            }}
            <Facts plan=plan of=shown />
        </div>
    }
}
// }}}

// Marks {{{
/// What is worth knowing at a glance about an item, a column of icons in the top right corner
#[component]
fn Marks(
    #[prop(into)] leaf: Signal<bool>,
    shared: Signal<Option<String>>,
    #[prop(optional, into)] tied: Option<Signal<Option<String>>>,
) -> impl IntoView {
    let tied = tied.unwrap_or_else(|| Signal::stored(None));
    view! {
        <div class="marks">
            {move || tied.get().map(|said| view! {
                <span class="mark tied" title=said.clone() aria-label=said><Icon kind=IconKind::Spec size=20 /></span>
            })}
            <Show when=move || leaf.get()>
                <span class="mark" title="Nothing waits for it"><Icon kind=IconKind::Leaf size=20 /></span>
            </Show>
            {move || shared.get().map(|said| view! {
                <span class="mark shared" title=said.clone() aria-label=said><Icon kind=IconKind::Link size=20 /></span>
            })}
        </div>
    }
}
// }}}

// NameBox {{{
/// Edited in place, growing upwards to as many lines as it needs. A buffer has no name.
#[component]
pub fn NameBox(draft: RwSignal<Option<Draft>>) -> impl IntoView {
    let (node, new, copy) = draft.with_untracked(|d| {
        (
            d.as_ref().map(|d| d.node),
            d.as_ref().is_some_and(|d| d.new),
            d.as_ref().is_some_and(|d| d.shared_from.is_some()),
        )
    });
    let input = NodeRef::<html::Textarea>::new();
    // the name as the box was entered, which escape puts back
    let typed_over = StoredValue::new(None::<String>);
    let fit = move || {
        if let Some(input) = input.try_get_untracked().flatten() {
            // scroll height leaves out the border, which the box's height includes
            let _ = input.set_attribute("style", "height:auto");
            let border = input.offset_height() - input.client_height();
            let _ = input.set_attribute(
                "style",
                &format!("height:{}px", input.scroll_height() + border),
            );
        }
    };
    // another width wraps it onto another number of lines
    crate::ui::window_listener("resize", move |_: web_sys::Event| {
        request_animation_frame(fit)
    });
    // a new item's name is selected at once; any later would select what was typed since
    let was = draft.with_untracked(|d| d.as_ref().map(|d| d.name.clone()).unwrap_or_default());
    request_animation_frame(move || {
        fit();
        let input = input.try_get_untracked().flatten().filter(|_| new);
        if let Some(input) = input.filter(|i| i.value() == was) {
            let _ = input.focus();
            input.select();
        }
    });
    match node {
        None => view! { <span class="namebox fadein">"Buffer"</span> }.into_any(),
        // a copy is named in the plan it is shared from
        Some(_) if copy => view! {
            <span class="namebox fadein" title="Named in the plan it is shared from">
                {move || draft.with(|d| d.as_ref().map(|d| d.name.clone()).unwrap_or_default())}
            </span>
        }
        .into_any(),
        Some(node) => view! {
            <textarea
                class="namebox fadein"
                rows="1"
                node_ref=input
                title="Name"
                aria-label="Name"
                placeholder=match node {
                    PlanNode::PlanDelay(_) => "Delay",
                    PlanNode::PlanBuffer(_) => "Buffer",
                    _ => "Name",
                }
                prop:value=move || draft.with(|d| d.as_ref().map(|d| d.name.clone()).unwrap_or_default())
                on:input=move |ev| {
                    // a name is one line, however many it wraps onto
                    let typed = event_target_value(&ev).replace('\n', " ");
                    draft.update(|d| if let Some(d) = d { d.name = typed });
                    fit();
                }
                on:focus=move |_| typed_over.set_value(draft.with_untracked(|d| d.as_ref().map(|d| d.name.clone())))
                on:keydown=move |ev| match ev.key().as_str() {
                    // enter keeps the name in the edit, tab too, and escape puts back the name it
                    // had when the box was entered; each hands the keys back to the edit. Not
                    // while an input method is composing, whose enter takes what it made.
                    "Enter" | "Tab" | "Escape" if !ev.is_composing() => {
                        ev.prevent_default();
                        if ev.key() == "Escape" && let Some(name) = typed_over.get_value() {
                            draft.update(|d| if let Some(d) = d { d.name = name });
                            request_animation_frame(fit);
                        }
                        if let Some(input) = input.get_untracked() {
                            let _ = input.blur();
                        }
                    }
                    _ => {}
                }
            ></textarea>
        }
        .into_any(),
    }
}
// }}}

// Facts {{{
/// Group, days, pinned day, workers and data
#[component]
fn Facts(plan: ShortId, of: Signal<Option<Draft>>) -> impl IntoView {
    let sync = use_sync();
    let lines = move || {
        let Some(d) = of.get() else {
            return Default::default();
        };
        sync.with_tenant_plan(plan, |t, p| {
            let group = match d.parent {
                Parent::Plan => "Top level".to_string(),
                Parent::Node(id) => model::node_name(p, PlanNode::TaskGroup(id)),
            };
            let mut lines = vec![format!("Group: {group}")];
            lines.extend(d.duration.map(|days| match days {
                1 => "Duration: 1 day".to_string(),
                days => format!("Duration: {days} days"),
            }));
            lines.extend(d.pin().map(|pin| {
                let held = match pin.held {
                    Held::Earliest => "Earliest",
                    Held::Latest => "Latest",
                    Held::Fixed => "Fixed",
                };
                // a milestone is one day, with no end to say
                let which = match (d.node, pin.end) {
                    (PlanNode::Milestone(_), _) => "",
                    (_, false) => " start",
                    (_, true) => " end",
                };
                format!("Constraint: {held}{which} {}", format::day(pin.day))
            }));
            let workers: Vec<(Option<Uuid>, String, u8)> = d
                .allocations
                .iter()
                .map(|a| {
                    let person = match a.worker {
                        Worker::User(id) => Some(id),
                        _ => None,
                    };
                    let name = crate::forms::worker_label(t, &a.worker);
                    (person, name, a.hours.get())
                })
                .collect();
            let mut after = Vec::new();
            after.extend(crate::ties::fact(t, plan, d.node));
            let blocks = blocks_said(p, d.node);
            if !blocks.is_empty() {
                after.push(format!("Data: {}", blocks.join(", ")));
            }
            Some((lines, workers, after))
        })
        .unwrap_or_default()
    };
    let text = |lines: Vec<String>| {
        lines
            .into_iter()
            .map(|line| view! { <li>{line}</li> })
            .collect_view()
    };
    view! {
        <ul class="stripfacts">
            {move || {
                let (before, workers, after) = lines();
                let workers = (!workers.is_empty()).then(|| {
                    let last = workers.len() - 1;
                    let names = workers.into_iter().enumerate().map(|(i, (person, name, hours))| {
                        let sep = if i < last { ", " } else { "" };
                        let who = match person {
                            Some(id) => view! { <PersonButton id=id name=name /> }.into_any(),
                            None => view! { <span>{name}</span> }.into_any(),
                        };
                        view! { {who}{format!(" {hours}h{sep}")} }
                    }).collect_view();
                    view! { <li>"Workers: "{names}</li> }
                });
                (text(before), workers, text(after))
            }}
        </ul>
    }
}
// }}}

// hold_next {{{
/// Cycles which end of the draft's item is held to a day, starting from its scheduled days
pub fn hold_next(sync: Sync, plan: ShortId, draft: RwSignal<Option<Draft>>) {
    let today = sync
        .tenant
        .with_untracked(|t| t.as_ref().map(|t| t.today()));
    draft.update(|d| {
        let Some(d) = d else {
            return;
        };
        let span = sync.schedule.with_untracked(|s| {
            let state = s.as_ref().and_then(|(_, s)| s.plans.get(&plan));
            model::span_of(state, d.node)
        });
        let last = |(first, after): (chrono::NaiveDate, chrono::NaiveDate)| {
            (
                first,
                after.pred_opt().map_or(first, |last| last.max(first)),
            )
        };
        if let Some((first, last)) = span.map(last).or(today.map(|day| (day, day))) {
            d.hold_next(first, last);
        }
    });
}
// }}}

// Extras {{{
#[component]
pub fn Extras(plan: ShortId, draft: RwSignal<Option<Draft>>) -> impl IntoView {
    let sync = use_sync();
    // a copy's date constraint is its original's
    let holds = draft.with_untracked(|d| {
        d.as_ref().is_some_and(|d| {
            d.shared_from.is_none()
                && matches!(
                    d.node,
                    PlanNode::Task(_) | PlanNode::TaskGroup(_) | PlanNode::Milestone(_)
                )
        })
    });
    // a milestone only has its last day
    let held = move || draft.with(|d| d.as_ref().and_then(Draft::pin).map(|p| p.end));
    let single = draft.with_untracked(|d| {
        d.as_ref()
            .is_some_and(|d| matches!(d.node, PlanNode::Milestone(_)))
    });
    let held_label = move || match (held(), single) {
        (None, true) => "Not held to a day: hold it to the day it is on",
        (None, false) => "Not held to a day: hold its first day",
        (Some(false), _) => "Its first day is held: hold its last day instead",
        (Some(true), _) => "Held to a day: let it go",
    };
    let hold_next = move || hold_next(sync, plan, draft);
    view! {
        {holds.then(|| view! {
            <button
                type="button"
                class="ctx fadein"
                class:held-start=move || held() == Some(false)
                class:held-end=move || held() == Some(true)
                title=held_label
                aria-label=held_label
                on:click=move |_| hold_next()
            >
                <Icon kind=IconKind::Timer size=20 />
                <KeyBadge key="c" of=&EDIT_KEYS />
            </button>
        })}
    }
}
// }}}

// EditSwitch {{{
/// Replaces the pencil while editing: save, with leave and delete revealed on hover
#[component]
pub fn EditSwitch(
    on_save: Callback<()>,
    on_cancel: Callback<()>,
    #[prop(optional, into)] on_delete: Option<Callback<()>>,
) -> impl IntoView {
    let option = |label: &'static str, class: &'static str, kind: IconKind, on: Callback<()>| {
        let key = match kind {
            IconKind::Tick => "enter",
            IconKind::Bin => "delete",
            _ => "escape",
        };
        view! {
            <button type="button" class=format!("st {class}") title=label aria-label=label on:click=move |_| on.run(())>
                <Icon kind=kind size=if kind == IconKind::Bin { 28 } else { 22 } />
                <KeyBadge key=key of=&EDIT_KEYS />
            </button>
        }
    };
    let switch = NodeRef::<leptos::html::Div>::new();
    let place = RwSignal::new(String::new());
    let count = if on_delete.is_some() { 3 } else { 2 };
    view! {
        <div
            class="statusswitch editswitch fadein"
            node_ref=switch
            style=move || place.get()
            on:pointerenter=move |_| {
                if let Some(el) = switch.get_untracked() {
                    place.set(column_place(&el, count, 0));
                }
            }
        >
            <div class="statuscol">
                {option("Save", "next save", IconKind::Tick, on_save)}
                {option("Cancel", "cancel", IconKind::Close, on_cancel)}
                {on_delete.map(|on_delete| option("Delete", "delete", IconKind::Bin, on_delete))}
            </div>
        </div>
    }
}
// }}}

// column_place {{{
/// Where a switch's column of `count` buttons goes on the screen, the `at`th over the switch,
/// moved a button at a time to stay under the chart's header and above its bottom
fn column_place(el: &web_sys::Element, count: usize, at: usize) -> String {
    const STEP: f64 = 40.0;
    let own = el.get_bounding_client_rect();
    let (top, bottom) = el
        .closest(".main")
        .ok()
        .flatten()
        .map_or((0.0, f64::MAX), |m| {
            let r = m.get_bounding_client_rect();
            (
                r.top() + crate::gantt::layout::HEADER_HEIGHT + 4.0,
                r.bottom() - 4.0,
            )
        });
    let tall = count as f64 * STEP;
    let lowest = ((bottom - tall - own.top()) / STEP).floor();
    let highest = ((top - own.top()) / STEP).ceil();
    // the switch's own spot stays covered where it can, and the header wins over the bottom
    let steps = (-(at as f64))
        .min(lowest)
        .max(highest)
        .clamp(-(count as f64 - 1.0), 0.0);
    let steps = steps.max(highest);
    format!("--fx:{}px;--fy:{}px", own.left(), own.top() + steps * STEP)
}
// }}}

// StatusSwitch {{{
/// Shows the next status, with the others revealed on hover
#[component]
fn StatusSwitch(
    plan: ShortId,
    task: Uuid,
    open: crate::edit_keys::ModeFlag,
    /// Other selected tasks, given the same status
    #[prop(optional)]
    also: Vec<Uuid>,
) -> impl IntoView {
    // with several, none of their statuses is the selection's
    let count = also.len() + 1;
    let several = count > 1;
    let also = StoredValue::new(also);
    let sync = use_sync();
    let status = Memo::new(move |_| {
        sync.with_plan(plan, |p| {
            Some(p.tasks().get(&task)?.persistent_state().status)
        })
        .unwrap_or_default()
    });
    let switch = NodeRef::<leptos::html::Div>::new();
    let place = RwSignal::new(String::new());
    let measure = move || {
        if let Some(el) = switch.get_untracked() {
            let at = position(next(status.get_untracked()));
            place.set(column_place(&el, STATUSES.len(), at));
        }
    };
    Effect::new(move |_| {
        if open.get() {
            measure();
        }
    });
    view! {
        <div
            class="statusswitch"
            class:open=move || open.get()
            node_ref=switch
            on:pointerenter=move |_| measure()
            style=move || place.get()
        >
            <div class="statuscol">
                {several.then(|| view! { <span class="statuscount">{format!("{count} items selected")}</span> })}
                {STATUSES
                    .into_iter()
                    .map(|(to, label, icon, colour)| {
                        let label = match several {
                            true => format!("Set {count} items to {}", label.to_lowercase()),
                            false => label.to_string(),
                        };
                        view! {
                            <button
                                type="button"
                                class="st"
                                class:next=move || to == next(status.get())
                                class:current=move || !several && to == status.get()
                                style=format!("--c:{colour}")
                                title=label.clone()
                                aria-label=label
                                on:click=move |_| {
                                    open.set(false);
                                    set_status(plan, task, to);
                                    for other in also.get_value() {
                                        set_status(plan, other, to);
                                    }
                                }
                            >
                                <Icon kind=icon size=20 />
                                <KeyBadge key=status_key(to) of=&STATUS_KEYS lit=Signal::derive(move || open.get()) />
                                <KeyBadge key="s" of=&SELECTED_KEYS lit=Signal::derive(move || !open.get() && to == next(status.get())) />
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        </div>
    }
}
// }}}

/// The key that gives a task `status` while its statuses are listed
fn status_key(status: Status) -> &'static str {
    match status {
        Status::NotStarted => "n",
        Status::InProgress => "i",
        Status::OnHold => "o",
        Status::Completed => "c",
        Status::Dropped => "d",
    }
}

// toggle_pin {{{
/// Pins a buffer's start to where it is scheduled, or unpins it
pub fn toggle_pin(sync: Sync, plan: ShortId, buffer: Uuid) {
    let set = sync.tenant.with_untracked(|t| {
        let buffer = t
            .as_ref()?
            .plans()
            .get(&plan)?
            .plan_buffers()
            .get(&buffer)?;
        Some(*buffer.set_start_day())
    });
    let scheduled = sync.schedule.with_untracked(|s| {
        let state = s.as_ref().and_then(|(_, s)| s.plans.get(&plan));
        model::span_of(state, PlanNode::PlanBuffer(buffer)).map(|s| s.0)
    });
    let to = match set.flatten() {
        Some(_) => None,
        None => scheduled,
    };
    if set.flatten().is_some() || to.is_some() {
        let patch = PlanBufferPatch {
            id: buffer,
            set_start_day: Some(to),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::PlanBuffer(Crud::Update(patch)));
    }
}
// }}}

// SetStart {{{
#[component]
fn SetStart(plan: ShortId, buffer: Uuid) -> impl IntoView {
    let sync = use_sync();
    // (set start, scheduled start)
    let days = Memo::new(move |_| {
        let scheduled = sync.schedule.with(|s| {
            let state = s.as_ref().and_then(|(_, s)| s.plans.get(&plan));
            model::span_of(state, PlanNode::PlanBuffer(buffer)).map(|s| s.0)
        });
        let set = sync.tenant.with(|t| {
            t.as_ref()?
                .plans()
                .get(&plan)?
                .plan_buffers()
                .get(&buffer)
                .map(|b| *b.set_start_day())
        });
        (set.flatten(), scheduled)
    });
    let pinned = move || days.get().0.is_some();
    let label = move || match pinned() {
        true => "Unpin its start",
        false => "Pin its start where it is",
    };
    let toggle = move || toggle_pin(sync, plan, buffer);
    // on hover it previews the click: an empty pin fills, a full one is struck through
    view! {
        <button type="button" class="ctx swap" title=label aria-label=label on:click=move |_| toggle()>
            <KeyBadge key="s" of=&SELECTED_KEYS />
            {move || {
                let (rest, over) = match pinned() {
                    true => (IconKind::Pinned, IconKind::Unpin),
                    false => (IconKind::Pin, IconKind::Pinned),
                };
                view! {
                    <span class="rest"><Icon kind=rest size=20 /></span>
                    <span class="over"><Icon kind=over size=20 /></span>
                }
            }}
        </button>
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_moves_a_task_on_towards_done() {
        assert_eq!(next(Status::NotStarted), Status::InProgress);
        assert_eq!(next(Status::InProgress), Status::Completed);
        assert_eq!(next(Status::OnHold), Status::InProgress);
        assert_eq!(next(Status::Dropped), Status::NotStarted);
        assert_eq!(next(Status::Completed), Status::Completed);
    }

    #[test]
    fn the_column_lists_statuses_top_down() {
        let order: Vec<Status> = STATUSES.iter().map(|s| s.0).collect();
        assert_eq!(
            order,
            [
                Status::NotStarted,
                Status::InProgress,
                Status::OnHold,
                Status::Completed,
                Status::Dropped
            ]
        );
        assert_eq!(position(Status::OnHold), 2);
    }
}
// }}}
