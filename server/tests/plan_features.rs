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
        affinity::{AffinityPatch, BaseAffinity, ItemAffinitiesPatch, NewAffinity},
        data_block::{
            BlockContent, DataBlock, DataBlockPatch, Link, LinkPatch, NewDataBlock, Row, RowPatch,
            RowUpdate, TodoItem, TodoPatch,
        },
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
        affinities: Some(ItemAffinitiesPatch::others(affinities.iter().copied())),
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
    assert_eq!(plan.tasks()[&task].affinities().ids().count(), 0);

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
        plan.plan_delays()[&delay].affinities().base,
        BaseAffinity::PlanDefault
    );
    let base = |id: Uuid, to: Uuid| {
        PlanUpdate::PlanDelay(Crud::Update(PlanDelayPatch {
            id,
            affinities: Some(ItemAffinitiesPatch::base(BaseAffinity::Affinity(to))),
            ..Default::default()
        }))
    };
    assert!(plan.apply_update(base(delay, Uuid::new_v4())).is_err());
    plan.apply_update(base(delay, affinity)).unwrap();
    let remove = || PlanUpdate::Affinity(Crud::Remove(affinity));
    assert!(plan.apply_update(remove()).is_err(), "a base in use");
    let others = |set: Vec<Uuid>| {
        PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch {
            id: buffer,
            affinities: Some(ItemAffinitiesPatch::others(set)),
            ..Default::default()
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
        id: Uuid::nil(),
        text: text.to_string(),
        done,
    });
    BlockContent::TodoList(items.collect())
}

fn items(plan: &Plan, task: Uuid, block: Uuid) -> Vec<TodoItem> {
    match plan.tasks()[&task].data().blocks()[&block].content() {
        BlockContent::TodoList(items) => items.clone(),
        _ => panic!("a to-do list"),
    }
}

fn texts(plan: &Plan, task: Uuid, block: Uuid) -> Vec<(String, bool)> {
    let items = items(plan, task, block);
    items.into_iter().map(|i| (i.text, i.done)).collect()
}

fn row(plan: &mut Plan, task: Uuid, block: Uuid, update: RowUpdate) -> PlinkoResult<()> {
    let patch = DataBlockPatch {
        id: block,
        row: Some(update),
        ..Default::default()
    };
    plan.apply_update(PlanUpdate::Data(PlanNode::Task(task), Crud::Update(patch)))
}

/// A task with a to-do list of `rows`, returned with the ids of the task and the block
fn listed(rows: &[&str]) -> (Plan, Uuid, Uuid) {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let block = Uuid::new_v4();
    let rows: Vec<(&str, bool)> = rows.iter().map(|&r| (r, false)).collect();
    let new = NewDataBlock {
        id: block,
        title: "Checklist".to_string(),
        content: todo(&rows),
    };
    plan.apply_update(PlanUpdate::Data(PlanNode::Task(task), Crud::Add(new)))
        .unwrap();
    (plan, task, block)
}

fn todo_patch(id: Uuid, text: Option<&str>, done: Option<bool>) -> RowUpdate {
    RowUpdate::Update(RowPatch::Todo(TodoPatch {
        id,
        text: text.map(str::to_string),
        done,
    }))
}

fn new_row(id: Uuid, text: &str, after: Option<Uuid>) -> RowUpdate {
    let item = TodoItem {
        id,
        text: text.to_string(),
        done: false,
    };
    RowUpdate::Add {
        after,
        row: Row::Todo(item),
    }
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
        content: Some(todo(&[("write", true)])),
        ..Default::default()
    };
    plan.apply_update(PlanUpdate::Data(node, Crud::Update(patch)))
        .unwrap();
    assert_eq!(texts(&plan, task, block), [("write".to_string(), true)]);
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

