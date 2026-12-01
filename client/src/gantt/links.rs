//! Which dependency lines to show for the hovered item.

// modules {{{
use std::collections::HashMap;

use plinko::{
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::plan::Plan,
};

use crate::{gantt::arrange::Mark, model};
// }}}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start(PlanNode),
    End(PlanNode),
}

// Anchor supporting types {{{
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Before,
    After,
    /// On the longest chain between the selected and the hovered item
    Chain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: Anchor,
    pub to: Anchor,
    pub role: Role,
}
// }}}

// links {{{
/// Direct links only, one step either way. An item in a group with no dependencies waits for the
/// group's start; at the top level it starts with the plan, which gets no line.
pub fn links(plan: &Plan, node: Mark) -> Vec<Link> {
    let mut out = Vec::new();
    let nodes = model::nodes(plan);
    let deps = model::dependencies(plan, node);
    let ends = deps.iter().map(|before| Anchor::End(*before));
    let start = match model::parent_of(plan, node) {
        Parent::Node(group) if deps.is_empty() => Some(Anchor::Start(PlanNode::TaskGroup(group))),
        _ => None,
    };
    for from in ends.chain(start) {
        out.push(Link {
            from,
            to: Anchor::Start(node),
            role: Role::Before,
        });
    }
    for other in nodes {
        if model::dependencies(plan, other).contains(&node) {
            out.push(Link {
                from: Anchor::End(node),
                to: Anchor::Start(other),
                role: Role::After,
            });
        }
    }
    if let Some(group) = model::ends_group(plan, node) {
        out.push(Link {
            from: Anchor::End(node),
            to: Anchor::End(group),
            role: Role::After,
        });
    }
    out
}
// }}}

// chain {{{
/// The longest dependency chain between two items, in either direction
pub fn chain(plan: &Plan, a: PlanNode, b: PlanNode) -> Vec<Link> {
    // what waits on each, in the plan's order, so each step is a lookup
    let mut waiting: HashMap<PlanNode, Vec<PlanNode>> = HashMap::new();
    for node in model::nodes(plan) {
        for before in model::dependencies(plan, node) {
            waiting.entry(before).or_default().push(node);
        }
    }
    let longest = |from: PlanNode, to: PlanNode| {
        let mut known = HashMap::new();
        reach(&waiting, from, to, &mut known)?;
        let mut steps = vec![from];
        while let Some(Some((_, next))) = known.get(steps.last()?) {
            steps.push(*next);
        }
        Some(steps)
    };
    let steps = [longest(a, b), longest(b, a)]
        .into_iter()
        .flatten()
        .max_by_key(Vec::len)
        .unwrap_or_default();
    steps
        .windows(2)
        .map(|w| Link {
            from: Anchor::End(w[0]),
            to: Anchor::Start(w[1]),
            role: Role::Chain,
        })
        .collect()
}
// }}}

