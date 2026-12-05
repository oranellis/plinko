// modules {{{
use chrono::{DateTime, NaiveDate};
use plinko::{
    common::{crud::Crud, dates::TimeConstraint, short_id::ShortId},
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType},
        user::{NewTenantLoginUser, Role},
    },
    planner::items::{
        dependency::PlanNode,
        milestone::{DerivedStatus, MilestonePatch, NewMilestone, SharedFrom},
        parent::Parent,
        task::{Allocation, Assignee, NewTask, PersistentState, Status, TaskPatch, Worker},
    },
    planner::resources::target::NewTarget,
    planner::{
        plan::{NewPlan, PlanSchedulerDataPatch},
        plan_update::PlanUpdate,
    },
    scheduler::{Hints, expand, solve, state::TenantVolatileState},
};
use uuid::Uuid;
// }}}

// helpers {{{
fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

// Plans {{{
struct Plans {
    tenant: Tenant,
    root: Uuid,
    shared: Uuid,
}

impl Plans {
    fn new() -> Self {
        let tenant = Tenant::new(ShortId::new(), "Tenant".to_string(), day(2023, 12, 31));
        let root = *tenant.users().keys().next().unwrap();
        let mut plans = Self {
            tenant,
            root,
            shared: Uuid::new_v4(),
        };
        let new = NewTenantLoginUser {
            id: plans.shared,
            name: "Shared".to_string(),
            email: "shared@example.com".to_string(),
            role: Role::Member,
        };
        plans.apply(TenantUpdateType::User(Crud::Add(new)));
        plans
    }

    fn apply(&mut self, update_type: TenantUpdateType) {
        let update = TenantUpdate {
            via: plinko::multitenancy::tenant_update::Via::default(),
            time: DateTime::from_timestamp(978307200, 0).unwrap(),
            actor: self.root,
            update_type,
        };
        self.tenant.apply_update(update).unwrap();
    }

    fn update(&mut self, plan: ShortId, update: PlanUpdate) {
        let update = PlanTenantUpdate::Update(plan, Box::new(update));
        self.apply(TenantUpdateType::Plan(update));
    }

