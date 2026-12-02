//! Milestones shared between plans. A copy in another plan takes its name, description and date
//! constraint from its original, and keeps its own dependencies and group. Scheduled, the
//! original and its copies are one point in time.

// modules {{{
use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::{
    common::{
        crud::Crud,
        error::{PlinkoError, PlinkoResult},
        short_id::ShortId,
    },
    multitenancy::tenant::Tenant,
    planner::{
        graph::{Graph, Vertex},
        items::{
            dependency::PlanNode,
            milestone::{Milestone, SharedFrom},
        },
        plan::Plan,
        plan_update::PlanUpdate,
    },
    traits::entity::Entity,
};
// }}}

/// A milestone in a plan
pub type Shared = (ShortId, Uuid);

// impl Tenant {{{
impl Tenant {
    /// Each shared milestone's copies, by its original
    pub fn shared_copies(&self) -> HashMap<Shared, Vec<Shared>> {
        let mut copies: HashMap<Shared, Vec<Shared>> = HashMap::new();
        for (plan, p) in &self.plans {
            for (id, m) in p.milestones() {
                if let Some(from) = m.shared_from() {
                    copies
                        .entry((from.plan, from.milestone))
                        .or_default()
                        .push((*plan, *id));
                }
            }
        }
        for list in copies.values_mut() {
            list.sort();
        }
        copies
    }

    /// Whether the plan has a shared milestone, its own or a copy
    fn shares(&self, plan: &ShortId) -> bool {
        let Some(p) = self.plans.get(plan) else {
            return false;
        };
        p.milestones().values().any(|m| m.shared_from().is_some())
            || self.plans.values().any(|other| {
                other
                    .milestones()
                    .values()
                    .any(|m| m.shared_from().is_some_and(|f| f.plan == *plan))
            })
    }

    fn copy_in(&self, plan: &ShortId, id: Uuid) -> Option<SharedFrom> {
        self.plans.get(plan)?.milestones().get(&id)?.shared_from()
    }

    /// Before an update to `plan`: a copy is made only from an original the actor can see, once
    /// per plan, and is named as it; what a copy takes from its original is not changed on it
    pub(super) fn check_shared(
        &self,
        actor: Uuid,
        plan: &ShortId,
        update: &mut PlanUpdate,
    ) -> PlinkoResult<()> {
        match update {
            PlanUpdate::Milestone(Crud::Add(new)) => {
                let Some(from) = new.shared_from else {
                    return Ok(());
                };
                let original = self
                    .plans
                    .get(&from.plan)
                    .filter(|_| {
                        from.plan != *plan && self.visible_plans(&actor).contains(&from.plan)
                    })
                    .and_then(|p| p.milestones().get(&from.milestone))
                    .filter(|m| m.shared_from().is_none())
                    .ok_or(PlinkoError::ItemDoesNotExist(from.milestone))?;
                let copied = self.plans.get(plan).is_some_and(|p| {
                    p.milestones()
                        .values()
                        .any(|m| m.shared_from() == Some(from))
                });
                if copied {
                    return Err(PlinkoError::ItemExists(from.milestone));
                }
                new.name = original.name().to_string();
                Ok(())
            }
            PlanUpdate::Milestone(Crud::Update(patch))
                if self.copy_in(plan, patch.id).is_some()
                    && (patch.name.is_some()
                        || patch.time_constraint.is_some()
                        || patch.persistent_state.is_some()) =>
            {
                Err(PlinkoError::SharedCopy(patch.id))
            }
            PlanUpdate::Describe(PlanNode::Milestone(id), _)
            | PlanUpdate::Data(PlanNode::Milestone(id), _)
                if self.copy_in(plan, *id).is_some() =>
            {
                Err(PlinkoError::SharedCopy(*id))
            }
            _ => Ok(()),
        }
    }

    /// Whether an update could join plans in a loop, so is checked once applied
    pub(super) fn may_loop_across(&self, plan: &ShortId, update: &PlanUpdate) -> bool {
        let copy_added =
            matches!(update, PlanUpdate::Milestone(Crud::Add(new)) if new.shared_from.is_some());
        let wires = update.rewires().is_some() || update.added().is_some();
        copy_added || wires && self.shares(plan)
    }

    /// After an update to `plan`: copies follow their original, and go with it
    pub(super) fn follow_shared(
        &mut self,
        plan: &ShortId,
        update: &PlanUpdate,
    ) -> PlinkoResult<()> {
        match update {
            PlanUpdate::Milestone(Crud::Add(new)) => {
                if let Some(from) = new.shared_from {
                    self.follow((from.plan, from.milestone), &[(*plan, new.id)]);
                }
            }
            PlanUpdate::Milestone(Crud::Update(patch))
                if patch.name.is_some()
                    || patch.time_constraint.is_some()
                    || patch.persistent_state.is_some() =>
            {
                self.follow_all((*plan, patch.id));
            }
            PlanUpdate::Describe(PlanNode::Milestone(id), _) => self.follow_all((*plan, *id)),
            PlanUpdate::Milestone(Crud::Remove(id)) => self.drop_copies(&[(*plan, *id)])?,
            _ => {}
        }
        Ok(())
    }

