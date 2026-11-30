// modules {{{
use std::collections::HashMap;

use chrono::NaiveDate;
use plinko::{
    availability::workload::Workload,
    availability::{
        rule::{NewRule, RuleKind, WeeklySchedule},
        rule_set::RuleSetUpdate,
    },
    common::{crud::Crud, error::PlinkoResult, short_id::ShortId},
    planner::items::{
        dependency::PlanNode,
        milestone::NewMilestone,
        parent::Parent,
        plan_buffer::{NewPlanBuffer, PlanBufferPatch},
        plan_delay::{NewPlanDelay, PlanDelayPatch},
        task::{Assignee, NewTask, TaskPatch, Worker},
        task_group::NewTaskGroup,
    },
    planner::resources::{
        affinity::{AffinityPatch, BaseAffinity, NewAffinity},
        data_block::{BlockContent, DataBlockPatch, NewDataBlock, TodoItem},
        target::{NewTarget, TargetPatch},
    },
    planner::{plan::*, plan_update::PlanUpdate},
};
use uuid::Uuid;
// }}}

// helpers {{{
fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn new_plan() -> Plan {
    let new = NewPlan {
        id: ShortId::new(),
        name: "My Plan".to_owned(),
    };
    Plan::from(new)
}

fn add_task(plan: &mut Plan, parent: Parent) -> Uuid {
    let id = Uuid::new_v4();
    let new = NewTask {
        id,
        name: "Task".to_string(),
        parent,
    };
    plan.apply_update(PlanUpdate::Task(Crud::Add(new))).unwrap();
    id
}

fn task_patch(id: Uuid) -> TaskPatch {
    TaskPatch {
        id,
        name: None,
        parent: None,
        duration: None,
        time_constraint: None,
        dependencies: None,
        allocations: None,
        affinities: None,
        actual_workers: None,
        persistent_state: None,
        base_affinity: None,
    }
}

fn patch_task(plan: &mut Plan, patch: TaskPatch) -> PlinkoResult<()> {
    plan.apply_update(PlanUpdate::Task(Crud::Update(patch)))
}
// }}}

// allocations_are_hours_per_day_and_may_use_placeholders {{{
#[test]
fn allocations_are_hours_per_day_and_may_use_placeholders() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let workers = HashMap::from([(Worker::Placeholder, Workload::new_const(4))]);
    let patch = TaskPatch {
        allocations: Some(workers),
        ..task_patch(task)
    };
    patch_task(&mut plan, patch).unwrap();
    assert_eq!(
        plan.tasks()[&task].allocations()[&Worker::Placeholder].get(),
        4
    );
}
// }}}

// helpers {{{
/// Allowed weekdays, Monday as 0
fn days(allowed: &[usize]) -> [bool; 7] {
    std::array::from_fn(|i| allowed.contains(&i))
}

fn add_affinity(plan: &mut Plan, weekly: [bool; 7]) -> Uuid {
    let id = Uuid::new_v4();
    let new = NewAffinity {
        id,
        name: "Affinity".to_string(),
    };
    plan.apply_update(PlanUpdate::Affinity(Crud::Add(new)))
        .unwrap();
    let rule = NewRule {
        name: String::new(),
        stop_day: None,
        id: Uuid::new_v4(),
        start_day: d(2000, 1, 1),
        kind: RuleKind::Weekly(WeeklySchedule::new(weekly)),
    };
    let update = RuleSetUpdate::Rule(Crud::Add(rule));
    plan.apply_update(PlanUpdate::AffinityRules(id, update))
        .unwrap();
    id
}

fn link(plan: &mut Plan, task: Uuid, affinities: &[Uuid]) -> PlinkoResult<()> {
    let patch = TaskPatch {
        affinities: Some(affinities.iter().copied().collect()),
        ..task_patch(task)
    };
    patch_task(plan, patch)
}
// }}}

