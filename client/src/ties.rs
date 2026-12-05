//! Milestones tied to an event of a spec's lifecycle: what a milestone's panel says of its tie,
//! and the section of the event's page that ties milestones to it, as the tie is made from the
//! event. The milestone's data window lists it, with the requirements that list the milestone.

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
    nav::{PlanTab, Route, Viewed},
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

// EventMilestones {{{
/// The milestones tied to an event, each opening its plan, and with the rights a picker of the
/// milestones of the plans you see to tie another, which takes it from any event it was tied to
#[component]
pub fn EventMilestones(
    spec: ShortId,
    event: Uuid,
    #[prop(into)] editable: Signal<bool>,
) -> impl IntoView {
    let sync = use_sync();
    let tied = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                Some(
                    t.tied_to(spec, event)
                        .into_iter()
                        .filter_map(|(plan, id)| {
                            let p = t.plans().get(&plan)?;
                            let name = p.milestones().get(&id)?.name().to_string();
                            Some((plan, id, format!("{} › {name}", p.name())))
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default()
    });
    // the milestones that can be tied: originals, not tied here already
    let choices = Memo::new(move |_| {
        let mut all = Vec::new();
        sync.tenant.with(|t| {
            let Some(t) = t.as_ref() else {
                return;
            };
            for (plan, p) in t.plans() {
                for (id, m) in p.milestones() {
                    if m.shared_from().is_some() {
                        continue;
                    }
                    let elsewhere = match m.tie() {
                        Some(tie) if tie.spec == spec && tie.event == event => continue,
                        Some(tie) => format!(", now tied to {}", said(t, tie)),
                        None => String::new(),
                    };
                    let label = format!("{} › {}{elsewhere}", p.name(), m.name());
                    all.push(Choice::new(format!("{plan}:{id}"), label, ""));
                }
            }
        });
        all.sort_by(|a, b| a.label.cmp(&b.label));
        all
    });
    let tie = move |plan: ShortId, milestone: Uuid, to: Option<Tie>| {
        let patch = MilestonePatch {
            id: milestone,
            tie: Some(to),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::Milestone(Crud::Update(patch)));
    };
    let add = move |v: String| {
        let Some((plan, id)) = v.split_once(':').and_then(|(plan, id)| {
            Some((
                ShortId::from_str_checked(plan).ok()?,
                id.parse::<Uuid>().ok()?,
            ))
        }) else {
            return;
        };
        let to = Tie {
            spec,
            event,
            name: String::new(),
        };
        tie(plan, id, Some(to));
    };
    view! {
        <section class="eventmilestones">
            <h2>"Plan Milestones"</h2>
            <p class="small">
                "A milestone tied to this event is reached only once the event is completed, and "
                "comes no earlier than the milestones of the events before it."
            </p>
            <ul class="tiedlist">
                <For each=move || tied.get() key=|t| t.clone() children=move |(plan, id, name)| {
                    let href = Route::Plan(Viewed::One(plan), PlanTab::Gantt, Some(id)).path();
                    view! {
                        <li>
                            <a href=href>{name}</a>
                            <Show when=move || editable.get()>
                                <button type="button" class="plain untie" title="Untie it" aria-label="Untie it" on:click=move |_| tie(plan, id, None)>"✕"</button>
                            </Show>
                        </li>
                    }
                } />
                <Show when=move || tied.with(Vec::is_empty)>
                    <li class="small">"None tied"</li>
                </Show>
            </ul>
            <Show when=move || editable.get()>
                <Picker
                    value=Signal::stored(String::new())
                    choices=choices
                    on_change=Callback::new(add)
                    placeholder="Tie a milestone…"
                />
            </Show>
        </section>
    }
}
// }}}
