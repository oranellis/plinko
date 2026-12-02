//! Milestones shared into other plans: the button that shares one, and what an item's card says
//! about it

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::tenant::Tenant,
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{NewMilestone, SharedFrom},
            parent::Parent,
        },
        plan_update::PlanUpdate,
    },
};
use uuid::Uuid;

use crate::{
    icons::{Icon, IconKind},
    nav::{PlanTab, Route, Viewed, navigate},
    plans::Card,
    ui::Modal,
    ui::use_sync,
};
// }}}

// helpers {{{
fn plan_name(t: &Tenant, plan: ShortId) -> Option<String> {
    t.plans().get(&plan).map(|p| p.name().to_string())
}

/// The plans, among those seen, a milestone has a copy in
fn copied_into(t: &Tenant, from: SharedFrom) -> Vec<ShortId> {
    let mut plans: Vec<ShortId> = t
        .plans()
        .iter()
        .filter(|(_, p)| {
            p.milestones()
                .values()
                .any(|m| m.shared_from() == Some(from))
        })
        .map(|(id, _)| *id)
        .collect();
    plans.sort();
    plans
}

pub fn shared_from(t: &Tenant, plan: ShortId, node: PlanNode) -> Option<SharedFrom> {
    let PlanNode::Milestone(id) = node else {
        return None;
    };
    t.plans().get(&plan)?.milestones().get(&id)?.shared_from()
}

/// What an item's card says of it being shared, if it is
pub fn note(t: &Tenant, plan: ShortId, node: PlanNode) -> Option<String> {
    let PlanNode::Milestone(id) = node else {
        return None;
    };
    if let Some(from) = shared_from(t, plan, node) {
        let name = plan_name(t, from.plan).unwrap_or_else(|| "another plan".to_string());
        return Some(format!(
            "Shared from {name}, which sets its name and date constraint"
        ));
    }
    let into = copied_into(
        t,
        SharedFrom {
            plan,
            milestone: id,
        },
    );
    let names: Vec<String> = into.iter().filter_map(|p| plan_name(t, *p)).collect();
    (!names.is_empty()).then(|| format!("Shared with {}", names.join(", ")))
}

/// The plans someone may put a copy of the milestone in: those they can change, other than its
/// own, that have none yet
fn takers(t: &Tenant, me: Uuid, admin: bool, from: SharedFrom) -> Vec<ShortId> {
    let copied = copied_into(t, from);
    t.plans()
        .keys()
        .filter(|id| **id != from.plan && !copied.contains(id))
        .filter(|id| admin || t.member_of(id, &me))
        .copied()
        .collect()
}
// }}}

// ShareButton {{{
/// Opens a window of plan cards to put a copy of the milestone in
#[component]
pub fn ShareButton(plan: ShortId, milestone: Uuid) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <button
            type="button"
            class="ctx"
            class:on=move || open.get()
            title="Share it with another plan"
            aria-label="Share it with another plan"
            on:click=move |_| open.set(true)
        >
            <Icon kind=IconKind::Export size=20 />
        </button>
        // out of the card, whose styles and layer would hold it
        <Show when=move || open.get()>
            <leptos::portal::Portal>
                <ShareWindow from=SharedFrom { plan, milestone } on_close=Callback::new(move |()| open.set(false)) />
            </leptos::portal::Portal>
        </Show>
    }
}
// }}}

// ShareWindow {{{
/// The plans it can be shared with, as the plans' own cards, narrowed by what is typed
#[component]
fn ShareWindow(from: SharedFrom, on_close: Callback<()>) -> impl IntoView {
    let sync = use_sync();
    let cards = crate::plans::use_cards();
    let typed = RwSignal::new(String::new());
    let search = NodeRef::<leptos::html::Input>::new();
    let open = Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| (m.id, m.admin)));
        let Some((me, admin)) = me else {
            return Vec::new();
        };
        sync.tenant
            .with(|t| t.as_ref().map(|t| takers(t, me, admin, from)))
            .unwrap_or_default()
    });
    let pick = move |favourite: bool| {
        Memo::new(move |_| {
            let kept: Vec<Card> = cards.with(|c| {
                open.with(|open| {
                    c.iter()
                        .filter(|c| c.favourite == favourite && open.contains(&c.id))
                        .cloned()
                        .collect()
                })
            });
            typed.with(|t| crate::fuzzy::ranked(t, &kept, |c| &c.name))
        })
    };
    let (favourites, others) = (pick(true), pick(false));
    let share = move |card: &Card| {
        let new = NewMilestone {
            id: Uuid::new_v4(),
            name: String::new(),
            parent: Parent::Plan,
            shared_from: Some(from),
        };
        sync.plan(card.id, PlanUpdate::Milestone(Crud::Add(new)));
        sync.notice.set(Some(format!("Shared with {}", card.name)));
        on_close.run(());
    };
    let list = move |cards: Memo<Vec<Card>>| {
        view! {
            <ul class="cards">
                <For each=move || cards.get() key=|c| crate::ui::hashed(c) children=move |card| {
                    let body = crate::plans::card_body(&card);
                    view! {
                        <li>
                            <button type="button" class="card" on:click=move |_| share(&card)>{body}</button>
                        </li>
                    }
                } />
            </ul>
        }
    };
    crate::ui::arrows_between(".sharewin button.card");
    crate::ui::focus_when_drawn(search);
    let first_card = move || {
        use wasm_bindgen::JsCast;
        document()
            .query_selector(".sharewin button.card")
            .ok()
            .flatten()
            .and_then(|a| a.dyn_into::<web_sys::HtmlElement>().ok())
    };
    let none = move || favourites.with(Vec::is_empty) && others.with(Vec::is_empty);
    view! {
        <Modal title="Share with a plan" on_close=on_close wide=true>
            <div class="sharewin">
                <input
                    type="text"
                    class="search"
                    placeholder="Find a plan…"
                    node_ref=search
                    prop:value=move || typed.get()
                    on:input=move |ev| typed.set(event_target_value(&ev))
                    on:keydown=move |ev| match ev.key().as_str() {
                        "ArrowDown" => {
                            ev.prevent_default();
                            if let Some(card) = first_card() {
                                let _ = card.focus();
                            }
                        }
                        "Enter" => {
                            ev.prevent_default();
                            if let Some(card) = first_card() {
                                card.click();
                            }
                        }
                        _ => {}
                    }
                />
                <Show when=move || favourites.with(|f| !f.is_empty())>
                    <h2 class="section">"Favourites"</h2>
                    {list(favourites)}
                    <h2 class="section">"Other Plans"</h2>
                </Show>
                {list(others)}
                <Show when=none>
                    <p class="small">"No other plan you can change takes it."</p>
                </Show>
            </div>
        </Modal>
    }
}
// }}}

// OriginalButton {{{
/// Opens the plan a copy is shared from, on the milestone
#[component]
pub fn OriginalButton(from: SharedFrom) -> impl IntoView {
    let sync = use_sync();
    let name = move || {
        sync.tenant
            .with(|t| t.as_ref().and_then(|t| plan_name(t, from.plan)))
    };
    let title = move || match name() {
        Some(name) => format!("Open it in {name}, where it is shared from"),
        None => "Shared from a plan you cannot see".to_string(),
    };
    view! {
        <button
            type="button"
            class="ctx"
            title=title
            aria-label=title
            disabled=move || name().is_none()
            on:click=move |_| navigate(Route::Plan(Viewed::One(from.plan), PlanTab::Gantt, Some(from.milestone)))
        >
            <Icon kind=IconKind::Link size=20 />
        </button>
    }
}
// }}}