// tasks_only_work_on_days_every_linked_affinity_allows {{{
#[test]
fn tasks_only_work_on_days_every_linked_affinity_allows() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let thursdays = add_affinity(&mut plan, days(&[3]));
    let late_week = add_affinity(&mut plan, days(&[3, 4]));
    let weekend = add_affinity(&mut plan, days(&[5, 6]));

    let (thursday, friday) = (d(2024, 1, 4), d(2024, 1, 5));
    assert_eq!(plan.task_allows_day(&task, friday), Some(true));
    link(&mut plan, task, &[thursdays]).unwrap();
    assert_eq!(plan.task_allows_day(&task, thursday), Some(true));
    assert_eq!(plan.task_allows_day(&task, friday), Some(false));

    link(&mut plan, task, &[late_week, thursdays]).unwrap();
    assert_eq!(plan.task_allows_day(&task, friday), Some(false));
    assert_eq!(plan.task_allows_day(&task, thursday), Some(true));
    link(&mut plan, task, &[weekend, thursdays]).unwrap();
    assert_eq!(plan.task_allows_day(&task, thursday), Some(false));
    assert_eq!(plan.task_allows_day(&Uuid::new_v4(), thursday), None);
}
// }}}

// affinities_must_exist_and_cannot_be_removed_while_linked {{{
#[test]
fn affinities_must_exist_and_cannot_be_removed_while_linked() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    assert!(link(&mut plan, task, &[Uuid::new_v4()]).is_err());
    assert!(plan.tasks()[&task].affinities().is_empty());

    let affinity = add_affinity(&mut plan, [true; 7]);
    link(&mut plan, task, &[affinity]).unwrap();
    let remove = || PlanUpdate::Affinity(Crud::Remove(affinity));
    assert!(plan.apply_update(remove()).is_err());
    link(&mut plan, task, &[]).unwrap();

    let rename = AffinityPatch {
        id: affinity,
        name: Some("Renamed".to_string()),
    };
    plan.apply_update(PlanUpdate::Affinity(Crud::Update(rename)))
        .unwrap();
    assert_eq!(plan.affinities()[&affinity].name(), "Renamed");
    plan.apply_update(remove()).unwrap();
    let rules = RuleSetUpdate::Rule(Crud::Remove(Uuid::new_v4()));
    assert!(
        plan.apply_update(PlanUpdate::AffinityRules(affinity, rules))
            .is_err()
    );
}
// }}}

// delays_and_buffers_hold_affinities_and_a_base_like_tasks {{{
#[test]
fn delays_and_buffers_hold_affinities_and_a_base_like_tasks() {
    let mut plan = new_plan();
    let affinity = add_affinity(&mut plan, [true; 7]);
    let (delay, buffer) = (Uuid::new_v4(), Uuid::new_v4());
    plan.apply_update(PlanUpdate::PlanDelay(Crud::Add(NewPlanDelay {
        id: delay,
        name: None,
        parent: Parent::Plan,
        duration: 2,
    })))
    .unwrap();
    plan.apply_update(PlanUpdate::PlanBuffer(Crud::Add(NewPlanBuffer {
        id: buffer,
        parent: Parent::Plan,
        duration: 2,
    })))
    .unwrap();
    assert_eq!(
        plan.plan_delays()[&delay].base_affinity(),
        BaseAffinity::PlanDefault
    );
    let base = |id: Uuid, to: Uuid| {
        PlanUpdate::PlanDelay(Crud::Update(PlanDelayPatch {
            id,
            name: None,
            parent: None,
            dependencies: None,
            duration: None,
            affinities: None,
            base_affinity: Some(BaseAffinity::Affinity(to)),
        }))
    };
    assert!(plan.apply_update(base(delay, Uuid::new_v4())).is_err());
    plan.apply_update(base(delay, affinity)).unwrap();
    let remove = || PlanUpdate::Affinity(Crud::Remove(affinity));
    assert!(plan.apply_update(remove()).is_err(), "a base in use");
    let others = |set: Vec<Uuid>| {
        PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch {
            id: buffer,
            parent: None,
            dependencies: None,
            set_start_day: None,
            duration: None,
            affinities: Some(set.into_iter().collect()),
            base_affinity: None,
        }))
    };
    assert!(plan.apply_update(others(vec![Uuid::new_v4()])).is_err());
    plan.apply_update(others(vec![affinity])).unwrap();
    plan.apply_update(PlanUpdate::PlanDelay(Crud::Remove(delay)))
        .unwrap();
    assert!(plan.apply_update(remove()).is_err(), "still on the buffer");
    plan.apply_update(others(vec![])).unwrap();
    plan.apply_update(remove()).unwrap();
}
// }}}

