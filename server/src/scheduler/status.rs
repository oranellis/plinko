// modules {{{
use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::{
    common::short_id::ShortId,
    multitenancy::tenant::Tenant,
    planner::items::{
        dependency::PlanNode, milestone::DerivedStatus, parent::Parent, task::Status,
    },
    planner::plan::Plan,
};
// }}}

// milestone_statuses {{{
/// Follows what each milestone depends on, not the schedule, so it is known before anything is
/// placed
pub fn milestone_statuses(plan: &Plan) -> HashMap<Uuid, DerivedStatus> {
    let mut derive = Derive {
        plan,
        done: HashMap::new(),
        active: HashMap::new(),
    };
    plan.milestones()
        .iter()
        .map(|(id, m)| {
            let parent = m.parent();
            let status = if derive.all_done(m.dependencies(), parent) {
                DerivedStatus::Completed
            } else if derive.any_active(m.dependencies(), parent) {
                DerivedStatus::InProgress
            } else {
                DerivedStatus::NotStarted
            };
            (*id, status)
        })
        .collect()
}
// }}}

// done_groups {{{
/// Groups whose members, and what they wait for, are all completed or dropped; an empty group
/// holds a place for work to come, so is never done
pub fn done_groups(plan: &Plan) -> HashSet<Uuid> {
    let mut derive = Derive {
        plan,
        done: HashMap::new(),
        active: HashMap::new(),
    };
    plan.task_groups()
        .keys()
        .copied()
        .filter(|id| !derive.members(*id).is_empty() && derive.is_done(PlanNode::TaskGroup(*id)))
        .collect()
}
// }}}

// statuses_across {{{
/// A shared milestone has happened once what it waits for in every plan has, and has started once
/// any of that has
pub fn statuses_across(tenant: &Tenant) -> HashMap<ShortId, HashMap<Uuid, DerivedStatus>> {
    let mut all: HashMap<ShortId, HashMap<Uuid, DerivedStatus>> = tenant
        .plans()
        .iter()
        .map(|(id, plan)| (*id, milestone_statuses(plan)))
        .collect();
    for (original, copies) in tenant.shared_copies() {
        let shared: Vec<_> = [original].into_iter().chain(copies).collect();
        let of = |(plan, id): &(ShortId, Uuid)| all.get(plan).and_then(|s| s.get(id)).copied();
        let each: Vec<DerivedStatus> = shared.iter().filter_map(of).collect();
        let status = if each.iter().all(|s| *s == DerivedStatus::Completed) {
            DerivedStatus::Completed
        } else if each.iter().all(|s| *s == DerivedStatus::NotStarted) {
            DerivedStatus::NotStarted
        } else {
            DerivedStatus::InProgress
        };
        for (plan, id) in shared {
            if let Some(s) = all.get_mut(&plan).and_then(|s| s.get_mut(&id)) {
                *s = status;
            }
        }
    }
    all
}
// }}}

struct Derive<'a> {
    plan: &'a Plan,
    done: HashMap<PlanNode, bool>,
    active: HashMap<PlanNode, bool>,
}

// impl Derive {{{
impl Derive<'_> {
    fn deps_of(&self, node: PlanNode) -> (&[PlanNode], Parent) {
        let plan = self.plan;
        match node {
            PlanNode::Task(id) => (plan.tasks()[&id].dependencies(), plan.tasks()[&id].parent()),
            PlanNode::Milestone(id) => {
                let m = &plan.milestones()[&id];
                (m.dependencies(), m.parent())
            }
            PlanNode::PlanBuffer(id) => {
                let b = &plan.plan_buffers()[&id];
                (b.dependencies(), b.parent())
            }
            PlanNode::PlanDelay(id) => {
                let d = &plan.plan_delays()[&id];
                (d.dependencies(), d.parent())
            }
            PlanNode::TaskGroup(id) => {
                let g = &plan.task_groups()[&id];
                (g.dependencies(), g.parent())
            }
        }
    }

    fn members(&self, group: Uuid) -> Vec<PlanNode> {
        let plan = self.plan;
        let parent = Parent::Node(group);
        let tasks = plan.tasks().values().filter(|t| t.parent() == parent);
        let milestones = plan.milestones().values().filter(|m| m.parent() == parent);
        let buffers = plan
            .plan_buffers()
            .values()
            .filter(|b| b.parent() == parent);
        let delays = plan.plan_delays().values().filter(|d| d.parent() == parent);
        let groups = plan.task_groups().values().filter(|g| g.parent() == parent);
        tasks
            .map(|t| PlanNode::Task(*t.id()))
            .chain(milestones.map(|m| PlanNode::Milestone(*m.id())))
            .chain(buffers.map(|b| PlanNode::PlanBuffer(*b.id())))
            .chain(delays.map(|d| PlanNode::PlanDelay(*d.id())))
            .chain(groups.map(|g| PlanNode::TaskGroup(*g.id())))
            .collect()
    }

    /// The dependencies of the enclosing group, if any
    fn parent_start(&self, parent: Parent) -> Option<(Vec<PlanNode>, Parent)> {
        let Parent::Node(group) = parent else {
            return None;
        };
        let (own, grandparent) = self.deps_of(PlanNode::TaskGroup(group));
        Some((own.to_vec(), grandparent))
    }

    /// Its parent's start waits count too
    fn all_done(&mut self, deps: &[PlanNode], parent: Parent) -> bool {
        let before = self.parent_start(parent);
        deps.iter().all(|n| self.is_done(*n))
            && before.is_none_or(|(own, grandparent)| self.all_done(&own, grandparent))
    }

    fn any_active(&mut self, deps: &[PlanNode], parent: Parent) -> bool {
        let before = self.parent_start(parent);
        deps.iter().any(|n| self.is_active(*n))
            || before.is_some_and(|(own, grandparent)| self.any_active(&own, grandparent))
    }

    fn is_done(&mut self, node: PlanNode) -> bool {
        if let Some(known) = self.done.get(&node) {
            return *known;
        }
        let (deps, parent) = self.deps_of(node);
        let deps = deps.to_vec();
        let done = match node {
            PlanNode::Task(id) => matches!(
                self.plan.tasks()[&id].persistent_state().status,
                Status::Completed | Status::Dropped
            ),
            PlanNode::Milestone(_) | PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => {
                self.all_done(&deps, parent)
            }
            PlanNode::TaskGroup(id) => {
                self.all_done(&deps, parent)
                    && self.members(id).into_iter().all(|m| self.is_done(m))
            }
        };
        self.done.insert(node, done);
        done
    }

    /// A task in progress reached directly or through buffers and groups; milestones do not pass
    /// it on
    fn is_active(&mut self, node: PlanNode) -> bool {
        if let Some(known) = self.active.get(&node) {
            return *known;
        }
        let (deps, parent) = self.deps_of(node);
        let deps = deps.to_vec();
        let active = match node {
            PlanNode::Task(id) => {
                self.plan.tasks()[&id].persistent_state().status == Status::InProgress
            }
            PlanNode::Milestone(_) => false,
            PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => self.any_active(&deps, parent),
            PlanNode::TaskGroup(id) => {
                self.any_active(&deps, parent)
                    || self.members(id).into_iter().any(|m| self.is_active(m))
            }
        };
        self.active.insert(node, active);
        active
    }
}
// }}}