// rows_changed_at_once_by_different_people_end_the_same_in_any_order {{{
#[test]
fn rows_changed_at_once_by_different_people_end_the_same_in_any_order() {
    let (start, task, block) = listed(&["a", "b", "c"]);
    let ids: Vec<Uuid> = items(&start, task, block).iter().map(|i| i.id).collect();
    let added = Uuid::new_v4();
    let updates = [
        new_row(added, "after a", Some(ids[0])),
        RowUpdate::Remove(ids[1]),
        todo_patch(ids[2], Some("C"), None),
        todo_patch(ids[2], None, Some(true)),
    ];
    let orders = [[0, 1, 2, 3], [3, 2, 1, 0], [1, 3, 0, 2], [2, 0, 3, 1]];
    let ends: Vec<Vec<TodoItem>> = orders
        .iter()
        .map(|order| {
            let mut plan = start.clone();
            for &at in order {
                row(&mut plan, task, block, updates[at].clone()).unwrap();
            }
            items(&plan, task, block)
        })
        .collect();
    assert!(ends.iter().all(|end| *end == ends[0]));
    let texts: Vec<(&str, bool)> = ends[0].iter().map(|i| (&*i.text, i.done)).collect();
    assert_eq!(texts, [("a", false), ("after a", false), ("C", true)]);

    // an edit of a row someone removes leaves it removed either way
    for order in [[0, 1], [1, 0]] {
        let mut plan = start.clone();
        let updates = [
            todo_patch(ids[1], Some("B"), None),
            RowUpdate::Remove(ids[1]),
        ];
        for at in order {
            row(&mut plan, task, block, updates[at].clone()).unwrap();
        }
        assert!(items(&plan, task, block).iter().all(|i| i.id != ids[1]));
    }
}
// }}}

// changes_to_rows_that_are_gone_do_nothing {{{
#[test]
fn changes_to_rows_that_are_gone_do_nothing() {
    let (mut plan, task, block) = listed(&["a", "b"]);
    let ids: Vec<Uuid> = items(&plan, task, block).iter().map(|i| i.id).collect();
    let gone = Uuid::new_v4();
    let before = items(&plan, task, block);
    for update in [
        todo_patch(gone, Some("x"), Some(true)),
        RowUpdate::Remove(gone),
        RowUpdate::Move {
            id: gone,
            after: None,
        },
    ] {
        row(&mut plan, task, block, update).unwrap();
        assert_eq!(items(&plan, task, block), before);
    }

    // added after a row that is gone it goes last, and with no row first
    row(
        &mut plan,
        task,
        block,
        new_row(Uuid::new_v4(), "last", Some(gone)),
    )
    .unwrap();
    row(
        &mut plan,
        task,
        block,
        new_row(Uuid::new_v4(), "first", None),
    )
    .unwrap();
    let order = |plan: &Plan| -> Vec<String> {
        items(plan, task, block)
            .into_iter()
            .map(|i| i.text)
            .collect()
    };
    assert_eq!(order(&plan), ["first", "a", "b", "last"]);

    // moved after another row, first, after itself, or after a row that is gone
    let moved = |after| RowUpdate::Move { id: ids[0], after };
    row(&mut plan, task, block, moved(Some(ids[1]))).unwrap();
    assert_eq!(order(&plan), ["first", "b", "a", "last"]);
    row(&mut plan, task, block, moved(None)).unwrap();
    assert_eq!(order(&plan), ["a", "first", "b", "last"]);
    row(&mut plan, task, block, moved(Some(ids[0]))).unwrap();
    assert_eq!(order(&plan), ["a", "first", "b", "last"]);
    row(&mut plan, task, block, moved(Some(gone))).unwrap();
    assert_eq!(order(&plan), ["first", "b", "last", "a"]);

    // a row taken twice, or of the wrong kind, is refused and changes nothing
    let before = items(&plan, task, block);
    assert!(row(&mut plan, task, block, new_row(ids[1], "again", None)).is_err());
    let link = Link {
        id: Uuid::new_v4(),
        name: "Docs".to_string(),
        url: "https://example.com".to_string(),
    };
    let wrong = RowUpdate::Add {
        after: None,
        row: Row::Link(link),
    };
    assert!(row(&mut plan, task, block, wrong).is_err());
    let wrong = RowUpdate::Update(RowPatch::Link(LinkPatch {
        id: ids[1],
        ..Default::default()
    }));
    assert!(row(&mut plan, task, block, wrong).is_err());
    assert_eq!(items(&plan, task, block), before);
}
// }}}