    fn follow_all(&mut self, original: Shared) {
        let copies = self.shared_copies().remove(&original).unwrap_or_default();
        self.follow(original, &copies);
    }

    fn follow(&mut self, original: Shared, copies: &[Shared]) {
        let Some(from) = self
            .plans
            .get(&original.0)
            .and_then(|p| p.milestones().get(&original.1))
            .cloned()
        else {
            return;
        };
        for (plan, id) in copies {
            let copy = self
                .plans
                .get_mut(plan)
                .and_then(|p| Milestone::entities_mut(p).get_mut(id));
            if let Some(copy) = copy {
                copy.follow(&from);
            }
        }
    }

    /// Removes the copies of these originals, each as a removal in its plan rewires what waited
    /// on it
    pub(super) fn drop_copies(&mut self, originals: &[Shared]) -> PlinkoResult<()> {
        let mut copies = self.shared_copies();
        for original in originals {
            for (plan, id) in copies.remove(original).unwrap_or_default() {
                let Some(p) = self.plans.get_mut(&plan) else {
                    continue;
                };
                for update in p.removal(PlanNode::Milestone(id)) {
                    p.apply_update(update)?;
                }
            }
        }
        Ok(())
    }

    /// The milestones of a plan that others have copies of
    pub(super) fn originals_in(&self, plan: &ShortId) -> Vec<Shared> {
        let copies = self.shared_copies();
        let mut originals: Vec<Shared> = copies.into_keys().filter(|(p, _)| p == plan).collect();
        originals.sort();
        originals
    }

    /// Whether the plans that share milestones wait on themselves through them. A loop within one
    /// plan is refused when it is made, so only these need checking.
    pub(super) fn loops_across(&self) -> bool {
        let sharing: Vec<&ShortId> = {
            let mut ids: Vec<&ShortId> = self.plans.keys().filter(|id| self.shares(id)).collect();
            ids.sort();
            ids
        };
        let graphs: HashMap<ShortId, Graph> = sharing
            .iter()
            .map(|id| (**id, Graph::new(&self.plans[*id])))
            .collect();
        let canonical = |plan: ShortId, v: Vertex| -> (ShortId, Vertex) {
            if let Vertex::Node(PlanNode::Milestone(id)) = v
                && let Some(from) = self.copy_in(&plan, id)
            {
                return (from.plan, Vertex::Node(PlanNode::Milestone(from.milestone)));
            }
            (plan, v)
        };
        let copies = self.shared_copies();
        let waits_on = |(plan, v): (ShortId, Vertex)| -> Vec<(ShortId, Vertex)> {
            let mut ways = vec![(plan, v)];
            if let Vertex::Node(PlanNode::Milestone(id)) = v {
                ways.extend(
                    copies
                        .get(&(plan, id))
                        .into_iter()
                        .flatten()
                        .map(|(p, c)| (*p, Vertex::Node(PlanNode::Milestone(*c)))),
                );
            }
            ways.into_iter()
                .filter_map(|(p, v)| Some((p, graphs.get(&p)?.waits_on(v))))
                .flat_map(|(p, from)| from.into_iter().map(move |v| canonical(p, v)))
                .collect()
        };
        // depth first, without recursion: a vertex is on the path while it is in `open`
        let mut done: HashSet<(ShortId, Vertex)> = HashSet::new();
        for (plan, graph) in &graphs {
            for v in graph.vertices() {
                let root = canonical(*plan, v);
                if done.contains(&root) {
                    continue;
                }
                let mut open: HashSet<(ShortId, Vertex)> = HashSet::from([root]);
                let mut stack = vec![(root, waits_on(root))];
                while let Some((at, next)) = stack.last_mut() {
                    match next.pop() {
                        Some(n) if open.contains(&n) => return true,
                        Some(n) if done.contains(&n) => {}
                        Some(n) => {
                            open.insert(n);
                            let ways = waits_on(n);
                            stack.push((n, ways));
                        }
                        None => {
                            let at = *at;
                            open.remove(&at);
                            done.insert(at);
                            stack.pop();
                        }
                    }
                }
            }
        }
        false
    }
}
// }}}

/// Copies of milestones by the plan they are in, for when a plan is lowered
pub fn copies_in(plan: &Plan) -> impl Iterator<Item = (Uuid, SharedFrom)> + '_ {
    plan.milestones()
        .iter()
        .filter_map(|(id, m)| Some((*id, m.shared_from()?)))
}