    fn try_update(&mut self, plan: ShortId, update: PlanUpdate) -> bool {
        let update = TenantUpdate {
            via: plinko::multitenancy::tenant_update::Via::default(),
            time: DateTime::from_timestamp(978307200, 0).unwrap(),
            actor: self.root,
            update_type: TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update))),
        };
        self.tenant.apply_update(update).is_ok()
    }

    /// A copy in `into` of a milestone in `from`
    fn share(&mut self, from: ShortId, milestone: PlanNode, into: ShortId) -> PlanNode {
        let id = Uuid::new_v4();
        let new = NewMilestone {
            id,
            name: String::new(),
            parent: Parent::Plan,
            shared_from: Some(SharedFrom {
                plan: from,
                milestone: milestone.id(),
            }),
        };
        self.update(into, PlanUpdate::Milestone(Crud::Add(new)));
        PlanNode::Milestone(id)
    }

    fn wait(&mut self, plan: ShortId, milestone: PlanNode, after: &[PlanNode]) -> bool {
        let patch = MilestonePatch {
            id: milestone.id(),
            dependencies: Some(after.to_vec()),
            ..Default::default()
        };
        self.try_update(plan, PlanUpdate::Milestone(Crud::Update(patch)))
    }

    /// A plan with no tasks
    fn empty(&mut self) -> ShortId {
        let plan = ShortId::new();
        let new = NewPlan {
            public: false,
            id: plan,
            name: "Plan".to_string(),
        };
        self.apply(TenantUpdateType::Plan(PlanTenantUpdate::Add(new)));
        self.update(plan, PlanUpdate::join(self.shared));
        plan
    }

    /// A new person in the tenant and the plan
    fn person(&mut self, plan: ShortId) -> Uuid {
        let id = Uuid::new_v4();
        let new = NewTenantLoginUser {
            id,
            name: "Person".to_string(),
            email: format!("{id}@example.com"),
            role: Role::Member,
        };
        self.apply(TenantUpdateType::User(Crud::Add(new)));
        self.update(plan, PlanUpdate::join(id));
        id
    }

    /// A tag of the tenant's held by the people
    fn tag(&mut self, holders: &[Uuid]) -> Uuid {
        let id = Uuid::new_v4();
        let new = plinko::planner::resources::tag::NewTag {
            id,
            name: "Tag".to_string(),
        };
        self.apply(TenantUpdateType::Tag(Crud::Add(new)));
        for user in holders {
            let patch = plinko::multitenancy::user::TenantLoginUserPatch {
                id: *user,
                tags: Some([id].into()),
                ..Default::default()
            };
            self.apply(TenantUpdateType::User(Crud::Update(patch)));
        }
        id
    }

    /// A task of `days` days for the shared person, after the tasks and milestones in `after`
    fn task(&mut self, plan: ShortId, days: u32, after: &[PlanNode]) -> Uuid {
        let shared = Worker::User(self.shared);
        self.task_for(plan, days, shared, after)
    }

    fn task_for(&mut self, plan: ShortId, days: u32, worker: Worker, after: &[PlanNode]) -> Uuid {
        let task = Uuid::new_v4();
        let new = NewTask {
            id: task,
            name: "Task".to_string(),
            parent: Parent::Plan,
        };
        self.update(plan, PlanUpdate::Task(Crud::Add(new)));
        let after: Vec<PlanNode> = after.to_vec();
        let who = vec![Allocation::new(worker, 8)];
        self.patch(plan, task, |p| {
            p.duration = Some(days);
            p.dependencies = Some(after);
            p.allocations = Some(who);
        });
        task
    }

    fn patch(&mut self, plan: ShortId, task: Uuid, change: impl FnOnce(&mut TaskPatch)) {
        let mut patch = TaskPatch {
            id: task,
            ..Default::default()
        };
        change(&mut patch);
        self.update(plan, PlanUpdate::Task(Crud::Update(patch)));
    }

    fn milestone(&mut self, plan: ShortId, after: PlanNode) -> PlanNode {
        let id = Uuid::new_v4();
        let new = NewMilestone {
            shared_from: None,
            id,
            name: "Milestone".to_string(),
            parent: Parent::Plan,
        };
        self.update(plan, PlanUpdate::Milestone(Crud::Add(new)));
        let patch = MilestonePatch {
            id,
            dependencies: Some(vec![after]),
            ..Default::default()
        };
        self.update(plan, PlanUpdate::Milestone(Crud::Update(patch)));
        PlanNode::Milestone(id)
    }

    fn target(&mut self, plan: ShortId, node: PlanNode) {
        let new = NewTarget {
            id: Uuid::new_v4(),
            node,
            priority: 0,
        };
        self.update(plan, PlanUpdate::Target(Crud::Add(new)));
    }

    fn priority(&mut self, plan: ShortId, priority: i32) {
        let patch = PlanSchedulerDataPatch {
            priority: Some(priority),
            ..Default::default()
        };
        self.update(plan, PlanUpdate::SchedulerData(patch));
    }

    /// A plan with one task of `days` days for the shared person
    fn plan(&mut self, days: u32) -> (ShortId, Uuid) {
        let plan = self.empty();
        (plan, self.task(plan, days, &[]))
    }

    fn solve(&mut self) -> TenantVolatileState {
        solve(&mut self.tenant, &Hints::default()).state
    }
}
// }}}

/// The first day of the task
fn first_day(state: &TenantVolatileState, plan: ShortId, task: Uuid) -> NaiveDate {
    state.plans[&plan].tasks[&task].date_range.start()
}
// }}}

// repair_puts_the_short_plan_first_to_cut_the_worst_delay {{{
#[test]
fn repair_puts_the_short_plan_first_to_cut_the_worst_delay() {
    let mut plans = Plans::new();
    let (short, short_task) = plans.plan(1);
    let (long, long_task) = plans.plan(3);
    let state = plans.solve();
    // the long plan goes first by the usual order, leaving the short one three days late, so
    // repair swaps them to make the long one one day late instead
    assert_eq!(first_day(&state, short, short_task), day(2024, 1, 1));
    assert_eq!(first_day(&state, long, long_task), day(2024, 1, 2));
    assert_eq!(state.users[&plans.shared].booked_on(day(2024, 1, 4)), 8);
}
// }}}

