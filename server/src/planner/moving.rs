//! Moving an item between task groups without breaking the dependency chains around it.

// modules {{{
use crate::{
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::{
        plan::Plan,
        plan_update::PlanUpdate,
        removal::{all_nodes, placement},
    },
};
// }}}

// impl Plan {{{
impl Plan {
    /// True for `group` itself too
    fn is_within(&self, node: PlanNode, group: PlanNode) -> bool {
        let mut at = node;
        loop {
            if at == group {
                return true;
            }
            match placement(self, at).0 {
                Parent::Node(id) => at = PlanNode::TaskGroup(id),
                Parent::Plan => return false,
            }
        }
    }

    /// Leaving a group, the item inherits the group's dependencies, since it waited for the
    /// group's start. Entering one, its dependencies from outside move onto the group, and
    /// outside items that waited on it wait on the group instead.
    pub fn moving(&self, node: PlanNode, to: Parent) -> Result<Vec<PlanUpdate>, String> {
        let (updates, failed) = self.moving_all(&[node], to);
        match failed.into_iter().next() {
            Some(why) => Err(why),
            None => Ok(updates),
        }
    }

    /// `moving` for several items at once, which keep the links between them as they are. Those
    /// that cannot move are left, with why.
    pub fn moving_all(&self, nodes: &[PlanNode], to: Parent) -> (Vec<PlanUpdate>, Vec<String>) {
        let mut failed = Vec::new();
        let moving: Vec<PlanNode> = nodes
            .iter()
            .copied()
            .filter(|node| match to {
                Parent::Node(id) if self.is_within(PlanNode::TaskGroup(id), *node) => {
                    failed.push("a group cannot go inside itself".to_string());
                    false
                }
                _ => placement(self, *node).0 != to,
            })
            .collect();
        let mut updates = Vec::new();
        let target = match to {
            Parent::Node(id) => Some(PlanNode::TaskGroup(id)),
            Parent::Plan => None,
        };
        let inside =
            |n: PlanNode| moving.contains(&n) || target.is_some_and(|g| self.is_within(n, g));
        let mut lifted_all = Vec::new();
        for node in &moving {
            let (from, mut deps) = placement(self, *node);
            if let Parent::Node(id) = from {
                let (_, outer) = placement(self, PlanNode::TaskGroup(id));
                deps = PlanNode::merged([deps, outer].concat());
            }
            if let Some(group) = target {
                // waiting on the group it goes into, or one round that, would be waiting on itself
                deps.retain(|d| !self.is_within(group, *d));
                let (lifted, kept): (Vec<_>, Vec<_>) = deps.into_iter().partition(|n| !inside(*n));
                lifted_all.extend(lifted);
                deps = kept;
            }
            updates.push(PlanUpdate::rewire(*node, Some(to), Some(deps)));
        }
        if let Some(group) = target.filter(|_| !moving.is_empty()) {
            let (_, own) = placement(self, group);
            updates.push(PlanUpdate::set_dependencies(
                group,
                PlanNode::merged([own, lifted_all].concat()),
            ));
            for other in all_nodes(self).into_iter().filter(|n| !inside(*n)) {
                let (_, theirs) = placement(self, other);
                if theirs.iter().any(|d| moving.contains(d)) {
                    let swapped = theirs
                        .into_iter()
                        .map(|d| if moving.contains(&d) { group } else { d })
                        .collect();
                    updates.push(PlanUpdate::rewire(
                        other,
                        None,
                        Some(PlanNode::merged(swapped)),
                    ));
                }
            }
        }
        (updates, failed)
    }
}
// }}}