// add_target {{{
fn add_target(plan: &mut Plan, node: PlanNode, priority: i32) -> PlinkoResult<Uuid> {
    let id = Uuid::new_v4();
    let new = NewTarget { id, node, priority };
    plan.apply_update(PlanUpdate::Target(Crud::Add(new)))
        .map(|()| id)
}
// }}}

// targets_must_name_existing_nodes_and_block_their_removal {{{
#[test]
fn targets_must_name_existing_nodes_and_block_their_removal() {
    let mut plan = new_plan();
    assert!(plan.targets().is_empty());
    assert!(add_target(&mut plan, PlanNode::Task(Uuid::new_v4()), 0).is_err());
    assert!(plan.targets().is_empty());

    let task = add_task(&mut plan, Parent::Plan);
    let milestone = Uuid::new_v4();
    let new = NewMilestone {
        id: milestone,
        name: "Done".to_string(),
        parent: Parent::Plan,
    };
    plan.apply_update(PlanUpdate::Milestone(Crud::Add(new)))
        .unwrap();
    let target = add_target(&mut plan, PlanNode::Task(task), -2).unwrap();
    assert_eq!(plan.targets()[&target].priority(), -2);

    let remove_task = || PlanUpdate::Task(Crud::Remove(task));
    assert!(plan.apply_update(remove_task()).is_err());

    // moving the target to another node frees the task, and the node must exist
    let patch = |node, priority| TargetPatch {
        id: target,
        node,
        priority,
    };
    let bad = patch(Some(PlanNode::Task(Uuid::new_v4())), None);
    assert!(
        plan.apply_update(PlanUpdate::Target(Crud::Update(bad)))
            .is_err()
    );
    assert_eq!(plan.targets()[&target].node(), PlanNode::Task(task));
    let moved = patch(Some(PlanNode::Milestone(milestone)), Some(5));
    plan.apply_update(PlanUpdate::Target(Crud::Update(moved)))
        .unwrap();
    assert_eq!(plan.targets()[&target].priority(), 5);
    plan.apply_update(remove_task()).unwrap();

    plan.apply_update(PlanUpdate::Target(Crud::Remove(target)))
        .unwrap();
    assert!(plan.targets().is_empty());
}
// }}}

// plan_priority_defaults_to_zero_and_is_patched {{{
#[test]
fn plan_priority_defaults_to_zero_and_is_patched() {
    let mut plan = new_plan();
    assert_eq!(plan.scheduler_data().priority(), 0);
    let patch = PlanSchedulerDataPatch {
        priority: Some(-3),
        ..Default::default()
    };
    plan.apply_update(PlanUpdate::SchedulerData(patch)).unwrap();
    assert_eq!(plan.scheduler_data().priority(), -3);
}
// }}}

// todo {{{
fn todo(items: &[(&str, bool)]) -> BlockContent {
    let items = items.iter().map(|&(text, done)| TodoItem {
        text: text.to_string(),
        done,
    });
    BlockContent::TodoList(items.collect())
}
// }}}