// equal_ends_go_by_id {{{
#[test]
fn equal_ends_go_by_id() {
    let mut plans = Plans::new();
    let ids = [plans.plan(1), plans.plan(1)];
    let state = plans.solve();
    let (low, high) = if ids[0].0 < ids[1].0 {
        (ids[0], ids[1])
    } else {
        (ids[1], ids[0])
    };
    assert_eq!(first_day(&state, low.0, low.1), day(2024, 1, 1));
    assert_eq!(first_day(&state, high.0, high.1), day(2024, 1, 2));
}
// }}}

// forecasts_are_compared_with_the_plan_on_its_own {{{
#[test]
fn forecasts_are_compared_with_the_plan_on_its_own() {
    let mut plans = Plans::new();
    let (short, _) = plans.plan(1);
    let (long, _) = plans.plan(3);
    let state = plans.solve();
    let delay = |plan| state.plans[&plan].plan_end.unwrap().delay();
    assert_eq!(delay(short), 0);
    // it waits for the short plan's day
    assert_eq!(delay(long), 1);
    assert_eq!(
        state.plans[&long].plan_end.unwrap().baseline,
        day(2024, 1, 3)
    );
}
// }}}

// chain {{{
/// A plan of one task for each of the given days, one after the other, with a target at the end
fn chain(plans: &mut Plans, days: &[u32]) -> (ShortId, Vec<Uuid>) {
    let plan = plans.empty();
    let mut tasks: Vec<Uuid> = Vec::new();
    for d in days {
        let after: Vec<PlanNode> = tasks
            .last()
            .map(|t| PlanNode::Task(*t))
            .into_iter()
            .collect();
        tasks.push(plans.task(plan, *d, &after));
    }
    let last = PlanNode::Task(*tasks.last().unwrap());
    let end = plans.milestone(plan, last);
    plans.target(plan, end);
    (plan, tasks)
}
// }}}

// plan_priority_decides_who_gets_contended_hours {{{
#[test]
fn plan_priority_decides_who_gets_contended_hours() {
    for favoured in [0, 1] {
        let mut plans = Plans::new();
        let made = [chain(&mut plans, &[1, 1]), chain(&mut plans, &[1, 1])];
        plans.priority(made[favoured].0, 5);
        let state = plans.solve();
        let first = |i: usize| first_day(&state, made[i].0, made[i].1[0]);
        assert_eq!(first(favoured), day(2024, 1, 1));
        assert_eq!(first(1 - favoured), day(2024, 1, 3));
        let plan = &state.plans[&made[1 - favoured].0];
        assert_eq!(plan.plan_end.unwrap().delay(), 2);
        assert_eq!(plan.targets.values().next().unwrap().delay(), 2);
    }
}
// }}}

// target_priority_counts_beside_plan_priority {{{
#[test]
fn target_priority_counts_beside_plan_priority() {
    let mut plans = Plans::new();
    let made = [chain(&mut plans, &[1]), chain(&mut plans, &[1])];
    let plan = made[1].0;
    let target = *plans.tenant.plans()[&plan].targets().keys().next().unwrap();
    let patch = plinko::planner::resources::target::TargetPatch {
        id: target,
        priority: Some(3),
        ..Default::default()
    };
    plans.update(plan, PlanUpdate::Target(Crud::Update(patch)));
    plans.priority(made[0].0, 2);
    let state = plans.solve();
    // 3 beats 2 whichever plan is first by the usual order
    assert_eq!(first_day(&state, plan, made[1].1[0]), day(2024, 1, 1));
}
// }}}

// work_off_the_target_chain_waits_for_every_chain {{{
#[test]
fn work_off_the_target_chain_waits_for_every_chain() {
    let mut plans = Plans::new();
    let (long, _) = chain(&mut plans, &[3]);
    let rest = plans.task(long, 1, &[]);
    let (short, short_chain) = chain(&mut plans, &[1]);
    let state = plans.solve();
    // the loose task goes after both target chains, the short one having been moved first
    assert_eq!(first_day(&state, short, short_chain[0]), day(2024, 1, 1));
    assert_eq!(first_day(&state, long, rest), day(2024, 1, 5));
}
// }}}

