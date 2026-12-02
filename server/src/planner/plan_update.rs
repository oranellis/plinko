// modules{{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    availability::rule_set::RuleSetUpdate,
    availability::workload::Workload,
    common::crud::Crud,
    planner::items::{
        dependency::PlanNode,
        milestone::{MilestonePatch, NewMilestone},
        parent::Parent,
        plan_buffer::{NewPlanBuffer, PlanBufferPatch},
        plan_delay::{NewPlanDelay, PlanDelayPatch},
        task::{NewTask, TaskPatch},
        task_group::{NewTaskGroup, TaskGroupPatch},
    },
    planner::plan::PlanSchedulerDataPatch,
    planner::resources::{
        affinity::{AffinityPatch, NewAffinity},
        data_block::{DataBlockPatch, NewDataBlock},
        target::{NewTarget, TargetPatch},
        user::{NewPlanUser, PlanUserDataPatch},
    },
};
// }}}

#[derive(Clone, Serialize, Deserialize)]
pub enum PlanUpdate {
    Task(Crud<NewTask, TaskPatch>),
    TaskGroup(Crud<NewTaskGroup, TaskGroupPatch>),
    Milestone(Crud<NewMilestone, MilestonePatch>),
    PlanBuffer(Crud<NewPlanBuffer, PlanBufferPatch>),
    PlanDelay(Crud<NewPlanDelay, PlanDelayPatch>),
    User(Crud<NewPlanUser, PlanUserDataPatch>),
    /// Takes in a tenant group, its people and those of the groups below it, or stops
    Group(Uuid, bool),
    Target(Crud<NewTarget, TargetPatch>),
    Affinity(Crud<NewAffinity, AffinityPatch>),
    AffinityRules(Uuid, RuleSetUpdate<bool>),
    /// Data blocks on a task, milestone or task group
    Data(PlanNode, Crud<NewDataBlock, DataBlockPatch>),
    /// The description of a task, milestone or task group, `None` to clear it
    Describe(PlanNode, Option<String>),
    Availability(RuleSetUpdate<Workload>),
    SchedulerData(PlanSchedulerDataPatch),
    /// Shows the plan to everyone in the tenant, or only to its people
    Public(bool),
    /// Uses the plan's own hours, or the tenant's, keeping its own for later
    OwnHours(bool),
    /// Replaces the plan's own hours with a copy of the tenant's
    ResetHours,
}

// impl PlanUpdate {{{
impl PlanUpdate {
    /// Adds someone by name, or keeps someone in through a group without it
    pub fn join(user: Uuid) -> Self {
        Self::User(Crud::Add(NewPlanUser { id: user }))
    }

    /// Takes someone off by name, which ends their place unless a group gives them one
    pub fn leave(user: Uuid) -> Self {
        Self::User(Crud::Remove(user))
    }

    pub fn set_dependencies(node: PlanNode, dependencies: Vec<PlanNode>) -> Self {
        Self::rewire(node, None, Some(dependencies))
    }