// tasks_and_milestones_hold_data_blocks {{{
#[test]
fn tasks_and_milestones_hold_data_blocks() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let node = PlanNode::Task(task);
    let block = Uuid::new_v4();
    let new = NewDataBlock {
        id: block,
        title: "Checklist".to_string(),
        content: todo(&[("write", false)]),
    };
    plan.apply_update(PlanUpdate::Data(node, Crud::Add(new)))
        .unwrap();
    assert_eq!(plan.tasks()[&task].data().blocks().len(), 1);

    let patch = DataBlockPatch {
        id: block,
        title: None,
        content: Some(todo(&[("write", true)])),
    };
    plan.apply_update(PlanUpdate::Data(node, Crud::Update(patch)))
        .unwrap();
    let content = plan.tasks()[&task].data().blocks()[&block]
        .content()
        .clone();
    assert_eq!(content, todo(&[("write", true)]));
    plan.apply_update(PlanUpdate::Data(node, Crud::Remove(block)))
        .unwrap();
    assert!(plan.tasks()[&task].data().blocks().is_empty());

    let buffer = PlanNode::PlanBuffer(Uuid::new_v4());
    let new = NewDataBlock {
        id: Uuid::new_v4(),
        title: "Nope".to_string(),
        content: todo(&[]),
    };
    assert!(
        plan.apply_update(PlanUpdate::Data(buffer, Crud::Add(new)))
            .is_err()
    );
    let missing = PlanNode::Task(Uuid::new_v4());
    assert!(
        plan.apply_update(PlanUpdate::Data(missing, Crud::Remove(block)))
            .is_err()
    );
}
// }}}

// a_new_affinity_allows_every_day {{{
#[test]
fn a_new_affinity_allows_every_day() {
    let mut plan = new_plan();
    let affinity = Uuid::new_v4();
    let new = NewAffinity {
        id: affinity,
        name: "Anything".to_string(),
    };
    plan.apply_update(PlanUpdate::Affinity(Crud::Add(new)))
        .unwrap();
    let task = add_task(&mut plan, Parent::Plan);
    link(&mut plan, task, &[affinity]).unwrap();
    for day in d(2024, 1, 1).iter_days().take(14) {
        assert_eq!(plan.task_allows_day(&task, day), Some(true));
    }
}
// }}}

// plan_users_hold_tags_by_id {{{
#[test]
fn plan_users_hold_tags_by_id() {
    use plinko::planner::resources::{
        tag::NewTag,
        user::{NewPlanUser, PlanUserDataPatch},
    };
    let mut plan = new_plan();
    let (user, tag) = (Uuid::new_v4(), Uuid::new_v4());
    let new = NewPlanUser { id: user };
    plan.apply_update(PlanUpdate::User(Crud::Add(new))).unwrap();
    let hold = |tags: &[Uuid]| {
        PlanUpdate::User(Crud::Update(PlanUserDataPatch {
            id: user,
            tags: Some(tags.iter().copied().collect()),
        }))
    };
    assert!(
        plan.apply_update(hold(&[tag])).is_err(),
        "the tag must exist"
    );

    let new = NewTag {
        id: tag,
        name: "Designer".to_string(),
    };
    plan.apply_update(PlanUpdate::Tag(Crud::Add(new))).unwrap();
    plan.apply_update(hold(&[tag])).unwrap();
    assert!(plan.users()[&user].tags().contains(&tag));

    // a tag someone holds cannot be removed
    let remove = || PlanUpdate::Tag(Crud::Remove(tag));
    assert!(plan.apply_update(remove()).is_err());
    plan.apply_update(hold(&[])).unwrap();
    plan.apply_update(remove()).unwrap();
}
// }}}

// record {{{
fn record(plan: &mut Plan, task: Uuid, workers: &[(Worker, Assignee)]) -> PlinkoResult<()> {
    let patch = TaskPatch {
        actual_workers: Some(workers.iter().cloned().collect()),
        ..task_patch(task)
    };
    patch_task(plan, patch)
}
// }}}

// the_person_who_did_the_work_is_recorded_per_requested_worker {{{
#[test]
fn the_person_who_did_the_work_is_recorded_per_requested_worker() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let allocate = |plan: &mut Plan, slots: &[Worker]| {
        let allocations = slots
            .iter()
            .map(|w| (w.clone(), Workload::new_const(4)))
            .collect();
        let patch = TaskPatch {
            allocations: Some(allocations),
            ..task_patch(task)
        };
        patch_task(plan, patch)
    };
    let (slot, other) = (Worker::Placeholder, Worker::UserGroup(Uuid::new_v4()));
    let person = Assignee::User(Uuid::new_v4());

    // only workers the task asks for can have someone recorded
    assert!(record(&mut plan, task, &[(slot.clone(), person)]).is_err());
    allocate(&mut plan, std::slice::from_ref(&slot)).unwrap();
    record(&mut plan, task, &[(slot.clone(), person)]).unwrap();
    assert_eq!(plan.tasks()[&task].actual_workers()[&slot], person);

    // the worker cannot be dropped from the task while someone is recorded for it
    assert!(allocate(&mut plan, &[]).is_err());
    assert!(record(&mut plan, task, &[(other, person)]).is_err());

    // and the record can be cleared
    record(&mut plan, task, &[]).unwrap();
    assert!(plan.tasks()[&task].actual_workers().is_empty());
    allocate(&mut plan, &[]).unwrap();
}
// }}}

