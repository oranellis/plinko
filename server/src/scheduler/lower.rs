// modules {{{
use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    common::dates::NodeEnd,
    common::matching::distinct,
    common::short_id::ShortId,
    multitenancy::tenant::Tenant,
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{DerivedStatus, Milestone},
            parent::Parent,
            plan_buffer::PlanBuffer,
            plan_delay::PlanDelay,
            task::{Allocation, Assignee, Status, Task, Worker},
            task_group::{EMPTY_DAYS, TaskGroup},
        },
        plan::Plan,
        plan_entity::{AbstractPlanNode, PlanItem},
    },
    scheduler::{
        arc::{Arc, ArcKind, Buffer, Progress, Slot, Until, Work},
        day::Day,
        network::{Lowered, Network, PlanInfo, Target, Vertex, VertexId},
        table::{RowId, RowKey, Table},
    },
    scheduler::{state::UnscheduledReason, status::statuses_across},
};
// }}}

// lower {{{
/// In plan then node id order so runs are deterministic
pub fn lower(tenant: &Tenant, table: &mut Table) -> Network {
    let mut net = Network::default();
    net.root = net.add_vertex(Vertex {
        pinned: Some(table.today),
        ..Vertex::default()
    });
    let mut plans: Vec<&Plan> = tenant.plans().values().collect();
    plans.sort_by_key(|p| *p.id());
    let index: HashMap<ShortId, u32> = plans
        .iter()
        .enumerate()
        .map(|(i, p)| (*p.id(), i as u32))
        .collect();
    let mut joins = HashMap::new();
    let mut statuses = statuses_across(tenant);
    // a shared milestone is one vertex, which its original and every copy end on
    let mut originals: Vec<(ShortId, Uuid)> = tenant.shared_copies().into_keys().collect();
    originals.sort();
    let shared: HashMap<(ShortId, Uuid), VertexId> = originals
        .into_iter()
        .map(|original| (original, net.add_vertex(Vertex::default())))
        .collect();
    for (index, plan) in plans.into_iter().enumerate() {
        let mut lowering = Lowering {
            tenant,
            plan,
            index: index as u32,
            table: &mut *table,
            net: &mut net,
            joins: &mut joins,
            shared: &shared,
            statuses: statuses.remove(plan.id()).unwrap_or_default(),
            items: HashMap::new(),
            starts: HashMap::new(),
            ends: HashMap::new(),
            visiting: HashSet::new(),
        };
        lowering.plan();
    }
    order_ties(tenant, &mut net, &index);
    net.link();
    net
}

/// A milestone tied to a later event waits for one tied to the event before it, in any plan
fn order_ties(tenant: &Tenant, net: &mut Network, index: &HashMap<ShortId, u32>) {
    let end = |net: &Network, (plan, id): (ShortId, Uuid)| {
        let at = index.get(&plan)?;
        Some(net.lowered.get(&(*at, PlanNode::Milestone(id)))?.end)
    };
    for (a, b) in tenant.tie_order() {
        let (Some(a), Some(b)) = (end(net, a), end(net, b)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let vertex = net.vertex_mut(b);
        vertex.after.push(a);
        vertex.after.sort();
        vertex.after.dedup();
    }
}
// }}}

struct Lowering<'a> {
    tenant: &'a Tenant,
    plan: &'a Plan,
    index: u32,
    table: &'a mut Table,
    net: &'a mut Network,
    /// Keyed by group anchor and the vertices waited on together
    joins: &'a mut HashMap<(Option<VertexId>, Vec<VertexId>), VertexId>,
    shared: &'a HashMap<(ShortId, Uuid), VertexId>,
    statuses: HashMap<Uuid, DerivedStatus>,
    items: HashMap<PlanNode, Item>,
    starts: HashMap<PlanNode, VertexId>,
    ends: HashMap<PlanNode, VertexId>,
    /// So a dependency cycle ends instead of recursing for ever
    visiting: HashSet<PlanNode>,
}

