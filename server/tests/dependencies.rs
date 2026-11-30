// modules {{{
use plinko::{
    common::{crud::Crud, error::PlinkoResult, short_id::ShortId},
    planner::items::{
        dependency::PlanNode,
        parent::Parent,
        task::{NewTask, TaskPatch},
        task_group::{NewTaskGroup, TaskGroupPatch},
    },
    planner::{plan::*, plan_update::PlanUpdate},
};
use uuid::Uuid;
// }}}

// helpers {{{
fn new_plan() -> Plan {
    Plan::from(NewPlan {
        id: ShortId::new(),
        name: "My Plan".to_owned(),
    })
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

fn add_group(plan: &mut Plan, parent: Parent) -> Uuid {
    let id = Uuid::new_v4();
    let new = NewTaskGroup {
        id,
        name: "Group".to_string(),
        parent,
    };
    plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
        .unwrap();
    id
}

fn depend(nodes: &[PlanNode]) -> Vec<PlanNode> {
    nodes.to_vec()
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

fn set_task_deps(plan: &mut Plan, id: Uuid, nodes: &[PlanNode]) -> PlinkoResult<()> {
    let patch = TaskPatch {
        dependencies: Some(depend(nodes)),
        ..task_patch(id)
    };
    plan.apply_update(PlanUpdate::Task(Crud::Update(patch)))
}

fn set_task_parent(plan: &mut Plan, id: Uuid, parent: Parent) -> PlinkoResult<()> {
    let patch = TaskPatch {
        parent: Some(parent),
        ..task_patch(id)
    };
    plan.apply_update(PlanUpdate::Task(Crud::Update(patch)))
}

fn task_node(id: Uuid) -> PlanNode {
    PlanNode::Task(id)
}

fn group_node(id: Uuid) -> PlanNode {
    PlanNode::TaskGroup(id)
}

fn remove_task(plan: &mut Plan, id: Uuid) -> PlinkoResult<()> {
    plan.apply_update(PlanUpdate::Task(Crud::Remove(id)))
}
// }}}

// dependency_on_missing_node_is_rejected {{{
#[test]
fn dependency_on_missing_node_is_rejected() {
    let mut plan = new_plan();
    let task = add_task(&mut plan, Parent::Plan);
    let missing = task_node(Uuid::new_v4());
    assert!(set_task_deps(&mut plan, task, &[missing]).is_err());
    assert!(plan.tasks()[&task].dependencies().is_empty());
}
// }}}

// dependency_cycles_are_rejected_and_rolled_back {{{
#[test]
fn dependency_cycles_are_rejected_and_rolled_back() {
    let mut plan = new_plan();
    let (a, b, c) = (
        add_task(&mut plan, Parent::Plan),
        add_task(&mut plan, Parent::Plan),
        add_task(&mut plan, Parent::Plan),
    );
    set_task_deps(&mut plan, b, &[task_node(a)]).unwrap();
    set_task_deps(&mut plan, c, &[task_node(b)]).unwrap();
    assert!(set_task_deps(&mut plan, a, &[task_node(c)]).is_err());
    assert!(set_task_deps(&mut plan, a, &[task_node(a)]).is_err());
    assert!(plan.tasks()[&a].dependencies().is_empty());
}
// }}}

// a_draft_is_checked_for_loops_without_changing_the_plan {{{
#[test]
fn a_draft_is_checked_for_loops_without_changing_the_plan() {
    let mut plan = new_plan();
    let (a, b) = (
        add_task(&mut plan, Parent::Plan),
        add_task(&mut plan, Parent::Plan),
    );
    set_task_deps(&mut plan, b, &[task_node(a)]).unwrap();
    let group = add_group(&mut plan, Parent::Plan);
    let inner = add_group(&mut plan, Parent::Node(group));
    // a waiting for b, which waits for a
    assert!(plan.would_loop(&[(task_node(a), Parent::Plan, vec![task_node(b)])]));
    assert!(!plan.would_loop(&[(task_node(b), Parent::Plan, vec![])]));
    // the same, made by letting b go of a first is fine
    assert!(!plan.would_loop(&[
        (task_node(a), Parent::Plan, vec![task_node(b)]),
        (task_node(b), Parent::Plan, vec![]),
    ]));
    // a group inside its own subgroup, and a new item between a and b both ways round
    assert!(plan.would_loop(&[(group_node(group), Parent::Node(inner), vec![])]));
    let new = PlanNode::Task(Uuid::nil());
    assert!(plan.would_loop(&[
        (new, Parent::Plan, vec![task_node(b)]),
        (task_node(a), Parent::Plan, vec![new]),
    ]));
    assert!(!plan.would_loop(&[(new, Parent::Node(inner), vec![task_node(b)])]));
    // nothing changed
    assert_eq!(plan.tasks()[&a].dependencies(), &[] as &[PlanNode]);
}
// }}}

// group_end_waits_on_members {{{
#[test]
fn group_end_waits_on_members() {
    let mut plan = new_plan();
    let group = add_group(&mut plan, Parent::Plan);
    let member = add_task(&mut plan, Parent::Node(group));
    let outside = add_task(&mut plan, Parent::Plan);

    // a member cannot wait on the end of its own group
    assert!(set_task_deps(&mut plan, member, &[group_node(group)]).is_err());
    // the group can wait on outside items, which then cannot wait on it back
    let patch = TaskGroupPatch {
        id: group,
        dependencies: Some(depend(&[task_node(outside)])),
        ..Default::default()
    };
    plan.apply_update(PlanUpdate::TaskGroup(Crud::Update(patch)))
        .unwrap();
    // a member with no dependencies begins when the group does, so it is behind the group too
    assert!(set_task_deps(&mut plan, outside, &[task_node(member)]).is_err());
    assert!(set_task_deps(&mut plan, outside, &[group_node(group)]).is_err());
    // moving a dependent of the group end into the group is also a cycle
    let dependent = add_task(&mut plan, Parent::Plan);
    set_task_deps(&mut plan, dependent, &[group_node(group)]).unwrap();
    assert!(set_task_parent(&mut plan, dependent, Parent::Node(group)).is_err());
    assert_eq!(plan.tasks()[&dependent].parent(), Parent::Plan);
}
// }}}

// members_anchor_to_group_start {{{
#[test]
fn members_anchor_to_group_start() {
    let mut plan = new_plan();
    let group = add_group(&mut plan, Parent::Plan);
    let member = add_task(&mut plan, Parent::Node(group));

    // the group start cannot wait on a member that anchors to it
    let patch = TaskGroupPatch {
        id: group,
        dependencies: Some(depend(&[task_node(member)])),
        ..Default::default()
    };
    let update = PlanUpdate::TaskGroup(Crud::Update(patch));
    assert!(plan.apply_update(update).is_err());
}
// }}}

// referenced_items_cannot_be_removed {{{
#[test]
fn referenced_items_cannot_be_removed() {
    let mut plan = new_plan();
    let (a, b) = (
        add_task(&mut plan, Parent::Plan),
        add_task(&mut plan, Parent::Plan),
    );
    set_task_deps(&mut plan, b, &[task_node(a)]).unwrap();
    assert!(remove_task(&mut plan, a).is_err());
    set_task_deps(&mut plan, b, &[]).unwrap();
    remove_task(&mut plan, a).unwrap();
}
// }}}

// simplification {{{
/// Sets the dependencies, then applies what simplifying leaves to do, returning the update's items
fn set_and_simplify(plan: &mut Plan, id: Uuid, deps: Vec<PlanNode>) -> Vec<PlanNode> {
    let patch = TaskPatch {
        dependencies: Some(deps),
        ..task_patch(id)
    };
    let update = PlanUpdate::Task(Crud::Update(patch));
    let extra = {
        plan.apply_update(update.clone()).unwrap();
        plan.simplifications(&update)
    };
    let changed = extra.iter().filter_map(|u| u.rewires()).collect();
    for u in extra {
        plan.apply_update(u).unwrap();
    }
    changed
}

fn task_deps(plan: &Plan, id: Uuid) -> Vec<PlanNode> {
    plan.tasks()[&id].dependencies().clone()
}

#[test]
fn a_dependency_a_chain_implies_is_dropped() {
    let mut plan = new_plan();
    let (a, b, c) = (
        add_task(&mut plan, Parent::Plan),
        add_task(&mut plan, Parent::Plan),
        add_task(&mut plan, Parent::Plan),
    );
    let on = |id| PlanNode::Task(id);
    set_and_simplify(&mut plan, b, vec![on(a)]);
    // a to c is implied by a to b to c
    let changed = set_and_simplify(&mut plan, c, vec![on(a), on(b)]);
    assert_eq!(changed, [PlanNode::Task(c)]);
    assert_eq!(task_deps(&plan, c), [on(b)]);
}

#[test]
fn a_new_link_makes_dependents_redundant_too() {
    let mut plan = new_plan();
    let ids: Vec<Uuid> = (0..3).map(|_| add_task(&mut plan, Parent::Plan)).collect();
    let (a, b, c) = (ids[0], ids[1], ids[2]);
    let on = |id| PlanNode::Task(id);
    set_and_simplify(&mut plan, c, vec![on(a), on(b)]);
    assert_eq!(task_deps(&plan, c).len(), 2);
    // b now waits on a, so c waiting on a as well says nothing new
    set_and_simplify(&mut plan, b, vec![on(a)]);
    assert_eq!(task_deps(&plan, c), [on(b)]);
}

#[test]
fn what_the_start_of_the_parent_already_waits_for_is_dropped() {
    let mut plan = new_plan();
    let before = add_task(&mut plan, Parent::Plan);
    let group = add_group(&mut plan, Parent::Plan);
    let on = |id| PlanNode::Task(id);
    plan.apply_update(PlanUpdate::set_dependencies(
        PlanNode::TaskGroup(group),
        vec![on(before)],
    ))
    .unwrap();
    // a member waits for its group to start, and the group for `before`
    let member = add_task(&mut plan, Parent::Node(group));
    set_and_simplify(&mut plan, member, vec![on(before)]);
    assert!(task_deps(&plan, member).is_empty());
}
// }}}

// removal {{{
fn remove_through(plan: &mut Plan, node: PlanNode) {
    for update in plan.removal(node) {
        plan.apply_update(update).unwrap();
    }
}

fn defaults(
    before: Option<Vec<PlanNode>>,
    after: Option<Vec<PlanNode>>,
    group: Option<Option<Uuid>>,
) -> PlanUpdate {
    PlanUpdate::SchedulerData(PlanSchedulerDataPatch {
        default_dependencies: before,
        default_dependents: after,
        default_group: group,
        ..Default::default()
    })
}

#[test]
fn default_dependencies_must_exist_and_not_loop() {
    let mut plan = new_plan();
    let a = PlanNode::Task(add_task(&mut plan, Parent::Plan));
    let b = PlanNode::Task(add_task(&mut plan, Parent::Plan));
    plan.apply_update(PlanUpdate::set_dependencies(b, vec![a]))
        .unwrap();
    let ghost = PlanNode::Task(Uuid::new_v4());
    assert!(
        plan.apply_update(defaults(Some(vec![ghost]), None, None))
            .is_err()
    );
    assert!(
        plan.apply_update(defaults(None, None, Some(Some(Uuid::new_v4()))))
            .is_err()
    );
    // the same item on both sides, or b after the new item while a waits for it
    assert!(
        plan.apply_update(defaults(Some(vec![a]), Some(vec![a]), None))
            .is_err()
    );
    assert!(
        plan.apply_update(defaults(Some(vec![b]), Some(vec![a]), None))
            .is_err()
    );
    plan.apply_update(defaults(Some(vec![a, a]), None, None))
        .unwrap();
    assert_eq!(plan.scheduler_data().default_dependencies(), &[a]);
    // once the plan makes the lists loop, nothing can be added but items can be taken off
    let c = PlanNode::Task(add_task(&mut plan, Parent::Plan));
    plan.apply_update(defaults(None, Some(vec![c]), None))
        .unwrap();
    plan.apply_update(PlanUpdate::set_dependencies(a, vec![c]))
        .unwrap();
    assert!(
        plan.apply_update(defaults(Some(vec![a, b]), None, None))
            .is_err()
    );
    plan.apply_update(defaults(Some(vec![]), None, None))
        .unwrap();
    // the probe used for the check is not kept
    assert_eq!(plan.milestones().len(), 0);
}

#[test]
fn the_default_group_cannot_be_waited_for_by_its_own_members() {
    let mut plan = new_plan();
    let group = add_group(&mut plan, Parent::Plan);
    let g = PlanNode::TaskGroup(group);
    assert!(
        plan.apply_update(defaults(Some(vec![g]), None, Some(Some(group))))
            .is_err()
    );
    plan.apply_update(defaults(None, None, Some(Some(group))))
        .unwrap();
    assert_eq!(plan.scheduler_data().default_parent(), Parent::Node(group));
}

#[test]
fn deleting_an_item_takes_it_off_the_defaults() {
    let mut plan = new_plan();
    let a = PlanNode::Task(add_task(&mut plan, Parent::Plan));
    let b = PlanNode::Task(add_task(&mut plan, Parent::Plan));
    let group = add_group(&mut plan, Parent::Plan);
    plan.apply_update(defaults(Some(vec![a]), Some(vec![b]), Some(Some(group))))
        .unwrap();
    plan.apply_update(PlanUpdate::Task(Crud::Remove(a.id())))
        .unwrap();
    remove_through(&mut plan, b);
    plan.apply_update(PlanUpdate::TaskGroup(Crud::Remove(group)))
        .unwrap();
    let data = plan.scheduler_data();
    assert!(data.default_dependencies().is_empty() && data.default_dependents().is_empty());
    assert_eq!(data.default_group(), None);
}

#[test]
fn an_old_default_start_becomes_the_first_default_dependency() {
    let mut plan = new_plan();
    let a = PlanNode::Task(add_task(&mut plan, Parent::Plan));
    let old = PlanSchedulerDataPatch {
        default_start: Some(Some(a)),
        ..Default::default()
    };
    plan.apply_update(PlanUpdate::SchedulerData(old)).unwrap();
    assert_eq!(plan.scheduler_data().default_dependencies(), &[a]);
}

#[test]
fn removing_an_item_joins_what_was_before_to_what_was_after() {
    let mut plan = new_plan();
    let ids: Vec<Uuid> = (0..4).map(|_| add_task(&mut plan, Parent::Plan)).collect();
    let (a, b, c, d) = (ids[0], ids[1], ids[2], ids[3]);
    let on = task_node;
    plan.apply_update(PlanUpdate::set_dependencies(PlanNode::Task(b), vec![on(a)]))
        .unwrap();
    plan.apply_update(PlanUpdate::set_dependencies(PlanNode::Task(c), vec![on(b)]))
        .unwrap();
    plan.apply_update(PlanUpdate::set_dependencies(PlanNode::Task(d), vec![on(b)]))
        .unwrap();
    remove_through(&mut plan, PlanNode::Task(b));
    assert!(!plan.tasks().contains_key(&b));
    assert_eq!(plan.tasks()[&c].dependencies(), &[on(a)]);
    assert_eq!(plan.tasks()[&d].dependencies(), &[on(a)]);
}

#[test]
fn removing_a_group_moves_its_members_up_and_what_waited_on_it_waits_on_them() {
    let mut plan = new_plan();
    let before = add_task(&mut plan, Parent::Plan);
    let group = add_group(&mut plan, Parent::Plan);
    plan.apply_update(PlanUpdate::set_dependencies(
        PlanNode::TaskGroup(group),
        vec![task_node(before)],
    ))
    .unwrap();
    let (m1, m2) = (
        add_task(&mut plan, Parent::Node(group)),
        add_task(&mut plan, Parent::Node(group)),
    );
    set_task_deps(&mut plan, m2, &[task_node(m1)]).unwrap();
    let after = add_task(&mut plan, Parent::Plan);
    set_task_deps(&mut plan, after, &[group_node(group)]).unwrap();

    remove_through(&mut plan, PlanNode::TaskGroup(group));
    assert!(plan.task_groups().is_empty());
    assert_eq!(plan.tasks()[&m1].parent(), Parent::Plan);
    // the start of the group was the end of the first task
    assert_eq!(plan.tasks()[&m1].dependencies(), &[task_node(before)]);
    assert_eq!(plan.tasks()[&m2].dependencies(), &[task_node(m1)]);
    let mut waits: Vec<_> = plan.tasks()[&after].dependencies().to_vec();
    waits.sort_by_key(|n| format!("{n:?}"));
    let mut members = vec![task_node(m1), task_node(m2)];
    members.sort_by_key(|n| format!("{n:?}"));
    assert_eq!(waits, members);
}

#[test]
fn removing_items_in_a_row_joins_what_was_before_them_to_what_was_after() {
    let mut plan = new_plan();
    let ids: Vec<Uuid> = (0..4).map(|_| add_task(&mut plan, Parent::Plan)).collect();
    let (x, a, b, y) = (ids[0], ids[1], ids[2], ids[3]);
    set_task_deps(&mut plan, a, &[task_node(x)]).unwrap();
    set_task_deps(&mut plan, b, &[task_node(a)]).unwrap();
    set_task_deps(&mut plan, y, &[task_node(b)]).unwrap();
    // each worked out on its own would rejoin y to a, which goes too
    for update in plan.removal_all(&[task_node(a), task_node(b)]) {
        plan.apply_update(update).unwrap();
    }
    assert!(!plan.tasks().contains_key(&a) && !plan.tasks().contains_key(&b));
    assert_eq!(plan.tasks()[&y].dependencies(), &[task_node(x)]);
}
// }}}

// moving {{{
mod moving {
    use plinko::planner::plan_update::PlanUpdate;
    use plinko::{
        common::{crud::Crud, short_id::ShortId},
        planner::items::{
            dependency::PlanNode, parent::Parent, task::NewTask, task_group::NewTaskGroup,
        },
        planner::plan::*,
    };
    use uuid::Uuid;

    fn plan() -> Plan {
        Plan::from(NewPlan {
            id: ShortId::new(),
            name: "P".to_string(),
        })
    }

    fn task(plan: &mut Plan) -> Uuid {
        let id = Uuid::new_v4();
        let new = NewTask {
            id,
            name: "T".to_string(),
            parent: Parent::Plan,
        };
        plan.apply_update(PlanUpdate::Task(Crud::Add(new))).unwrap();
        id
    }

    fn on(id: Uuid) -> PlanNode {
        PlanNode::Task(id)
    }

    fn apply(plan: &mut Plan, updates: Vec<PlanUpdate>) {
        for u in updates {
            plan.apply_update(u).unwrap();
        }
    }

    #[test]
    fn into_and_out_of_a_group_carry_the_dependencies() {
        let mut plan = plan();
        let (before, x, after) = (task(&mut plan), task(&mut plan), task(&mut plan));
        let group = Uuid::new_v4();
        let new = NewTaskGroup {
            id: group,
            name: "G".to_string(),
            parent: Parent::Plan,
        };
        plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
            .unwrap();
        let set = |plan: &mut Plan, id, deps| {
            plan.apply_update(PlanUpdate::set_dependencies(PlanNode::Task(id), deps))
                .unwrap();
        };
        set(&mut plan, x, vec![on(before)]);
        set(&mut plan, after, vec![on(x)]);

        let into = plan.moving(PlanNode::Task(x), Parent::Node(group)).unwrap();
        apply(&mut plan, into);
        let group_node = PlanNode::TaskGroup(group);
        assert_eq!(plan.task_groups()[&group].dependencies(), &vec![on(before)]);
        assert!(plan.tasks()[&x].dependencies().is_empty());
        assert_eq!(plan.tasks()[&after].dependencies(), &vec![group_node]);

        let out = plan.moving(PlanNode::Task(x), Parent::Plan).unwrap();
        apply(&mut plan, out);
        assert_eq!(plan.tasks()[&x].parent(), Parent::Plan);
        assert_eq!(plan.tasks()[&x].dependencies(), &vec![on(before)]);
    }

    #[test]
    fn items_moved_together_keep_the_links_between_them() {
        let mut plan = plan();
        let (before, x, y, after) = (
            task(&mut plan),
            task(&mut plan),
            task(&mut plan),
            task(&mut plan),
        );
        let group = Uuid::new_v4();
        let new = NewTaskGroup {
            id: group,
            name: "G".to_string(),
            parent: Parent::Plan,
        };
        plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
            .unwrap();
        let set = |plan: &mut Plan, id, deps| {
            plan.apply_update(PlanUpdate::set_dependencies(PlanNode::Task(id), deps))
                .unwrap();
        };
        // before, then x, then y, then after
        set(&mut plan, x, vec![on(before)]);
        set(&mut plan, y, vec![on(x)]);
        set(&mut plan, after, vec![on(y)]);

        let (updates, failed) = plan.moving_all(&[on(x), on(y)], Parent::Node(group));
        assert!(failed.is_empty());
        apply(&mut plan, updates);
        let group_node = PlanNode::TaskGroup(group);
        assert_eq!(plan.tasks()[&x].parent(), Parent::Node(group));
        assert_eq!(plan.tasks()[&y].parent(), Parent::Node(group));
        // y still waits on x inside, the group on what was before, and after on the group
        assert!(plan.tasks()[&x].dependencies().is_empty());
        assert_eq!(plan.tasks()[&y].dependencies(), &vec![on(x)]);
        assert_eq!(plan.task_groups()[&group].dependencies(), &vec![on(before)]);
        assert_eq!(plan.tasks()[&after].dependencies(), &vec![group_node]);
        // what waits on the group, moved into it, stops waiting on it
        let (updates, failed) = plan.moving_all(&[on(after)], Parent::Node(group));
        assert!(failed.is_empty());
        apply(&mut plan, updates);
        assert!(plan.tasks()[&after].dependencies().is_empty());
        // and a group cannot be moved in with them into itself
        let (_, failed) = plan.moving_all(&[group_node, on(before)], Parent::Node(group));
        assert_eq!(failed.len(), 1);
    }

    #[test]
    fn a_group_cannot_move_into_itself() {
        let mut plan = plan();
        let group = Uuid::new_v4();
        let new = NewTaskGroup {
            id: group,
            name: "G".to_string(),
            parent: Parent::Plan,
        };
        plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
            .unwrap();
        assert!(
            plan.moving(PlanNode::TaskGroup(group), Parent::Node(group))
                .is_err()
        );
    }
}
// }}}
