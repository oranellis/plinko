//! Milestones tied to events of a spec's lifecycle: a tied milestone is reached only once its
//! event is completed, and the order of the events holds for their milestones across plans.

// modules {{{
use std::collections::{BTreeMap, HashMap, HashSet};

use uuid::Uuid;

use crate::{
    common::{
        crud::Crud,
        error::{PlinkoError, PlinkoResult},
        short_id::ShortId,
    },
    multitenancy::{tenant::Tenant, tenant_update::PlanTenantUpdate},
    planner::{
        graph::{Graph, Vertex},
        items::{dependency::PlanNode, milestone::Tie},
        plan_update::PlanUpdate,
    },
};
// }}}

/// A milestone in a plan
pub type Tied = (ShortId, Uuid);

/// A vertex of the plans' graphs, a copy of a milestone being its original
type Point = (ShortId, Vertex);

// impl Tenant {{{
impl Tenant {
    /// Whether any milestone is tied to an event
    pub fn has_ties(&self) -> bool {
        self.plans()
            .values()
            .any(|p| p.milestones().values().any(|m| m.tie().is_some()))
    }

    /// The milestones tied to an event, originals only, in a stable order
    pub fn tied_to(&self, spec: ShortId, event: Uuid) -> Vec<Tied> {
        let mut found: Vec<Tied> = self
            .plans()
            .iter()
            .flat_map(|(plan, p)| {
                p.milestones()
                    .iter()
                    .filter(|(_, m)| m.shared_from().is_none())
                    .filter(|(_, m)| m.tie().is_some_and(|t| t.spec == spec && t.event == event))
                    .map(|(id, _)| (*plan, *id))
            })
            .collect();
        found.sort();
        found
    }

    /// Each pair of milestones the order of events holds, the earlier first: those of each tied
    /// event before those of the next tied event in its spec
    pub fn tie_order(&self) -> Vec<(Tied, Tied)> {
        let mut by_event: HashMap<(ShortId, Uuid), Vec<Tied>> = HashMap::new();
        let mut plans: Vec<&ShortId> = self.plans().keys().collect();
        plans.sort();
        for plan in plans {
            let mut milestones: Vec<_> = self.plans()[plan].milestones().iter().collect();
            milestones.sort_by_key(|(id, _)| **id);
            for (id, m) in milestones {
                if let (Some(tie), None) = (m.tie(), m.shared_from()) {
                    by_event
                        .entry((tie.spec, tie.event))
                        .or_default()
                        .push((*plan, *id));
                }
            }
        }
        let mut pairs = Vec::new();
        let specs: BTreeMap<&ShortId, _> = self.specs.iter().collect();
        for (id, spec) in specs {
            let mut previous: Vec<Tied> = Vec::new();
            for event in spec.events() {
                let Some(tied) = by_event.get(&(*id, event.id())) else {
                    continue;
                };
                for a in &previous {
                    for b in tied {
                        pairs.push((*a, *b));
                    }
                }
                previous = tied.clone();
            }
        }
        pairs
    }

    /// Checks a tie made or a milestone reached: a tie needs the spec seen and the event there,
    /// and a tied milestone is reached only once its event is completed. A copy of the tenant
    /// without the spec takes the server's word for it.
    pub(crate) fn check_tie(&self, actor: Uuid, update: &PlanTenantUpdate) -> PlinkoResult<()> {
        let PlanTenantUpdate::Update(plan, inner) = update else {
            return Ok(());
        };
        let PlanUpdate::Milestone(Crud::Update(patch)) = &**inner else {
            return Ok(());
        };
        let Some(milestone) = self
            .plans()
            .get(plan)
            .and_then(|p| p.milestones().get(&patch.id))
        else {
            return Ok(());
        };
        if let Some(Some(tie)) = &patch.tie {
            if milestone.shared_from().is_some() {
                return Err("a copy of a milestone is tied through its original".into());
            }
            if let Some(spec) = self.specs.get(&tie.spec) {
                if !self.sees_spec(spec, &actor) {
                    return Err(PlinkoError::Forbidden(actor));
                }
                if spec.event(tie.event).is_none() {
                    return Err(PlinkoError::ItemDoesNotExist(tie.event));
                }
            }
        }
        let tie = match &patch.tie {
            Some(tie) => tie.as_ref(),
            None => milestone.tie(),
        };
        let reached = match &patch.persistent_state {
            Some(state) => state.actual_date.is_some(),
            None => milestone.persistent_state().actual_date.is_some(),
        };
        let newly = patch
            .persistent_state
            .as_ref()
            .is_some_and(|s| s.actual_date.is_some())
            || matches!(patch.tie, Some(Some(_)));
        if let Some(tie) = tie
            && reached
            && newly
            && self.event_open(tie)
        {
            return Err(
                "a milestone tied to an event is reached once the event is completed".into(),
            );
        }
        Ok(())
    }