// reach {{{
/// The steps of the longest path from `from` to `to`, if there is one. `known` keeps, for each
/// node reached, the steps from it and the next node on that path, `None` at `to` itself.
fn reach(
    waiting: &HashMap<PlanNode, Vec<PlanNode>>,
    from: PlanNode,
    to: PlanNode,
    known: &mut HashMap<PlanNode, Option<(usize, PlanNode)>>,
) -> Option<usize> {
    if from == to {
        return Some(0);
    }
    if let Some(done) = known.get(&from) {
        return done.map(|(steps, _)| steps);
    }
    let mut best: Option<(usize, PlanNode)> = None;
    for next in waiting.get(&from).into_iter().flatten() {
        if let Some(steps) = reach(waiting, *next, to, known)
            && best.is_none_or(|(b, _)| steps + 1 > b)
        {
            best = Some((steps + 1, *next));
        }
    }
    known.insert(from, best);
    best.map(|(steps, _)| steps)
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use plinko::{
        common::{crud::Crud, short_id::ShortId},
        planner::items::{
            dependency::PlanNode,
            task::{NewTask, TaskPatch},
            task_group::NewTaskGroup,
        },
        planner::{plan::NewPlan, plan_update::PlanUpdate},
    };
    use uuid::Uuid;

    use super::*;

    fn task(plan: &mut Plan, id: u128, parent: Parent, on: &[PlanNode]) -> PlanNode {
        let id = Uuid::from_u128(id);
        let new = NewTask {
            id,
            name: "T".to_string(),
            parent,
        };
        plan.apply_update(PlanUpdate::Task(Crud::Add(new))).unwrap();
        let patch = TaskPatch {
            id,
            dependencies: Some(on.to_vec()),
            ..Default::default()
        };
        plan.apply_update(PlanUpdate::Task(Crud::Update(patch)))
            .unwrap();
        PlanNode::Task(id)
    }

    fn new_plan() -> Plan {
        Plan::from(NewPlan {
            public: false,
            id: ShortId::new(),
            name: "P".to_string(),
        })
    }

    #[test]
    fn an_item_is_linked_to_what_it_waits_for_and_what_waits_for_it() {
        let mut plan = new_plan();
        let first = task(&mut plan, 1, Parent::Plan, &[]);
        let second = task(&mut plan, 2, Parent::Plan, &[first]);
        let third = task(&mut plan, 3, Parent::Plan, &[second]);

        let around = links(&plan, second);
        assert_eq!(around.len(), 2);
        assert!(around.contains(&Link {
            from: Anchor::End(first),
            to: Anchor::Start(second),
            role: Role::Before
        }));
        assert!(around.contains(&Link {
            from: Anchor::End(second),
            to: Anchor::Start(third),
            role: Role::After
        }));

        // the first begins when the plan does, which is no line
        assert!(links(&plan, first).iter().all(|l| l.role != Role::Before));
    }

    #[test]
    fn the_chain_between_two_items_is_the_longest_either_way_round() {
        let mut plan = new_plan();
        let a = task(&mut plan, 1, Parent::Plan, &[]);
        let b = task(&mut plan, 2, Parent::Plan, &[a]);
        let c = task(&mut plan, 3, Parent::Plan, &[b]);
        let d = task(&mut plan, 4, Parent::Plan, &[a, c]);
        let step = |from, to| Link {
            from: Anchor::End(from),
            to: Anchor::Start(to),
            role: Role::Chain,
        };
        // not the short way a to d
        let long = [step(a, b), step(b, c), step(c, d)];
        assert_eq!(chain(&plan, a, d), long);
        assert_eq!(chain(&plan, d, a), long);
        assert!(chain(&plan, b, b).is_empty());
        let lone = task(&mut plan, 5, Parent::Plan, &[]);
        assert!(chain(&plan, a, lone).is_empty());
    }

    #[test]
    fn items_in_a_group_start_from_the_start_of_the_group() {
        let mut plan = new_plan();
        let id = Uuid::from_u128(10);
        let new = NewTaskGroup {
            id,
            name: "G".to_string(),
            parent: Parent::Plan,
        };
        plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(new)))
            .unwrap();
        let group = PlanNode::TaskGroup(id);
        let member = task(&mut plan, 1, Parent::Node(id), &[]);
        let after = task(&mut plan, 2, Parent::Plan, &[group]);
        let other = task(&mut plan, 3, Parent::Node(id), &[]);
        let next = task(&mut plan, 4, Parent::Node(id), &[other]);

        assert!(links(&plan, member).contains(&Link {
            from: Anchor::Start(group),
            to: Anchor::Start(member),
            role: Role::Before
        }));
        // the group ends after each member nothing else in it waits for, whenever they end
        let ends = |node| Link {
            from: Anchor::End(node),
            to: Anchor::End(group),
            role: Role::After,
        };
        assert!(links(&plan, member).contains(&ends(member)));
        assert!(links(&plan, next).contains(&ends(next)));
        assert!(!links(&plan, other).contains(&ends(other)));
        let around = links(&plan, group);
        // what is inside a group is not linked to it
        assert!(!around.iter().any(|l| l.to == Anchor::Start(member)));
        assert!(around.contains(&Link {
            from: Anchor::End(group),
            to: Anchor::Start(after),
            role: Role::After
        }));
    }
}
// }}}