#[derive(Clone)]
struct Item {
    parent: Parent,
    dependencies: Vec<PlanNode>,
    dropped: bool,
}

// impl Lowering {{{
impl Lowering<'_> {
    fn plan(&mut self) {
        let plan = self.plan;
        let lists = [
            items::<Task>(plan),
            items::<Milestone>(plan),
            items::<PlanBuffer>(plan),
            items::<PlanDelay>(plan),
            items::<TaskGroup>(plan),
        ];
        let mut nodes: Vec<PlanNode> = Vec::new();
        for (node, mut item) in lists.into_iter().flatten() {
            if let PlanNode::Task(id) = node {
                item.dropped = plan.tasks()[&id].persistent_state().status == Status::Dropped;
            }
            nodes.push(node);
            self.items.insert(node, item);
        }
        // everything but a dropped task ends on a vertex of its own, a dropped task where it starts
        for node in &nodes {
            if !self.items[node].dropped {
                let end = match self.shared_end(*node) {
                    Some(end) => end,
                    None => self.net.add_vertex(Vertex::default()),
                };
                self.ends.insert(*node, end);
            }
        }
        for node in &nodes {
            self.wire(*node);
        }
        for (id, group) in plan.task_groups() {
            let constraint = group.time_constraint();
            if let Some(date) = constraint.bounds_on(NodeEnd::End).0 {
                self.end_not_before(*id, self.after(date));
            }
            // the start's deadline alone is met once what the group waits on is done, however
            // late its members start
            if let Some(date) = constraint.bounds_on(NodeEnd::Start).1 {
                self.start_not_after(*id, self.day(date));
            }
        }
        let ends = nodes.iter().filter(|n| !self.items[n].dropped);
        let mut all: Vec<VertexId> = ends.map(|n| self.ends[n]).collect();
        all.sort();
        let end = self.net.add_vertex(Vertex {
            after: all,
            ..Vertex::default()
        });
        let mut targets: Vec<Target> = plan
            .targets()
            .iter()
            .filter_map(|(id, target)| {
                Some(Target {
                    id: *id,
                    vertex: self.net.lowered.get(&(self.index, target.node()))?.end,
                    priority: i64::from(target.priority()),
                })
            })
            .collect();
        targets.sort_by_key(|t| t.id);
        self.net.plans.push(PlanInfo {
            id: *plan.id(),
            end,
            priority: i64::from(plan.scheduler_data().priority()),
            targets,
        });
    }

    fn shared_end(&self, node: PlanNode) -> Option<VertexId> {
        let PlanNode::Milestone(id) = node else {
            return None;
        };
        let key = match self.plan.milestones()[&id].shared_from() {
            Some(from) => (from.plan, from.milestone),
            None => (*self.plan.id(), id),
        };
        self.shared.get(&key).copied()
    }

    fn day(&self, date: NaiveDate) -> Day {
        Day::of(date, self.table.origin)
    }

    /// The boundary after `date`, so a date before the origin is the origin, not the day after
    fn after(&self, date: NaiveDate) -> Day {
        match date.succ_opt() {
            Some(next) => self.day(next),
            None => self.day(date).next(),
        }
    }

    fn now(&self) -> Day {
        self.table.today
    }

    /// `anchor` is the start of the enclosing group, none at the top level. Shared by everything
    /// that waits on the same; with nothing to wait on it is the group's or plan's start.
    fn join(&mut self, anchor: Option<VertexId>, mut after: Vec<VertexId>) -> VertexId {
        after.sort();
        after.dedup();
        match (anchor, after.as_slice()) {
            (None, []) => self.net.root,
            (Some(start), []) => start,
            (None, [one]) => *one,
            _ => {
                let key = (anchor, after);
                if let Some(join) = self.joins.get(&key) {
                    return *join;
                }
                let join = self.net.add_vertex(Vertex {
                    anchor,
                    after: key.1.clone(),
                    ..Vertex::default()
                });
                self.joins.insert(key, join);
                join
            }
        }
    }

    fn start_of(&mut self, node: PlanNode) -> VertexId {
        if let Some(start) = self.starts.get(&node) {
            return *start;
        }
        let Some(item) = self.items.get(&node).cloned() else {
            return self.net.root;
        };
        if !self.visiting.insert(node) {
            return self.net.root;
        }
        let anchor = match item.parent {
            Parent::Node(group) => Some(self.start_of(PlanNode::TaskGroup(group))),
            Parent::Plan => None,
        };
        let mut after = Vec::new();
        for on in &item.dependencies {
            if self.items.contains_key(on) {
                after.push(self.end_of(*on));
            }
        }
        let mut start = self.join(anchor, after);
        // a vertex of its own, as the earliest day is not for whatever else shares the join
        if let PlanNode::TaskGroup(id) = node {
            let constraint = self.plan.task_groups()[&id].time_constraint();
            if let Some(date) = constraint.bounds_on(NodeEnd::Start).0 {
                start = self.net.add_vertex(Vertex {
                    after: vec![start],
                    earliest: Some(self.day(date)),
                    ..Vertex::default()
                });
            }
        }
        self.visiting.remove(&node);
        self.starts.insert(node, start);
        start
    }

    fn end_of(&mut self, node: PlanNode) -> VertexId {
        match self.ends.get(&node) {
            Some(end) => *end,
            None => self.start_of(node),
        }
    }

    fn wire(&mut self, node: PlanNode) {
        let plan = self.plan;
        let start = self.start_of(node);
        let end = self.end_of(node);
        let mut lowered = Lowered {
            start,
            end,
            arc: None,
        };
        let work = match node {
            PlanNode::Task(id) => self.task(&plan.tasks()[&id]).map(ArcKind::Work),
            PlanNode::Milestone(id) => {
                self.milestone(&plan.milestones()[&id], start, end);
                lowered.start = end;
                None
            }
            PlanNode::PlanBuffer(id) => {
                Some(ArcKind::Buffer(self.buffer(&plan.plan_buffers()[&id])))
            }
            PlanNode::PlanDelay(id) => {
                let delay = &plan.plan_delays()[&id];
                let mut work = Work::wait(*delay.duration(), self.table.full());
                work.mask = self.table.mask(plan, delay.affinities());
                Some(ArcKind::Work(work))
            }
            PlanNode::TaskGroup(id) => self.group(id, start, end),
        };
        if let Some(kind) = work {
            lowered.arc = Some(self.net.add_arc(Arc {
                node,
                plan: self.index,
                start,
                end,
                kind,
            }));
        }
        self.net.lowered.insert((self.index, node), lowered);
    }

    /// Never before today unless it has already happened. The day it is shown on is worked out in
    /// `write`.
    fn milestone(&mut self, milestone: &Milestone, start: VertexId, end: VertexId) {
        let happened = self.statuses[milestone.id()] == DerivedStatus::Completed;
        let now = (!happened || start == self.net.root).then_some(self.now());
        let (earliest, latest) = milestone.time_constraint().bounds();
        let on = |date: Option<NaiveDate>| date.map(|d| self.after(d));
        let (earliest, deadline) = (on(earliest), on(latest));
        // tied to an event, no earlier than the day it was completed; while it is open, `now`
        let completed = milestone.tie().and_then(|tie| {
            let spec = self.tenant.specs().get(&tie.spec)?;
            Some(spec.event(tie.event)?.completed()?.day)
        });
        let earliest = earliest.max(on(completed));
        let vertex = self.net.vertex_mut(end);
        // shared, it waits on what it waits for in every plan
        vertex.after.push(start);
        vertex.after.sort();
        vertex.after.dedup();
        vertex.earliest = vertex.earliest.max(now.max(earliest));
        vertex.deadline = [vertex.deadline, deadline].into_iter().flatten().min();
    }

    /// With no members it lasts `EMPTY_DAYS`; with only dropped ones it has nothing to end on, so
    /// it is unscheduled. An earliest start is handled in `start_of`, an earliest end in
    /// `end_not_before`.
    fn group(&mut self, id: Uuid, start: VertexId, end: VertexId) -> Option<ArcKind> {
        let constraint = self.plan.task_groups()[&id].time_constraint();
        let by = constraint.bounds_on(NodeEnd::Start).1.map(|d| self.day(d));
        let vertex = self.net.vertex_mut(start);
        vertex.deadline = [vertex.deadline, by].into_iter().flatten().min();
        // the end can be another group's start, with a deadline of its own
        let by = constraint.bounds_on(NodeEnd::End).1.map(|d| self.after(d));
        let vertex = self.net.vertex_mut(end);
        vertex.deadline = [vertex.deadline, by].into_iter().flatten().min();
        let members = self
            .items
            .iter()
            .filter(|(_, item)| item.parent == Parent::Node(id));
        let (dropped, visible): (Vec<_>, Vec<_>) = members.partition(|(_, item)| item.dropped);
        if visible.is_empty() && dropped.is_empty() {
            return Some(ArcKind::Work(Work::wait(
                EMPTY_DAYS as u32,
                self.table.full(),
            )));
        }
        let mut after: Vec<VertexId> = visible.iter().map(|(node, _)| self.ends[node]).collect();
        after.sort();
        let vertex = self.net.vertex_mut(end);
        // started and finished members wait on nothing, but the group still ends after it starts
        vertex.anchor = (!after.is_empty()).then_some(start);
        vertex.after = after;
        None
    }

    /// Applies to the members nothing else in the group comes before, recursing into subgroups
    fn start_not_after(&mut self, group: Uuid, day: Day) {
        let inside = |item: &Item| item.parent == Parent::Node(group) && !item.dropped;
        let first: Vec<PlanNode> = self
            .items
            .iter()
            .filter(|(_, item)| inside(item))
            .filter(|(_, item)| {
                let before = |d: &PlanNode| self.items.get(d).is_some_and(inside);
                !item.dependencies.iter().any(before)
            })
            .map(|(node, _)| *node)
            .collect();
        for node in first {
            let Some(lowered) = self.net.lowered.get(&(self.index, node)).copied() else {
                continue;
            };
            match (node, lowered.arc) {
                (PlanNode::TaskGroup(inner), None) => self.start_not_after(inner, day),
                (_, Some(arc)) => {
                    if let ArcKind::Work(work) = &mut self.net.arcs[arc.0 as usize].kind
                        && work.is_open()
                    {
                        work.latest_start = Some(work.latest_start.map_or(day, |d| d.min(day)));
                    }
                }
                (_, None) => {}
            }
        }
    }

    /// Applies to the members nothing else in the group depends on, recursing into subgroups
    fn end_not_before(&mut self, group: Uuid, day: Day) {
        let inside = |item: &Item| item.parent == Parent::Node(group) && !item.dropped;
        let members: Vec<PlanNode> = self
            .items
            .iter()
            .filter(|(_, item)| inside(item))
            .map(|(node, _)| *node)
            .collect();
        let followed = |node: &PlanNode| {
            let mut others = self.items.values().filter(|item| inside(item));
            others.any(|item| item.dependencies.contains(&*node))
        };
        let last: Vec<PlanNode> = members.into_iter().filter(|n| !followed(n)).collect();
        for node in last {
            let Some(lowered) = self.net.lowered.get(&(self.index, node)).copied() else {
                continue;
            };
            match (node, lowered.arc) {
                (PlanNode::TaskGroup(inner), None) => self.end_not_before(inner, day),
                (PlanNode::Milestone(_), _) => {
                    let vertex = self.net.vertex_mut(lowered.end);
                    vertex.earliest = vertex.earliest.max(Some(day));
                }
                (_, Some(arc)) => {
                    if let ArcKind::Work(work) = &mut self.net.arcs[arc.0 as usize].kind {
                        work.floor_end = work.floor_end.max(Some(day));
                    }
                }
                (_, None) => {}
            }
        }
    }

    fn buffer(&mut self, buffer: &PlanBuffer) -> Buffer {
        let calendar = self.table.full();
        let plan = self.plan;
        let mask = self.table.mask(plan, buffer.affinities());
        let until = match buffer.set_start_day() {
            None => Until::Days(*buffer.duration()),
            Some(set) => {
                let working = self.table.valid(&[], mask, calendar);
                let last = working.nth_from(self.day(*set), *buffer.duration());
                let end = match *buffer.duration() {
                    0 => Some(self.day(*set)),
                    _ => last.map(Day::next),
                };
                Until::Day(end.unwrap_or(Day(self.table.days as u32)))
            }
        };
        Buffer {
            until,
            calendar,
            mask,
            shrink_to: self.shrink_to(PlanNode::PlanBuffer(*buffer.id())),
        }
    }

    /// Earliest hard date of the tasks and milestones that depend on the buffer directly
    fn shrink_to(&self, buffer: PlanNode) -> Option<Day> {
        let depends = |dependencies: &[PlanNode]| dependencies.contains(&buffer);
        let tasks = self.plan.tasks().values();
        let tasks = tasks
            .filter(|t| depends(t.dependencies()))
            .filter_map(|t| t.time_constraint().bounds_on(NodeEnd::Start).1)
            .map(|date| self.day(date));
        let milestones = self.plan.milestones().values();
        let milestones = milestones
            .filter(|m| depends(m.dependencies()))
            .filter_map(|m| m.time_constraint().bounds().1)
            .map(|date| self.after(date));
        tasks.chain(milestones).min()
    }

    fn task(&mut self, task: &Task) -> Option<Work> {
        let node = (self.index, PlanNode::Task(*task.id()));
        let state = task.persistent_state();
        let today = self.tenant.today();
        let begun = state.actual_start_date.unwrap_or(today);
        let ended = state.actual_end_date.unwrap_or(today).max(begun);
        // the plan's days come in through the mask, when its base affinity asks for them
        let mut work = Work::wait(task.duration(), self.table.full());
        work.progress = match state.status {
            Status::Dropped => {
                let reason = UnscheduledReason::Dropped;
                self.net.unscheduled.insert(node, reason);
                return None;
            }
            Status::NotStarted => Progress::Open,
            Status::InProgress => Progress::Active {
                begun: self.day(begun),
            },
            Status::Completed | Status::OnHold => Progress::Done {
                begun: self.day(begun),
                ended: self.after(ended),
            },
        };
        // a date for its last day is the vertex after that day
        let constraint = task.time_constraint();
        let (floor_end, latest_end) = constraint.bounds_on(NodeEnd::End);
        match work.progress {
            Progress::Open => {
                let (earliest, latest) = constraint.bounds_on(NodeEnd::Start);
                work.floor_start = Some(self.now()).max(earliest.map(|d| self.day(d)));
                work.latest_start = latest.map(|d| self.day(d));
                work.floor_end = floor_end.map(|d| self.after(d));
                work.latest_end = latest_end.map(|d| self.after(d));
            }
            // what has started can still finish late, but its start is history
            Progress::Active { .. } => work.latest_end = latest_end.map(|d| self.after(d)),
            Progress::Done { .. } => {}
        }
        let done = matches!(work.progress, Progress::Done { .. });
        work.slots = match self.slots(task) {
            Ok(slots) => slots,
            // work that has happened keeps its days even if nobody can be put on it now
            Err(_) if done => Vec::new(),
            Err(reason) => {
                self.net.unscheduled.insert(node, reason);
                return None;
            }
        };
        work.mask = self.table.mask(self.plan, task.affinities());
        Some(work)
    }

    fn slots(&self, task: &Task) -> Result<Vec<Slot>, UnscheduledReason> {
        let mut asked: Vec<&Allocation> = task.allocations().iter().collect();
        asked.sort_by_key(|a| (worker_key(&a.worker), a.id));
        let mut slots: Vec<Slot> = Vec::new();
        // who did the work is only known once it has started; a task set back to not started
        // can still hold whoever was recorded then
        let started = !matches!(task.persistent_state().status, Status::NotStarted);
        for allocation in asked {
            let worker = allocation.worker.clone();
            let recorded = task
                .actual_workers()
                .get(&allocation.id)
                .filter(|_| started);
            // everyone who matches is a slot of their own, named for them so hints tell them
            // apart, and with an id of its own that no record of workers keeps
            if let (None, Worker::Collection(c)) = (recorded, &worker)
                && c.everyone
            {
                let people = self.eligible(&worker);
                if people.is_empty() {
                    return Err(UnscheduledReason::NoEligibleWorkers);
                }
                for person in people {
                    let Some(row) = self.row(Assignee::User(person)) else {
                        continue;
                    };
                    slots.push(Slot {
                        id: Uuid::from_u128(allocation.id.as_u128() ^ person.as_u128()),
                        worker: Worker::User(person),
                        hours: allocation.hours.get(),
                        candidates: vec![row],
                    });
                }
                continue;
            }
            let candidates: Vec<RowId> = match (recorded, &worker) {
                (Some(who), _) => self.row(*who).into_iter().collect(),
                (None, Worker::User(user)) => self.row(Assignee::User(*user)).into_iter().collect(),
                (None, Worker::Placeholder) => vec![self.plan_row()],
                (None, Worker::Collection(_)) => {
                    let people = self.eligible(&worker).into_iter();
                    let mut rows: Vec<RowId> =
                        people.filter_map(|u| self.row(Assignee::User(u))).collect();
                    rows.sort();
                    rows
                }
            };
            if candidates.is_empty() {
                return Err(UnscheduledReason::NoEligibleWorkers);
            }
            slots.push(Slot {
                id: allocation.id,
                worker,
                hours: allocation.hours.get(),
                candidates,
            });
        }
        // a person works a task once, so each worker needs someone of their own
        let people: Vec<Vec<RowId>> = slots
            .iter()
            .map(|s| {
                s.candidates
                    .iter()
                    .copied()
                    .filter(|r| self.table.claimable(*r))
                    .collect()
            })
            .filter(|c: &Vec<RowId>| !c.is_empty())
            .collect();
        if !distinct(&people) {
            return Err(UnscheduledReason::NotEnoughPeople);
        }
        Ok(slots)
    }

    fn row(&self, who: Assignee) -> Option<RowId> {
        match who {
            Assignee::User(user) => self.table.row(&RowKey::User(user)),
            Assignee::Placeholder => Some(self.plan_row()),
        }
    }

    fn plan_row(&self) -> RowId {
        let key = RowKey::Plan(*self.plan.id());
        self.table.row(&key).expect("every plan has a row")
    }

    fn eligible(&self, worker: &Worker) -> Vec<Uuid> {
        match worker {
            Worker::Collection(c) => self.tenant.collection_members(self.plan, c),
            Worker::User(_) | Worker::Placeholder => Vec::new(),
        }
    }
}
// }}}

// helpers {{{
fn items<T: PlanItem>(plan: &Plan) -> Vec<(PlanNode, Item)> {
    let mut items: Vec<(PlanNode, Item)> = T::entities(plan)
        .iter()
        .map(|(id, item)| {
            let item = Item {
                parent: AbstractPlanNode::parent(item),
                dependencies: AbstractPlanNode::dependencies(item).to_vec(),
                dropped: false,
            };
            (T::node(*id), item)
        })
        .collect();
    items.sort_by_key(|(node, _)| node.id());
    items
}

/// So choices do not depend on map order
fn worker_key(worker: &Worker) -> (u8, Uuid, Vec<Uuid>) {
    match worker {
        Worker::User(id) => (0, *id, Vec::new()),
        Worker::Placeholder => (1, Uuid::nil(), Vec::new()),
        Worker::Collection(c) => (2, c.group.unwrap_or_default(), c.tags.clone()),
    }
}
// }}}