// chains_to_close_hard_dates_go_before_target_chains {{{
#[test]
fn chains_to_close_hard_dates_go_before_target_chains() {
    let mut plans = Plans::new();
    let (hard_plan, hard) = plans.plan(1);
    plans.patch(hard_plan, hard, |p| {
        p.time_constraint = Some(TimeConstraint::Fixed(day(2024, 1, 3)).into());
    });
    let (long, long_chain) = chain(&mut plans, &[3]);
    let state = plans.solve();
    assert_eq!(first_day(&state, hard_plan, hard), day(2024, 1, 3));
    assert!(state.plans[&hard_plan].constraint_violations.is_empty());
    // a three day run cannot straddle the day taken, so it starts after it
    assert_eq!(first_day(&state, long, long_chain[0]), day(2024, 1, 4));
}
// }}}

// work_in_progress_in_any_plan_claims_hours_first {{{
#[test]
fn work_in_progress_in_any_plan_claims_hours_first() {
    let mut plans = Plans::new();
    let (first, first_chain) = chain(&mut plans, &[4]);
    let (active, active_task) = plans.plan(3);
    let state = PersistentState {
        status: Status::InProgress,
        actual_start_date: Some(day(2024, 1, 1)),
        actual_end_date: None,
    };
    plans.patch(active, active_task, |p| p.persistent_state = Some(state));
    let state = plans.solve();
    assert_eq!(first_day(&state, active, active_task), day(2024, 1, 1));
    assert_eq!(first_day(&state, first, first_chain[0]), day(2024, 1, 4));
}
// }}}

// Random {{{
/// A small random generator, so the same plans come out every run
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}
// }}}

// random_plans_never_overbook_a_person_or_start_before_their_dependencies {{{
#[test]
fn random_plans_never_overbook_a_person_or_start_before_their_dependencies() {
    let mut random = Random(12345);
    for _ in 0..40 {
        let mut plans = Plans::new();
        let mut made: Vec<(ShortId, Uuid, Vec<Uuid>, Option<NaiveDate>)> = Vec::new();
        for _ in 0..=random.below(3) {
            let plan = plans.empty();
            let mut tasks: Vec<Uuid> = Vec::new();
            for _ in 0..(2 + random.below(6)) {
                let after: Vec<Uuid> = tasks
                    .iter()
                    .filter(|_| random.below(3) == 0)
                    .copied()
                    .collect();
                let nodes: Vec<PlanNode> = after.iter().map(|t| PlanNode::Task(*t)).collect();
                let task = plans.task(plan, 1 + random.below(3) as u32, &nodes);
                let fixed =
                    (random.below(4) == 0).then(|| day(2024, 1, 1 + random.below(10) as u32));
                if let Some(date) = fixed {
                    plans.patch(plan, task, |p| {
                        p.time_constraint = Some(TimeConstraint::Fixed(date).into())
                    });
                }
                made.push((plan, task, after, fixed));
                tasks.push(task);
            }
            if random.below(2) == 0 {
                let end = plans.milestone(plan, PlanNode::Task(*tasks.last().unwrap()));
                plans.target(plan, end);
            }
        }
        let solved = solve(&mut plans.tenant, &Hints::default());
        // what was decided gives the same schedule back without searching
        let expanded = expand(&mut plans.tenant, &solved.solution);
        assert_eq!(expanded.state, solved.state);
        assert_eq!(expanded.solution, solved.solution);
        let state = solved.state;
        for schedule in state.users.values() {
            for day in schedule.assignments.keys() {
                assert!(schedule.booked_on(*day) <= 8, "overbooked on {day}");
            }
        }
        for (plan, task, after, fixed) in &made {
            let placed = &state.plans[plan].tasks[task].date_range;
            for before in after {
                assert!(placed.start() >= state.plans[plan].tasks[before].date_range.end());
            }
            assert!(fixed.is_none_or(|date| placed.start() >= date));
        }
    }
}
// }}}

// fixed {{{
fn fixed(plans: &mut Plans, plan: ShortId, task: Uuid, date: NaiveDate) {
    plans.patch(plan, task, |p| {
        p.time_constraint = Some(TimeConstraint::Fixed(date).into())
    });
}
// }}}