// rows_saved_without_ids_are_named_alike_by_a_snapshot_and_the_log {{{
#[derive(serde::Serialize)]
struct OldTodo {
    text: String,
    done: bool,
}

#[derive(serde::Serialize)]
enum OldContent {
    TodoList(Vec<OldTodo>),
}

#[derive(serde::Serialize)]
struct OldBlock {
    id: Uuid,
    title: String,
    content: OldContent,
}

#[derive(serde::Serialize)]
struct OldPatch {
    id: Uuid,
    title: Option<String>,
    content: Option<OldContent>,
}

fn old_rows(texts: &[&str]) -> OldContent {
    let rows = texts.iter().map(|t| OldTodo {
        text: t.to_string(),
        done: false,
    });
    OldContent::TodoList(rows.collect())
}

#[test]
fn rows_saved_without_ids_are_named_alike_by_a_snapshot_and_the_log() {
    use plinko::codec::{decode, encode};
    let mut start = new_plan();
    let task = add_task(&mut start, Parent::Plan);
    let block = Uuid::new_v4();
    let log = [
        Crud::<OldBlock, OldPatch>::Add(OldBlock {
            id: block,
            title: "Checklist".to_string(),
            content: old_rows(&["a"]),
        }),
        Crud::Update(OldPatch {
            id: block,
            title: None,
            content: Some(old_rows(&["a", "b", "c"])),
        }),
    ];
    let log: Vec<Vec<u8>> = log.iter().map(|u| encode(u).unwrap()).collect();
    let replay = || {
        let mut plan = start.clone();
        for bytes in &log {
            let update = decode(bytes).unwrap();
            plan.apply_update(PlanUpdate::Data(PlanNode::Task(task), update))
                .unwrap();
        }
        plan
    };
    let plan = replay();
    let rows = items(&plan, task, block);
    assert_eq!(items(&replay(), task, block), rows);
    let ids: Vec<Uuid> = rows.iter().map(|i| i.id).collect();
    assert!(ids.iter().all(|id| !id.is_nil()));
    assert!((1..ids.len()).all(|at| !ids[..at].contains(&ids[at])));

    // a block in an old snapshot gets the ids the log would have given it
    let old = OldBlock {
        id: block,
        title: "Checklist".to_string(),
        content: old_rows(&["a", "b", "c"]),
    };
    let snapshot: DataBlock = decode(&encode(&old).unwrap()).unwrap();
    assert_eq!(snapshot.content(), &BlockContent::TodoList(rows.clone()));

    // the ids are kept by a snapshot taken now, and rows are then changed by them
    let mut plan: Plan = decode(&encode(&plan).unwrap()).unwrap();
    assert_eq!(items(&plan, task, block), rows);
    row(&mut plan, task, block, RowUpdate::Remove(ids[1])).unwrap();
    assert_eq!(
        texts(&plan, task, block),
        [("a".to_string(), false), ("c".to_string(), false)]
    );
}
// }}}

// staging_gives_added_rows_fresh_ids {{{
#[test]
fn staging_gives_added_rows_fresh_ids() {
    let client = Uuid::nil();
    let node = PlanNode::Task(Uuid::new_v4());
    let staged = |update: RowUpdate| {
        let patch = DataBlockPatch {
            id: Uuid::new_v4(),
            row: Some(update),
            ..Default::default()
        };
        let mut update = PlanUpdate::Data(node, Crud::Update(patch));
        update.assign_ids();
        let PlanUpdate::Data(_, Crud::Update(patch)) = update else {
            panic!("a data block update");
        };
        patch.row.unwrap()
    };
    let added = staged(new_row(client, "new", None));
    assert!(matches!(&added, RowUpdate::Add { row: Row::Todo(item), .. } if !item.id.is_nil()));
    let again = staged(new_row(client, "new", None));
    assert_ne!(added, again);
    let edit = todo_patch(Uuid::from_u128(7), Some("x"), None);
    assert_eq!(staged(edit.clone()), edit);
}
// }}}
