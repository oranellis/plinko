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
fn takers(t: &Tenant, me: Uuid, admin: bool, from: SharedFrom) -> Vec<(ShortId, String)> {
    let copied = copied_into(t, from);
    let mut plans: Vec<(ShortId, String)> = t
        .plans()
        .iter()
        .filter(|(id, _)| **id != from.plan && !copied.contains(id))
        .filter(|(id, _)| admin || t.member_of(id, &me))
        .map(|(id, p)| (*id, p.name().to_string()))
        .collect();
    plans.sort_by_key(|(_, name)| name.to_lowercase());
    plans
}
// }}}

// ShareButton {{{
/// Puts a copy of the milestone in a plan picked from a list
#[component]
pub fn ShareButton(plan: ShortId, milestone: Uuid) -> impl IntoView {
    let sync = use_sync();
    let open = RwSignal::new(false);
    let from = SharedFrom { plan, milestone };
    let choices = move || {
        let me = sync.me.with(|m| m.as_ref().map(|m| (m.id, m.admin)));
        let Some((me, admin)) = me else {
            return Vec::new();
        };
        sync.tenant
            .with(|t| t.as_ref().map(|t| takers(t, me, admin, from)))
            .unwrap_or_default()
    };
    let share = move |into: ShortId, name: String| {
        open.set(false);
        let new = NewMilestone {
            id: Uuid::new_v4(),
            name: String::new(),
            parent: Parent::Plan,
            shared_from: Some(from),
        };
        sync.plan(into, PlanUpdate::Milestone(Crud::Add(new)));
        sync.notice.set(Some(format!("Shared with {name}")));
    };
    view! {
        <div class="sharemenu">
            <button
                type="button"
                class="ctx"
                class:on=move || open.get()
                title="Share it with another plan"
                aria-label="Share it with another plan"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <Icon kind=IconKind::Export size=20 />
            </button>
            <Show when=move || open.get()>
                <div class="menu-backdrop" on:click=move |_| open.set(false)></div>
                <div class="sharepop popover">
                    <p class="small">"Share with"</p>
                    <ul>
                        {move || {
                            let plans = choices();
                            if plans.is_empty() {
                                return view! { <li class="none">"No other plan you can change"</li> }.into_any();
                            }
                            plans.into_iter().map(|(id, name)| {
                                let label = name.clone();
                                view! { <li><button type="button" on:click=move |_| share(id, name.clone())>{label}</button></li> }
                            }).collect_view().into_any()
                        }}
                    </ul>
                </div>
            </Show>
        </div>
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