    pub fn rewire(
        node: PlanNode,
        parent: Option<Parent>,
        dependencies: Option<Vec<PlanNode>>,
    ) -> Self {
        match node {
            PlanNode::Task(id) => PlanUpdate::Task(Crud::Update(TaskPatch {
                id,
                parent,
                dependencies,
                ..Default::default()
            })),
            PlanNode::Milestone(id) => PlanUpdate::Milestone(Crud::Update(MilestonePatch {
                id,
                parent,
                dependencies,
                ..Default::default()
            })),
            PlanNode::PlanBuffer(id) => PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch {
                id,
                parent,
                dependencies,
                ..Default::default()
            })),
            PlanNode::PlanDelay(id) => PlanUpdate::PlanDelay(Crud::Update(PlanDelayPatch {
                id,
                parent,
                dependencies,
                ..Default::default()
            })),
            PlanNode::TaskGroup(id) => PlanUpdate::TaskGroup(Crud::Update(TaskGroupPatch {
                id,
                dependencies,
                parent,
                ..Default::default()
            })),
        }
    }

    /// Only applies once nothing refers to the item, see `Plan::removal`
    pub fn remove(node: PlanNode) -> Self {
        match node {
            PlanNode::Task(id) => PlanUpdate::Task(Crud::Remove(id)),
            PlanNode::Milestone(id) => PlanUpdate::Milestone(Crud::Remove(id)),
            PlanNode::PlanBuffer(id) => PlanUpdate::PlanBuffer(Crud::Remove(id)),
            PlanNode::PlanDelay(id) => PlanUpdate::PlanDelay(Crud::Remove(id)),
            PlanNode::TaskGroup(id) => PlanUpdate::TaskGroup(Crud::Remove(id)),
        }
    }

    pub fn rewires(&self) -> Option<PlanNode> {
        match self {
            PlanUpdate::Task(Crud::Update(p)) if p.dependencies.is_some() || p.parent.is_some() => {
                Some(PlanNode::Task(p.id))
            }
            PlanUpdate::Milestone(Crud::Update(p))
                if p.dependencies.is_some() || p.parent.is_some() =>
            {
                Some(PlanNode::Milestone(p.id))
            }
            PlanUpdate::PlanBuffer(Crud::Update(p))
                if p.dependencies.is_some() || p.parent.is_some() =>
            {
                Some(PlanNode::PlanBuffer(p.id))
            }
            PlanUpdate::PlanDelay(Crud::Update(p))
                if p.dependencies.is_some() || p.parent.is_some() =>
            {
                Some(PlanNode::PlanDelay(p.id))
            }
            PlanUpdate::TaskGroup(Crud::Update(p))
                if p.dependencies.is_some() || p.parent.is_some() =>
            {
                Some(PlanNode::TaskGroup(p.id))
            }
            _ => None,
        }
    }

    /// The item an update adds
    pub fn added(&self) -> Option<PlanNode> {
        match self {
            PlanUpdate::Task(Crud::Add(new)) => Some(PlanNode::Task(new.id)),
            PlanUpdate::TaskGroup(Crud::Add(new)) => Some(PlanNode::TaskGroup(new.id)),
            PlanUpdate::Milestone(Crud::Add(new)) => Some(PlanNode::Milestone(new.id)),
            PlanUpdate::PlanBuffer(Crud::Add(new)) => Some(PlanNode::PlanBuffer(new.id)),
            PlanUpdate::PlanDelay(Crud::Add(new)) => Some(PlanNode::PlanDelay(new.id)),
            _ => None,
        }
    }

    /// Users keep their ids, as they are existing tenant ones
    pub fn assign_ids(&mut self) {
        match self {
            PlanUpdate::Task(update) => update.assign_id(),
            PlanUpdate::TaskGroup(update) => update.assign_id(),
            PlanUpdate::Milestone(update) => update.assign_id(),
            PlanUpdate::PlanBuffer(update) => update.assign_id(),
            PlanUpdate::PlanDelay(update) => update.assign_id(),
            PlanUpdate::Target(update) => update.assign_id(),
            PlanUpdate::Affinity(update) => update.assign_id(),
            PlanUpdate::AffinityRules(_, update) => update.assign_ids(),
            PlanUpdate::Data(_, Crud::Update(patch)) => patch.assign_row_id(),
            PlanUpdate::Data(_, update) => update.assign_id(),
            PlanUpdate::Describe(..) => {}
            PlanUpdate::Availability(update) => update.assign_ids(),
            PlanUpdate::User(_)
            | PlanUpdate::Group(..)
            | PlanUpdate::SchedulerData(_)
            | PlanUpdate::Public(_)
            | PlanUpdate::OwnHours(_)
            | PlanUpdate::ResetHours => {}
        }
    }
}
// }}}
