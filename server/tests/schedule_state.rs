// modules {{{
use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate};
use plinko::{
    availability::workload::Workload,
    common::{
        crud::Crud,
        dates::{DateRange, TimeConstraint},
        short_id::ShortId,
    },
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType},
    },
    planner::items::{
        milestone::{MilestonePatch, NewMilestone},
        parent::Parent,
        task::{Assignee, VolatileState},
    },
    planner::{
        plan::{NewPlan, Plan},
        plan_update::PlanUpdate,
    },
    scheduler::state::{PlanVolatileState, TenantVolatileState},
};
use uuid::Uuid;
// }}}

// helpers {{{
fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn hours(h: u8) -> Workload {
    Workload::new_const(h)
}

fn task_state(assignments: &[(Assignee, &[(NaiveDate, u8)])]) -> VolatileState {
    let assignments = assignments
        .iter()
        .map(|(who, days)| {
            let days: BTreeMap<_, _> = days.iter().map(|&(day, h)| (day, hours(h))).collect();
            (*who, days)
        })
        .collect();
    VolatileState {
        date_range: DateRange::new(d(2024, 1, 1), d(2024, 1, 5)).unwrap(),
        assignments,
        workers: HashMap::new(),
    }
}
// }}}

// user_schedules_are_derived_from_assignments_across_plans {{{
#[test]
fn user_schedules_are_derived_from_assignments_across_plans() {
    let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());
    let (plan_a, plan_b) = (ShortId::new(), ShortId::new());
    let (task_a, task_b) = (Uuid::new_v4(), Uuid::new_v4());
    let monday = d(2024, 1, 1);

    let mut in_a = PlanVolatileState::default();
    in_a.tasks.insert(
        task_a,
        task_state(&[
            (Assignee::User(alice), &[(monday, 4), (d(2024, 1, 2), 4)]),
            (Assignee::Placeholder, &[(monday, 8)]),
        ]),
    );
    let mut in_b = PlanVolatileState::default();
    in_b.tasks.insert(
        task_b,
        task_state(&[
            (Assignee::User(alice), &[(monday, 3)]),
            (Assignee::User(bob), &[(monday, 8)]),
        ]),
    );
    let plans = HashMap::from([(plan_a, in_a), (plan_b, in_b)]);
    let state = TenantVolatileState::from_plans(plans);

    let alice_schedule = &state.users[&alice];
    assert_eq!(alice_schedule.booked_on(monday), 7);
    assert_eq!(alice_schedule.booked_on(d(2024, 1, 2)), 4);
    assert_eq!(alice_schedule.booked_on(d(2024, 1, 3)), 0);
    assert_eq!(alice_schedule.assignments[&monday].len(), 2);
    assert_eq!(state.users[&bob].booked_on(monday), 8);
    assert_eq!(state.users.len(), 2, "placeholders have no schedule");
}
// }}}

// update {{{
fn update(actor: Uuid, update_type: TenantUpdateType) -> TenantUpdate {
    TenantUpdate {
        via: plinko::multitenancy::tenant_update::Via::default(),
        time: DateTime::from_timestamp(978307200, 0).unwrap(),
        actor,
        update_type,
    }
}
// }}}

// a_successful_update_clears_the_stored_schedule {{{
#[test]
fn a_successful_update_clears_the_stored_schedule() {
    let mut tenant = Tenant::new(ShortId::new(), "Tenant".to_string(), d(2024, 1, 1));
    let root = *tenant.users().keys().next().unwrap();
    tenant.store_schedule(TenantVolatileState::default());
    assert!(tenant.schedule().is_some());

    let remove = TenantUpdateType::Plan(PlanTenantUpdate::Remove(ShortId::new()));
    assert!(tenant.apply_update(update(root, remove)).is_err());
    assert!(
        tenant.schedule().is_some(),
        "a failed update changes nothing"
    );

    let new = NewPlan {
        public: false,
        id: ShortId::new(),
        name: "Plan".to_string(),
    };
    let add = TenantUpdateType::Plan(PlanTenantUpdate::Add(new));
    tenant.apply_update(update(root, add)).unwrap();
    assert!(tenant.schedule().is_none());
}
// }}}

// milestones_have_a_time_constraint {{{
#[test]
fn milestones_have_a_time_constraint() {
    let mut plan = Plan::from(NewPlan {
        public: false,
        id: ShortId::new(),
        name: "Plan".to_string(),
    });
    let id = Uuid::new_v4();
    let new = NewMilestone {
        shared_from: None,
        id,
        name: "Launch".to_string(),
        parent: Parent::Plan,
    };
    plan.apply_update(PlanUpdate::Milestone(Crud::Add(new)))
        .unwrap();
    assert_eq!(
        plan.milestones()[&id].time_constraint(),
        TimeConstraint::None
    );

    let patch = MilestonePatch {
        id,
        time_constraint: Some(TimeConstraint::Fixed(d(2024, 3, 1))),
        ..Default::default()
    };
    plan.apply_update(PlanUpdate::Milestone(Crud::Update(patch)))
        .unwrap();
    let constraint = plan.milestones()[&id].time_constraint();
    assert_eq!(constraint, TimeConstraint::Fixed(d(2024, 3, 1)));
}
// }}}
