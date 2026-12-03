//! A milestone tied to an event of a spec's lifecycle: what its panel says of the tie, and the
//! section of its data window that sets it.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::tenant::Tenant,
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{MilestonePatch, Tie},
        },
        plan_update::PlanUpdate,
    },
};
use uuid::Uuid;

use crate::{
    format,
    nav::{Route, SpecTab},
    ui::{Choice, Picker, use_sync},
};
// }}}

/// The tie of a milestone, or of the original of a copy
pub fn tie_of(t: &Tenant, plan: ShortId, node: PlanNode) -> Option<Tie> {
    let PlanNode::Milestone(id) = node else {
        return None;
    };
    t.plans().get(&plan)?.milestones().get(&id)?.tie().cloned()
}

/// What the panel says of the tie: the spec and event with how it stands, or only the event's
/// name where the spec is not seen
pub fn said(t: &Tenant, tie: &Tie) -> String {
    let Some(spec) = t.specs().get(&tie.spec) else {
        return tie.name.clone();
    };
    let Some(event) = spec.event(tie.event) else {
        return format!("{} › a deleted event", spec.name());
    };
    let stands = match event.completed() {
        Some(c) => format!("completed {}", format::day(c.day)),
        None => "open, so the milestone waits for it".to_string(),
    };
    format!("{} › {}, {stands}", spec.name(), event.name())
}

/// The line of the item's facts
pub fn fact(t: &Tenant, plan: ShortId, node: PlanNode) -> Option<String> {
    let tie = tie_of(t, plan, node)?;
    Some(format!("Spec Timeline Link: {}", said(t, &tie)))
}

// TieSection {{{
/// Ties the milestone to an event of a spec it sees, or unties it
#[component]
pub fn TieSection(plan: ShortId, milestone: Uuid) -> impl IntoView {
    let sync = use_sync();
    let node = PlanNode::Milestone(milestone);
    let tie = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().and_then(|t| tie_of(t, plan, node)))
    });
    let copy = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                t.as_ref()
                    .and_then(|t| crate::shared::shared_from(t, plan, node))
            })
            .is_some()
    });
    let choices = Memo::new(move |_| {
        let mut all = vec![Choice::new(String::new(), "None".to_string(), "")];
        sync.tenant.with(|t| {
            let Some(t) = t.as_ref() else {
                return;
            };
            let mut specs: Vec<_> = t.specs().values().collect();
            specs.sort_by(|a, b| a.name().cmp(b.name()));
            for spec in specs {
                for event in spec.events() {
                    let label = format!("{} › {}", spec.name(), event.name());
                    let value = format!("{}:{}", spec.id(), event.id());
                    all.push(Choice::new(value, label, ""));
                }
            }
        });
        all
    });
    let value = Signal::derive(move || {
        tie.with(|t| {
            t.as_ref()
                .map(|t| format!("{}:{}", t.spec, t.event))
                .unwrap_or_default()
        })
    });
    let choose = move |v: String| {
        let chosen = v.split_once(':').and_then(|(spec, event)| {
            Some(Tie {
                spec: ShortId::from_str_checked(spec).ok()?,
                event: event.parse().ok()?,
                name: String::new(),
            })
        });
        let patch = MilestonePatch {
            id: milestone,
            tie: Some(chosen),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::Milestone(Crud::Update(patch)));
    };
    let link = move || {
        let tie = tie.get()?;
        let seen = sync.tenant.with(|t| {
            t.as_ref()
                .is_some_and(|t| t.specs().contains_key(&tie.spec))
        });
        seen.then(|| Route::Spec(tie.spec, SpecTab::Timeline, Some(tie.event)).path())
    };
    let said = move || {
        let tie = tie.get()?;
        sync.tenant.with(|t| t.as_ref().map(|t| said(t, &tie)))
    };
    view! {
        <section class="block tiesection">
            <header><span class="blocktitle">"Spec Timeline Link"</span></header>
            <p class="small">
                "Tied to an event of a spec's lifecycle, the milestone is reached only once the event is "
                "completed, and comes no earlier than the milestones of the events before it."
            </p>
            <Show when=move || !copy.get() fallback=|| view! { <p class="small">"A copy is tied through its original."</p> }>
                <Picker value=value choices=choices on_change=Callback::new(choose) placeholder="None" />
            </Show>
            {move || said().map(|s| match link() {
                Some(href) => view! { <p><a href=href>{s}</a></p> }.into_any(),
                None => view! { <p>{s}</p> }.into_any(),
            })}
        </section>
    }
}
// }}}
