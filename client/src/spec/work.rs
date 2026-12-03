//! Work in plans that requirements list: how far along it is, and, from the plan's side, which
//! requirements list an item or a group it is in.

// modules {{{
use plinko::{
    common::short_id::ShortId,
    multitenancy::tenant::Tenant,
    planner::{
        items::{dependency::PlanNode, parent::Parent, task::Status},
        plan::Plan,
    },
    requirements::block::{self, Work},
};
use uuid::Uuid;

use crate::{model, ui::Choice};
// }}}

/// How a listed item of work stands
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorkState {
    pub work: Work,
    pub plan: String,
    pub name: String,
    /// `None` in a plan you do not see
    pub status: Option<String>,
    pub done: bool,
}

/// The node an id is in its plan
pub fn node_of(plan: &Plan, id: Uuid) -> Option<PlanNode> {
    if plan.tasks().contains_key(&id) {
        Some(PlanNode::Task(id))
    } else if plan.milestones().contains_key(&id) {
        Some(PlanNode::Milestone(id))
    } else if plan.task_groups().contains_key(&id) {
        Some(PlanNode::TaskGroup(id))
    } else if plan.plan_buffers().contains_key(&id) {
        Some(PlanNode::PlanBuffer(id))
    } else if plan.plan_delays().contains_key(&id) {
        Some(PlanNode::PlanDelay(id))
    } else {
        None
    }
}

/// Every task inside a group, however deep
fn tasks_in(plan: &Plan, group: Uuid) -> Vec<Uuid> {
    plan.tasks()
        .iter()
        .filter(|(_, task)| {
            let mut at = task.parent();
            let mut steps = 0;
            while let Parent::Node(id) = at {
                if id == group {
                    return true;
                }
                steps += 1;
                if steps > 64 {
                    break;
                }
                at = plan
                    .task_groups()
                    .get(&id)
                    .map_or(Parent::Plan, |g| g.parent());
            }
            false
        })
        .map(|(id, _)| *id)
        .collect()
}

fn finished(status: Status) -> bool {
    matches!(status, Status::Completed | Status::Dropped)
}

pub fn state(tenant: &Tenant, work: Work) -> WorkState {
    let Some(plan) = tenant.plans().get(&work.plan) else {
        return WorkState {
            work,
            plan: String::new(),
            name: "In a plan you do not see".to_string(),
            status: None,
            done: false,
        };
    };
    let node = node_of(plan, work.node);
    let name = node.map_or_else(|| "Missing".to_string(), |n| model::node_name(plan, n));
    let (status, done) = match node {
        Some(PlanNode::Task(id)) => {
            let status = plan.tasks()[&id].persistent_state().status;
            let label = crate::context::STATUSES
                .iter()
                .find(|s| s.0 == status)
                .map_or("", |s| s.1);
            (Some(label.to_string()), finished(status))
        }
        Some(PlanNode::Milestone(id)) => {
            let reached = plan.milestones()[&id]
                .persistent_state()
                .actual_date
                .is_some();
            let label = if reached { "Reached" } else { "Not reached" };
            (Some(label.to_string()), reached)
        }
        Some(PlanNode::TaskGroup(id)) => {
            let tasks = tasks_in(plan, id);
            let done = tasks
                .iter()
                .filter(|t| finished(plan.tasks()[t].persistent_state().status))
                .count();
            (Some(format!("{done}/{}", tasks.len())), done == tasks.len())
        }
        _ => (Some(String::new()), true),
    };
    WorkState {
        work,
        plan: plan.name().to_string(),
        name,
        status,
        done,
    }
}

/// Everything in the plans you see that a requirement can list, as "Plan › Item"
pub fn choices(tenant: &Tenant) -> Vec<Choice> {
    let mut all: Vec<Choice> = tenant
        .plans()
        .iter()
        .flat_map(|(id, plan)| {
            model::nodes(plan).into_iter().map(move |node| {
                let label = format!("{} › {}", plan.name(), model::node_name(plan, node));
                Choice::new(format!("{id}:{}", node.id()), label, "")
            })
        })
        .collect();
    all.sort_by(|a, b| a.label.cmp(&b.label));
    all
}

/// A choice's work
pub fn parse(value: &str) -> Option<Work> {
    let (plan, node) = value.split_once(':')?;
    Some(Work {
        plan: ShortId::from_str_checked(plan).ok()?,
        node: node.parse().ok()?,
    })
}

/// A requirement that lists an item, or a group it is in
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Listed {
    pub spec: ShortId,
    pub requirement: Uuid,
    pub key: String,
    pub statement: String,
    /// The group of the item that it lists, if not the item itself
    pub through: Option<String>,
    /// In what shows it complete, rather than its information
    pub evidence: bool,
}

/// The requirements in the specs you see that list `node`, or a group it is in
pub fn listing(tenant: &Tenant, plan: ShortId, node: Uuid) -> Vec<Listed> {
    let Some(p) = tenant.plans().get(&plan) else {
        return Vec::new();
    };
    // the item, then each group around it
    let mut chain = vec![(node, None)];
    let mut at = node_of(p, node).map_or(Parent::Plan, |n| model::parent_of(p, n));
    while let Parent::Node(group) = at {
        if chain.iter().any(|(id, _)| *id == group) {
            break;
        }
        chain.push((group, Some(model::node_name(p, PlanNode::TaskGroup(group)))));
        at = p
            .task_groups()
            .get(&group)
            .map_or(Parent::Plan, |g| g.parent());
    }
    let mut found = Vec::new();
    for spec in tenant.specs().values() {
        for requirement in spec.requirements().values() {
            for (blocks, evidence) in [(requirement.info(), false), (requirement.evidence(), true)]
            {
                let listed: Vec<Work> = block::work(blocks).collect();
                let hit = chain
                    .iter()
                    .find(|(id, _)| listed.contains(&Work { plan, node: *id }));
                if let Some((_, through)) = hit {
                    found.push(Listed {
                        spec: *spec.id(),
                        requirement: requirement.id(),
                        key: requirement.key().to_string(),
                        statement: requirement.statement().to_string(),
                        through: through.clone(),
                        evidence,
                    });
                }
            }
        }
    }
    found.sort_by(|a, b| (&a.key, a.evidence).cmp(&(&b.key, b.evidence)));
    found.dedup_by(|a, b| a.requirement == b.requirement);
    found
}