    /// Whether a tie's event is there and still open
    fn event_open(&self, tie: &Tie) -> bool {
        self.specs
            .get(&tie.spec)
            .and_then(|s| s.event(tie.event))
            .is_some_and(|e| e.completed().is_none())
    }

    /// Fills in the name of the event a milestone is tied to, which goes into the logged update
    pub(crate) fn fill_tie(&self, update: &mut PlanTenantUpdate) {
        let PlanTenantUpdate::Update(_, inner) = update else {
            return;
        };
        let PlanUpdate::Milestone(Crud::Update(patch)) = &mut **inner else {
            return;
        };
        if let Some(Some(tie)) = &mut patch.tie {
            tie.name = self
                .specs
                .get(&tie.spec)
                .and_then(|s| s.event(tie.event))
                .map(|e| e.name().to_string())
                .unwrap_or_default();
        }
    }

    /// Whether the plans' dependencies and the order of tied events make a loop that the plans
    /// alone do not
    pub fn ties_loop(&self) -> bool {
        let order = self.tie_order();
        !order.is_empty() && self.loops(&order) && !self.loops(&[])
    }

    fn loops(&self, order: &[(Tied, Tied)]) -> bool {
        let canon = |plan: ShortId, v: Vertex| -> Point {
            if let Vertex::Node(PlanNode::Milestone(id)) = v
                && let Some(from) = self
                    .plans()
                    .get(&plan)
                    .and_then(|p| p.milestones().get(&id))
                    .and_then(|m| m.shared_from())
            {
                return (from.plan, Vertex::Node(PlanNode::Milestone(from.milestone)));
            }
            (plan, v)
        };
        // what each point waits on
        let mut waits: HashMap<Point, Vec<Point>> = HashMap::new();
        for (id, plan) in self.plans() {
            let graph = Graph::new(plan);
            for v in graph.vertices() {
                let on = graph.waits_on(v).into_iter().map(|u| canon(*id, u));
                waits.entry(canon(*id, v)).or_default().extend(on);
            }
        }
        for ((a_plan, a), (b_plan, b)) in order {
            let a = canon(*a_plan, Vertex::Node(PlanNode::Milestone(*a)));
            let b = canon(*b_plan, Vertex::Node(PlanNode::Milestone(*b)));
            if a != b {
                waits.entry(b).or_default().push(a);
            }
        }
        // depth first, with the path on a stack so deep plans do not recurse
        let mut done: HashSet<Point> = HashSet::new();
        let mut points: Vec<Point> = waits.keys().copied().collect();
        points.sort_by_key(|(plan, v)| (*plan, v.key()));
        for start in points {
            if done.contains(&start) {
                continue;
            }
            let mut path: HashSet<Point> = HashSet::from([start]);
            let mut stack: Vec<(Point, usize)> = vec![(start, 0)];
            while let Some((point, at)) = stack.last_mut() {
                let next = waits.get(point).and_then(|w| w.get(*at)).copied();
                *at += 1;
                match next {
                    Some(next) if path.contains(&next) => return true,
                    Some(next) if !done.contains(&next) => {
                        path.insert(next);
                        stack.push((next, 0));
                    }
                    Some(_) => {}
                    None => {
                        let (point, _) = stack.pop().expect("not empty");
                        path.remove(&point);
                        done.insert(point);
                    }
                }
            }
        }
        false
    }
}
// }}}