// repair_moves_tag_work_off_a_bottleneck_a_bump_cannot_help {{{
#[test]
fn repair_moves_tag_work_off_a_bottleneck_a_bump_cannot_help() {
    let mut plans = Plans::new();
    let tagged = plans.empty();
    let (alice, bob) = (plans.person(tagged), plans.person(tagged));
    let tag = plans.tag(&[alice, bob]);
    let (low, high) = (alice.min(bob), alice.max(bob));
    // a dated task comes before any target chain, and the tie goes to the lower id
    let held = plans.task_for(tagged, 2, tag_worker(tag), &[]);
    fixed(&mut plans, tagged, held, day(2024, 1, 1));
    let waiting = plans.empty();
    plans.update(waiting, PlanUpdate::join(low));
    let wait = plans.task_for(waiting, 1, Worker::User(low), &[]);
    let end = plans.milestone(waiting, PlanNode::Task(wait));
    plans.target(waiting, end);
    let state = plans.solve();
    assert_eq!(first_day(&state, waiting, wait), day(2024, 1, 1));
    let slot = plans.tenant.plans()[&tagged].tasks()[&held]
        .allocation_of(&tag_worker(tag))
        .unwrap();
    let worker = state.plans[&tagged].tasks[&held].workers[&slot];
    assert_eq!(worker, Assignee::User(high));
}
// }}}

fn tag_worker(tag: Uuid) -> Worker {
    Worker::Collection(plinko::planner::items::task::Collection::new(None, [tag]))
}

// shared milestones {{{
#[test]
fn a_copy_shows_its_original_and_keeps_its_own_links() {
    let mut plans = Plans::new();
    let (a, first) = plans.plan(1);
    let original = plans.milestone(a, PlanNode::Task(first));
    let (b, other) = plans.plan(2);
    let copy = plans.share(a, original, b);
    let patch = MilestonePatch {
        id: original.id(),
        name: Some("Launch".to_string()),
        time_constraint: Some(TimeConstraint::Latest(day(2024, 2, 1))),
        ..Default::default()
    };
    plans.update(a, PlanUpdate::Milestone(Crud::Update(patch)));
    let shown = &plans.tenant.plans()[&b].milestones()[&copy.id()];
    assert_eq!(shown.name(), "Launch");
    assert_eq!(
        shown.time_constraint(),
        TimeConstraint::Latest(day(2024, 2, 1))
    );
    let rename = MilestonePatch {
        id: copy.id(),
        name: Some("Mine".to_string()),
        ..Default::default()
    };
    assert!(!plans.try_update(b, PlanUpdate::Milestone(Crud::Update(rename))));
    assert!(plans.wait(b, copy, &[PlanNode::Task(other)]));
    // once per plan
    let again = NewMilestone {
        id: Uuid::new_v4(),
        name: String::new(),
        parent: Parent::Plan,
        shared_from: Some(SharedFrom {
            plan: a,
            milestone: original.id(),
        }),
    };
    assert!(!plans.try_update(b, PlanUpdate::Milestone(Crud::Add(again))));
}

#[test]
fn removing_the_original_removes_its_copies_as_a_removal_does() {
    let mut plans = Plans::new();
    let (a, first) = plans.plan(1);
    let original = plans.milestone(a, PlanNode::Task(first));
    let (b, before) = plans.plan(1);
    let copy = plans.share(a, original, b);
    assert!(plans.wait(b, copy, &[PlanNode::Task(before)]));
    let after = plans.task(b, 1, &[copy]);
    let removal = plans.tenant.plans()[&a].removal(original);
    for update in removal {
        plans.update(a, update);
    }
    let plan = &plans.tenant.plans()[&b];
    assert!(!plan.milestones().contains_key(&copy.id()));
    assert_eq!(
        *plan.tasks()[&after].dependencies(),
        [PlanNode::Task(before)]
    );
}

#[test]
fn a_loop_through_shared_milestones_is_refused() {
    let mut plans = Plans::new();
    let (a, first) = plans.plan(1);
    let early = plans.milestone(a, PlanNode::Task(first));
    let late = plans.milestone(a, PlanNode::Task(first));
    let between = plans.task(a, 1, &[early]);
    assert!(plans.wait(a, late, &[PlanNode::Task(between)]));
    let b = plans.empty();
    let early_copy = plans.share(a, early, b);
    let late_copy = plans.share(a, late, b);
    // late comes after early in a, so early waiting on late through b is a loop
    let middle = plans.task(b, 1, &[late_copy]);
    assert!(!plans.wait(b, early_copy, &[PlanNode::Task(middle)]));
    assert!(
        plans.tenant.plans()[&b].milestones()[&early_copy.id()]
            .dependencies()
            .is_empty()
    );
}

