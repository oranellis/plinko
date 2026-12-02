// modules{{{
use std::collections::HashMap;

use uuid::Uuid;

use crate::{
    common::error::PlinkoResult,
    planner::items::{
        dependency::{PlanNode, PlanNodeType},
        milestone::{Milestone, MilestonePatch, NewMilestone},
        parent::Parent,
        plan_buffer::{NewPlanBuffer, PlanBuffer, PlanBufferPatch},
        plan_delay::{NewPlanDelay, PlanDelay, PlanDelayPatch},
        task::{NewTask, Task, TaskPatch, Worker},
        task_group::{NewTaskGroup, TaskGroup, TaskGroupPatch},
    },
    planner::plan::Plan,
    planner::resources::{
        affinity::{Affinity, AffinityPatch, NewAffinity},
        target::{NewTarget, Target, TargetPatch},
        user::{NewPlanUser, PlanUserData, PlanUserDataPatch},
    },
    traits::entity::Entity,
};
// }}}

pub trait AbstractPlanNode {
    fn id(&self) -> Uuid;
    fn parent(&self) -> Parent;
    fn dependencies(&self) -> &[PlanNode];
    fn node_type(&self) -> PlanNodeType;
}

pub trait PlanItem: Entity<Plan> + AbstractPlanNode {
    fn node(id: Uuid) -> PlanNode;
    fn workers(&self) -> Vec<Worker> {
        Vec::new()
    }
    fn affinities(&self) -> Vec<Uuid> {
        Vec::new()
    }
}

// plan_item {{{
macro_rules! plan_item {
    ($ty:ident, $node:ident, $new:ty, $patch:ty, $field:ident
     $(, workers: $workers:expr, affinities: $affinities:expr)?) => {
        impl Entity<Plan> for $ty {
            type New = $new;
            type Patch = $patch;

            fn entities(plan: &Plan) -> &HashMap<Uuid, Self> {
                &plan.$field
            }
            fn entities_mut(plan: &mut Plan) -> &mut HashMap<Uuid, Self> {
                &mut plan.$field
            }
            fn validate(plan: &Plan, id: Uuid) -> PlinkoResult<()> {
                plan.validate_item::<Self>(id)
            }
            fn in_use(plan: &Plan, id: Uuid) -> bool {
                plan.node_in_use(PlanNode::$node(id))
            }
        }

        impl AbstractPlanNode for $ty {
            fn id(&self) -> Uuid {
                *$ty::id(self)
            }
            fn parent(&self) -> Parent {
                $ty::parent(self)
            }
            fn dependencies(&self) -> &[PlanNode] {
                $ty::dependencies(self)
            }
            fn node_type(&self) -> PlanNodeType {
                PlanNodeType::$node
            }
        }

        impl PlanItem for $ty {
            fn node(id: Uuid) -> PlanNode {
                PlanNode::$node(id)
            }
            $(fn workers(&self) -> Vec<Worker> {
                $workers(self)
            }
            fn affinities(&self) -> Vec<Uuid> {
                $affinities(self)
            }
)?
        }
    };
}

plan_item!(Task, Task, NewTask, TaskPatch, tasks,
    workers: |t: &Task| t.allocations().iter().map(|a| a.worker.clone()).collect(),
    affinities: |t: &Task| t.affinities().ids().collect());
plan_item!(
    Milestone,
    Milestone,
    NewMilestone,
    MilestonePatch,
    milestones
);
plan_item!(PlanBuffer, PlanBuffer, NewPlanBuffer, PlanBufferPatch, plan_buffers,
    workers: |_: &PlanBuffer| Vec::new(),
    affinities: |i: &PlanBuffer| i.affinities().ids().collect());
plan_item!(PlanDelay, PlanDelay, NewPlanDelay, PlanDelayPatch, plan_delays,
    workers: |_: &PlanDelay| Vec::new(),
    affinities: |i: &PlanDelay| i.affinities().ids().collect());
plan_item!(
    TaskGroup,
    TaskGroup,
    NewTaskGroup,
    TaskGroupPatch,
    task_groups
);
// }}}

// impl Entity for PlanUserData {{{
impl Entity<Plan> for PlanUserData {
    type New = NewPlanUser;
    type Patch = PlanUserDataPatch;

    fn entities(plan: &Plan) -> &HashMap<Uuid, Self> {
        &plan.users
    }
    fn entities_mut(plan: &mut Plan) -> &mut HashMap<Uuid, Self> {
        &mut plan.users
    }
    fn in_use(plan: &Plan, id: Uuid) -> bool {
        // only before their work is handed to placeholders, which leaving does first
        plan.worker_in_use(Worker::User(id))
    }
}
// }}}

// impl Entity for Affinity {{{
impl Entity<Plan> for Affinity {
    type New = NewAffinity;
    type Patch = AffinityPatch;

    fn entities(plan: &Plan) -> &HashMap<Uuid, Self> {
        &plan.affinities
    }
    fn entities_mut(plan: &mut Plan) -> &mut HashMap<Uuid, Self> {
        &mut plan.affinities
    }
    fn in_use(plan: &Plan, id: Uuid) -> bool {
        let uses = |items: Vec<Vec<Uuid>>| items.iter().any(|a| a.contains(&id));
        uses(plan.tasks.values().map(PlanItem::affinities).collect())
            || uses(
                plan.plan_buffers
                    .values()
                    .map(PlanItem::affinities)
                    .collect(),
            )
            || uses(
                plan.plan_delays
                    .values()
                    .map(PlanItem::affinities)
                    .collect(),
            )
    }
}
// }}}

// impl Entity for Target {{{
impl Entity<Plan> for Target {
    type New = NewTarget;
    type Patch = TargetPatch;

    fn entities(plan: &Plan) -> &HashMap<Uuid, Self> {
        &plan.targets
    }
    fn entities_mut(plan: &mut Plan) -> &mut HashMap<Uuid, Self> {
        &mut plan.targets
    }
    fn validate(plan: &Plan, id: Uuid) -> PlinkoResult<()> {
        plan.ensure_node_exists(&plan.targets[&id].node())
    }
}
// }}}

// impl Plan {{{
impl Plan {
    /// The items directly inside each task group, by its id
    pub(crate) fn members_by_group(&self) -> HashMap<Uuid, Vec<PlanNode>> {
        fn collect<T: PlanItem>(plan: &Plan, members: &mut HashMap<Uuid, Vec<PlanNode>>) {
            for (id, item) in T::entities(plan) {
                if let Parent::Node(group) = item.parent() {
                    members.entry(group).or_default().push(T::node(*id));
                }
            }
        }
        let mut members = HashMap::new();
        collect::<Task>(self, &mut members);
        collect::<Milestone>(self, &mut members);
        collect::<PlanBuffer>(self, &mut members);
        collect::<PlanDelay>(self, &mut members);
        collect::<TaskGroup>(self, &mut members);
        members
    }

    pub fn node(&self, id: &Uuid) -> Option<&dyn AbstractPlanNode> {
        let node: Option<&dyn AbstractPlanNode> = self
            .tasks
            .get(id)
            .map(|n| n as &dyn AbstractPlanNode)
            .or_else(|| self.task_groups.get(id).map(|n| n as &dyn AbstractPlanNode))
            .or_else(|| self.milestones.get(id).map(|n| n as &dyn AbstractPlanNode))
            .or_else(|| {
                self.plan_buffers
                    .get(id)
                    .map(|n| n as &dyn AbstractPlanNode)
            })
            .or_else(|| self.plan_delays.get(id).map(|n| n as &dyn AbstractPlanNode));
        node
    }
}
// }}}