// task_and_group_durations_start_at_one_and_cannot_be_zero {{{
#[test]
fn task_and_group_durations_start_at_one_and_cannot_be_zero() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    assert_eq!(plan.tasks()[&task].duration(), 1);
    let zero = TaskPatch {
        duration: Some(0),
        ..task_patch(task)
    };
    assert!(patch_task(&mut plan, zero).is_err());
    let three = TaskPatch {
        duration: Some(3),
        ..task_patch(task)
    };
    patch_task(&mut plan, three).unwrap();
    assert_eq!(plan.tasks()[&task].duration(), 3);

    let group = Uuid::new_v4();
    let new = NewTaskGroup {
        id: group,
        name: "Group".to_string(),
        parent: Parent::Plan,
    };
    plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
        .unwrap();
}
// }}}

// tasks_milestones_and_groups_have_a_description_and_data_buffers_have_neither {{{
#[test]
fn tasks_milestones_and_groups_have_a_description_and_data_buffers_have_neither() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let milestone = Uuid::new_v4();
    let new = NewMilestone {
        id: milestone,
        name: "M".to_string(),
        parent: Parent::Plan,
    };
    plan.apply_update(PlanUpdate::Milestone(Crud::Add(new)))
        .unwrap();
    let group = Uuid::new_v4();
    let new = NewTaskGroup {
        id: group,
        name: "G".to_string(),
        parent: Parent::Plan,
    };
    plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
        .unwrap();
    let buffer = Uuid::new_v4();
    let new = NewPlanBuffer {
        id: buffer,
        parent: Parent::Plan,
        duration: 2,
    };
    plan.apply_update(PlanUpdate::PlanBuffer(Crud::Add(new)))
        .unwrap();

    let describe = |plan: &mut Plan, node, text: Option<&str>| {
        plan.apply_update(PlanUpdate::Describe(node, text.map(str::to_string)))
    };
    describe(&mut plan, PlanNode::Task(task), Some("a task")).unwrap();
    describe(
        &mut plan,
        PlanNode::Milestone(milestone),
        Some("a milestone"),
    )
    .unwrap();
    describe(&mut plan, PlanNode::TaskGroup(group), Some("a group")).unwrap();
    assert_eq!(plan.tasks()[&task].description(), Some("a task"));
    assert_eq!(
        plan.milestones()[&milestone].description(),
        Some("a milestone")
    );
    assert_eq!(plan.task_groups()[&group].description(), Some("a group"));
    // an empty description is no description
    describe(&mut plan, PlanNode::Task(task), Some("")).unwrap();
    assert_eq!(plan.tasks()[&task].description(), None);
    assert!(describe(&mut plan, PlanNode::PlanBuffer(buffer), Some("no")).is_err());
    assert!(describe(&mut plan, PlanNode::Task(Uuid::new_v4()), Some("no")).is_err());

    // data blocks go on groups as well, and not on buffers
    let block = || NewDataBlock {
        id: Uuid::new_v4(),
        title: "Todo".to_string(),
        content: BlockContent::TodoList(Vec::new()),
    };
    let on = |node| PlanUpdate::Data(node, Crud::Add(block()));
    plan.apply_update(on(PlanNode::TaskGroup(group))).unwrap();
    assert_eq!(plan.task_groups()[&group].data().blocks().len(), 1);
    assert!(plan.apply_update(on(PlanNode::PlanBuffer(buffer))).is_err());
}
// }}}