#[test]
fn a_shared_milestone_is_one_day_that_waits_on_every_plan() {
    let mut plans = Plans::new();
    let (a, short) = plans.plan(1);
    let original = plans.milestone(a, PlanNode::Task(short));
    let then = plans.task(a, 1, &[original]);
    let b = plans.empty();
    let other = plans.person(b);
    let long = plans.task_for(b, 3, Worker::User(other), &[]);
    let copy = plans.share(a, original, b);
    assert!(plans.wait(b, copy, &[PlanNode::Task(long)]));
    let state = plans.solve();
    let on = |plan: ShortId, m: PlanNode| state.plans[&plan].milestones[&m.id()].date;
    // b's three days hold it back in a too
    assert_eq!(on(a, original), day(2024, 1, 3));
    assert_eq!(on(b, copy), day(2024, 1, 3));
    assert_eq!(first_day(&state, a, then), day(2024, 1, 4));
    let status = |plan: ShortId, m: PlanNode| state.plans[&plan].milestones[&m.id()].derived_status;
    assert_eq!(status(a, original), status(b, copy));
    // it happens once the work in every plan has
    let done = PersistentState {
        status: Status::Completed,
        actual_start_date: Some(day(2024, 1, 1)),
        actual_end_date: Some(day(2024, 1, 1)),
    };
    plans.patch(a, short, |p| p.persistent_state = Some(done));
    let state = plans.solve();
    let status = |plan: ShortId, m: PlanNode| state.plans[&plan].milestones[&m.id()].derived_status;
    assert_eq!(status(a, original), DerivedStatus::InProgress);
    assert_eq!(status(b, copy), DerivedStatus::InProgress);
    plans.patch(b, long, |p| p.persistent_state = Some(done));
    let state = plans.solve();
    let status = |plan: ShortId, m: PlanNode| state.plans[&plan].milestones[&m.id()].derived_status;
    assert_eq!(status(a, original), DerivedStatus::Completed);
    assert_eq!(status(b, copy), DerivedStatus::Completed);
}
// }}}

// milestones tied to events {{{
mod ties {
    use super::*;
    use plinko::planner::items::milestone::{self, Tie};
    use plinko::requirements::{
        spec::Access,
        timeline::{EventPatch, EventUpdate, NewEvent},
        update::{NewSpec, SpecTenantUpdate, SpecUpdate},
    };

    fn spec(plans: &mut Plans, events: &[&str]) -> (ShortId, Vec<Uuid>) {
        let id = ShortId::new();
        let new = NewSpec {
            id,
            name: "Rover".to_string(),
            access: Access::Private,
        };
        plans.apply(TenantUpdateType::Spec(SpecTenantUpdate::Add(new)));
        let mut made: Vec<Uuid> = Vec::new();
        for name in events {
            let event = Uuid::new_v4();
            let new = NewEvent {
                id: event,
                name: name.to_string(),
                icon: String::new(),
                after: made.last().copied(),
                amends: None,
            };
            event_update(plans, id, EventUpdate::Add(new)).unwrap();
            made.push(event);
        }
        (id, made)
    }

    fn event_update(plans: &mut Plans, spec: ShortId, update: EventUpdate) -> Result<(), String> {
        let update = TenantUpdate {
            via: plinko::multitenancy::tenant_update::Via::default(),
            time: DateTime::from_timestamp(978307200, 0).unwrap(),
            actor: plans.root,
            update_type: TenantUpdateType::Spec(SpecTenantUpdate::Update(
                spec,
                Box::new(SpecUpdate::Event(update)),
            )),
        };
        plans.tenant.apply_update(update).map_err(|e| e.to_string())
    }

    /// As the server takes it: staged, which fills in the event's name, then applied
    fn tie(plans: &mut Plans, plan: ShortId, m: PlanNode, spec: ShortId, event: Uuid) -> bool {
        let patch = MilestonePatch {
            id: m.id(),
            tie: Some(Some(Tie {
                spec,
                event,
                name: String::new(),
            })),
            ..Default::default()
        };
        let update =
            PlanTenantUpdate::Update(plan, Box::new(PlanUpdate::Milestone(Crud::Update(patch))));
        let time = DateTime::from_timestamp(978307200, 0).unwrap();
        let staged = plans
            .tenant
            .stage(time, plans.root, TenantUpdateType::Plan(update));
        plans.tenant.apply_update(staged).is_ok()
    }

    fn reach(plans: &mut Plans, plan: ShortId, m: PlanNode) -> bool {
        let patch = MilestonePatch {
            id: m.id(),
            persistent_state: Some(milestone::PersistentState {
                actual_date: Some(day(2023, 12, 31)),
            }),
            ..Default::default()
        };
        plans.try_update(plan, PlanUpdate::Milestone(Crud::Update(patch)))
    }

    /// A milestone with nothing before it
    fn free(plans: &mut Plans, plan: ShortId) -> PlanNode {
        let id = Uuid::new_v4();
        let new = NewMilestone {
            shared_from: None,
            id,
            name: "Free".to_string(),
            parent: Parent::Plan,
        };
        plans.update(plan, PlanUpdate::Milestone(Crud::Add(new)));
        PlanNode::Milestone(id)
    }

    #[test]
    fn a_tied_milestone_is_reached_only_once_its_event_is_completed() {
        let mut plans = Plans::new();
        let (spec, events) = spec(&mut plans, &["CDR"]);
        let plan = plans.empty();
        let m = free(&mut plans, plan);
        assert!(tie(&mut plans, plan, m, spec, events[0]));
        let name = plans.tenant.plans()[&plan].milestones()[&m.id()]
            .tie()
            .unwrap()
            .name
            .clone();
        assert_eq!(
            name, "CDR",
            "the event's name, for those who do not see the spec"
        );
        assert!(!reach(&mut plans, plan, m));
        let complete = EventUpdate::Complete {
            id: events[0],
            head: Vec::new(),
        };
        event_update(&mut plans, spec, complete).unwrap();
        assert!(reach(&mut plans, plan, m));
    }

    #[test]
    fn a_milestone_of_a_later_event_waits_for_one_of_the_event_before_across_plans() {
        let mut plans = Plans::new();
        let (spec, events) = spec(&mut plans, &["PDR", "Unused", "CDR"]);
        let (first, task) = plans.plan(3);
        let early = plans.milestone(first, PlanNode::Task(task));
        let second = plans.empty();
        let late = free(&mut plans, second);
        let state = plans.solve();
        let on = |state: &TenantVolatileState, plan: ShortId, m: PlanNode| {
            state.plans[&plan].milestones[&m.id()].date
        };
        assert!(on(&state, second, late) < on(&state, first, early));
        assert!(tie(&mut plans, first, early, spec, events[0]));
        assert!(tie(&mut plans, second, late, spec, events[2]));
        let state = plans.solve();
        assert_eq!(on(&state, second, late), on(&state, first, early));
    }

    #[test]
    fn a_tie_or_an_order_that_makes_a_loop_is_refused() {
        let mut plans = Plans::new();
        let (spec, events) = spec(&mut plans, &["PDR", "CDR"]);
        let plan = plans.empty();
        // first, then a task, then last, in the plan
        let first = free(&mut plans, plan);
        let task = plans.task(plan, 1, &[first]);
        let last = plans.milestone(plan, PlanNode::Task(task));
        assert!(tie(&mut plans, plan, last, spec, events[0]));
        assert!(
            !tie(&mut plans, plan, first, spec, events[1]),
            "first would wait for last"
        );
        assert!(tie(&mut plans, plan, first, spec, events[0]));
        // the same event is fine; moving last's event before first's is not
        assert!(tie(&mut plans, plan, last, spec, events[1]));
        let moved = EventPatch {
            id: events[1],
            after: Some(None),
            ..Default::default()
        };
        assert!(event_update(&mut plans, spec, EventUpdate::Update(moved)).is_err());
        let order: Vec<Uuid> = plans.tenant.specs()[&spec]
            .events()
            .iter()
            .map(|e| e.id())
            .collect();
        assert_eq!(order, events);
    }
}
// }}}
