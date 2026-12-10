//! Plans turned into lanes for the chart, plus the items the scheduler gave no dates.

// modules {{{
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Days, NaiveDate};
use plinko::{
    availability::{day_value::DayValue, rule_set::RuleSet, workload::Workload},
    common::short_id::ShortId,
    planner::items::{dependency::PlanNode, parent::Parent, task::Assignee},
    planner::plan::Plan,
    scheduler::state::{PlanVolatileState, UnscheduledReason},
};
use uuid::Uuid;

use crate::{
    gantt::arrange::{Arrangement, Entry, Kind, Mark, Placed, arrange},
    model::{self, node_name},
};
// }}}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// Day 0: today, or the first day of anything earlier
    pub origin: NaiveDate,
    pub arrangement: Arrangement,
    pub unplaced: Vec<Unplaced>,
    /// The day offset after the last day anything is on
    pub last_day: f64,
    pub sections: Vec<Section>,
    /// Each plan's own lanes, when plans are shown as sections
    pub plan_bands: Vec<PlanBand>,
    /// The plan of each item, and of each plan's own row
    pub owners: HashMap<Uuid, ShortId>,
    /// Each shown shared milestone's original and copies in the other plans shown
    pub shared: HashMap<Mark, Vec<Mark>>,
    /// The milestones tied to an event of a spec's lifecycle
    pub tied: std::collections::HashSet<Mark>,
    /// The first copy, as split views can place an item more than once
    index: HashMap<Mark, usize>,
}

// Scene supporting types {{{
#[derive(Clone, Debug, PartialEq)]
pub struct Unplaced {
    pub node: PlanNode,
    pub name: String,
    pub reason: String,
    /// A dropped task, which is not a problem
    pub dropped: bool,
}

/// A person's band: their name and pies lane, an optional lane of work on plans not shown, then their items
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub who: Uuid,
    pub name: String,
    /// Shown with their face, rather than the name alone
    pub face: bool,
    pub lane: usize,
    pub lanes: usize,
    pub from: NaiveDate,
    pub days: Vec<Load>,
}

/// A plan's lanes, headed by a lane with its name
#[derive(Clone, Debug, PartialEq)]
pub struct PlanBand {
    pub id: ShortId,
    pub name: String,
    pub collapsed: bool,
    pub lane: usize,
    pub lanes: usize,
}

/// A made-up id for a plan's row, which no item can have, for folding it like a group
pub fn plan_mark(plan: ShortId) -> Uuid {
    let mut bytes = [0u8; 16];
    bytes[0] = 0xb0;
    for (i, b) in plan.to_string().bytes().take(15).enumerate() {
        bytes[i + 1] = b;
    }
    Uuid::from_bytes(bytes)
}

/// Lanes counted from the top of whatever holds them
#[derive(Default)]
struct Block {
    arrangement: Arrangement,
    bands: Vec<PlanBand>,
}

/// A day of a person's: `shown` of the hours `booked` are on the plans on the chart
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub booked: u32,
    pub shown: u32,
    pub capacity: u8,
}

#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub id: ShortId,
    pub plan: &'a Plan,
    pub state: Option<&'a PlanVolatileState>,
    /// Its own or the tenant's, see `Tenant::plan_hours`
    pub hours: &'a RuleSet<Workload>,
}

pub struct Options<'a> {
    pub boxed: bool,
    pub only: Option<Uuid>,
    pub split: Option<Vec<(Uuid, String)>>,
    pub faces: bool,
    /// Dropped tasks are among the unplaced
    pub dropped: bool,
    /// (booked, capacity) for each day from the first to the last, inclusive
    pub load: &'a dyn Fn(Uuid, NaiveDate, NaiveDate) -> Vec<(u32, u8)>,
}

/// Days either side of the items that the pies cover
const LOAD_AHEAD: u64 = 120;
const LOAD_BEHIND: u64 = 90;

struct Context<'a> {
    plan: &'a Plan,
    hours: &'a RuleSet<Workload>,
    state: Option<&'a PlanVolatileState>,
    collapsed: &'a HashSet<Uuid>,
    targets: &'a HashSet<PlanNode>,
    children: &'a HashMap<Parent, Vec<PlanNode>>,
}
// }}}

// impl Scene {{{
impl Scene {
    pub fn empty(origin: NaiveDate) -> Self {
        Self {
            origin,
            arrangement: Arrangement::default(),
            unplaced: Vec::new(),
            last_day: 0.0,
            sections: Vec::new(),
            plan_bands: Vec::new(),
            owners: HashMap::new(),
            shared: HashMap::new(),
            tied: Default::default(),
            index: HashMap::new(),
        }
    }

    /// Every place an item is, which is more than one when it is split between people
    pub fn copies(&self, mark: Mark) -> impl Iterator<Item = &Placed> {
        self.arrangement
            .placed
            .iter()
            .filter(move |p| p.mark == mark)
    }

    /// The person's band a lane is in
    pub fn section_at(&self, lane: usize) -> Option<usize> {
        self.sections
            .iter()
            .position(|s| (s.lane..s.lane + s.lanes).contains(&lane))
    }

    /// The item's copy in a person's band, or its first anywhere when there are none
    pub fn placed_in(&self, mark: Mark, section: Option<usize>) -> Option<&Placed> {
        match section {
            Some(section) => self
                .copies(mark)
                .find(|p| self.section_at(p.lane) == Some(section)),
            None => self.placed(mark),
        }
    }

    pub fn placed(&self, mark: Mark) -> Option<&Placed> {
        self.arrangement.placed.get(*self.index.get(&mark)?)
    }
}
// }}}

// kind_of {{{
fn kind_of(node: PlanNode) -> Kind {
    match node {
        PlanNode::Task(_) => Kind::Task,
        PlanNode::Milestone(_) => Kind::Milestone,
        PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => Kind::Buffer,
        PlanNode::TaskGroup(_) => Kind::Group,
    }
}
// }}}

// build {{{
#[cfg(test)]
pub fn build(
    plan: &Plan,
    state: Option<&PlanVolatileState>,
    collapsed: &HashSet<Uuid>,
    today: NaiveDate,
) -> Scene {
    let hours = RuleSet::default();
    let shown = Shown {
        id: ShortId::default(),
        plan,
        state,
        hours: &hours,
    };
    let options = Options {
        boxed: false,
        only: None,
        split: None,
        faces: false,
        dropped: false,
        load: &|_, _, _| Vec::new(),
    };
    compose(&[shown], &options, collapsed, today)
}
// }}}

// compose {{{
pub fn compose(
    plans: &[Shown],
    options: &Options,
    collapsed: &HashSet<Uuid>,
    today: NaiveDate,
) -> Scene {
    let entries_for = |shown: &Shown, who: Option<Uuid>| -> Vec<Entry> {
        let keep = who.map(|who| related(shown.plan, shown.state, who));
        if keep.as_ref().is_some_and(HashSet::is_empty) {
            return Vec::new();
        }
        plan_entries(shown, keep.as_ref(), collapsed)
    };
    let block_for = |who: Option<Uuid>| -> Block {
        if !options.boxed {
            let entries: Vec<Entry> = plans.iter().flat_map(|s| entries_for(s, who)).collect();
            return Block {
                arrangement: arrange(&entries),
                bands: Vec::new(),
            };
        }
        let mut block = Block::default();
        let mut lane = 0;
        // folded plans go under the open ones, as just their row
        let folded = |shown: &&Shown| collapsed.contains(&plan_mark(shown.id));
        let ordered = plans
            .iter()
            .filter(|s| !folded(s))
            .chain(plans.iter().filter(folded));
        for shown in ordered {
            let entries = entries_for(shown, who);
            if entries.is_empty() {
                continue;
            }
            let collapsed = folded(&shown);
            let inner = if collapsed {
                Arrangement::default()
            } else {
                arrange(&entries)
            };
            block
                .arrangement
                .placed
                .extend(inner.placed.into_iter().map(|mut p| {
                    p.lane += lane + 1;
                    p
                }));
            let lanes = 1 + inner.lanes;
            block.bands.push(PlanBand {
                id: shown.id,
                name: shown.plan.name().to_string(),
                collapsed,
                lane,
                lanes,
            });
            lane += lanes;
        }
        block.arrangement.lanes = lane;
        block
    };
    let mut unplaced = Vec::new();
    if !options.boxed {
        for shown in plans {
            let keep = options
                .only
                .map(|who| related(shown.plan, shown.state, who));
            let all = unplaced_of(shown, keep.as_ref());
            unplaced.extend(all.into_iter().filter(|u| options.dropped || !u.dropped));
        }
    }
    unplaced.sort_by(|a, b| a.name.cmp(&b.name).then(a.node.id().cmp(&b.node.id())));

    let (block, drafts) = match &options.split {
        None => (block_for(options.only), Vec::new()),
        Some(people) => {
            let drafts: Vec<(Uuid, String, Block)> = people
                .iter()
                .map(|(who, name)| (*who, name.clone(), block_for(Some(*who))))
                .collect();
            (Block::default(), drafts)
        }
    };
    let spans = block
        .arrangement
        .placed
        .iter()
        .chain(drafts.iter().flat_map(|d| d.2.arrangement.placed.iter()))
        .map(|p| p.span);
    let first = spans.clone().map(|s| s.0).min();
    let origin = first.map_or(today, |first| first.min(today));
    let last = spans.map(|s| s.1).max().unwrap_or(origin);

    let (arrangement, plan_bands, sections) = if options.split.is_some() {
        lay_out(plans, options, drafts, origin, last.max(today))
    } else {
        (block.arrangement, block.bands, Vec::new())
    };
    let mut index = HashMap::new();
    for (i, p) in arrangement.placed.iter().enumerate() {
        index.entry(p.mark).or_insert(i);
    }
    let mut owners = HashMap::new();
    for shown in plans {
        owners.insert(plan_mark(shown.id), shown.id);
        for node in model::nodes(shown.plan) {
            owners.insert(node.id(), shown.id);
        }
    }
    Scene {
        origin,
        last_day: (last - origin).num_days() as f64,
        arrangement,
        unplaced,
        sections,
        plan_bands,
        owners,
        shared: shared_among(plans),
        tied: plans
            .iter()
            .flat_map(|s| s.plan.milestones().iter())
            .filter(|(_, m)| m.tie().is_some())
            .map(|(id, _)| PlanNode::Milestone(*id))
            .collect(),
        index,
    }
}

fn shared_among(plans: &[Shown]) -> HashMap<Mark, Vec<Mark>> {
    let mut by_original: HashMap<(ShortId, Uuid), Vec<Mark>> = HashMap::new();
    for shown in plans {
        for (id, m) in shown.plan.milestones() {
            let original = m
                .shared_from()
                .map_or((shown.id, *id), |f| (f.plan, f.milestone));
            by_original
                .entry(original)
                .or_default()
                .push(PlanNode::Milestone(*id));
        }
    }
    let mut shared = HashMap::new();
    for marks in by_original.into_values().filter(|m| m.len() > 1) {
        for mark in &marks {
            let others = marks.iter().filter(|m| *m != mark).copied().collect();
            shared.insert(*mark, others);
        }
    }
    shared
}
// }}}

// lay_out {{{
fn lay_out(
    plans: &[Shown],
    options: &Options,
    drafts: Vec<(Uuid, String, Block)>,
    origin: NaiveDate,
    last: NaiveDate,
) -> (Arrangement, Vec<PlanBand>, Vec<Section>) {
    let from = origin - Days::new(LOAD_BEHIND);
    let to = last + Days::new(LOAD_AHEAD);
    let mut placed = Vec::new();
    let mut bands = Vec::new();
    let mut sections = Vec::new();
    let mut lane = 0;
    for (who, name, inner) in drafts {
        // an empty lane between people
        if !sections.is_empty() {
            lane += 1;
        }
        let mut shown_hours: BTreeMap<NaiveDate, u32> = BTreeMap::new();
        for shown in plans {
            for task in shown.state.into_iter().flat_map(|s| s.tasks.values()) {
                for (day, hours) in task
                    .assignments
                    .get(&Assignee::User(who))
                    .into_iter()
                    .flatten()
                {
                    *shown_hours.entry(*day).or_default() += u32::from(hours.get());
                }
            }
        }
        let days = (options.load)(who, from, to)
            .into_iter()
            .enumerate()
            .map(|(i, (booked, capacity))| {
                let day = from + Days::new(i as u64);
                let shown = shown_hours.get(&day).copied().unwrap_or(0).min(booked);
                Load {
                    booked,
                    shown,
                    capacity,
                }
            })
            .collect();
        let first_inner = lane + 1;
        let lanes = 1 + inner.arrangement.lanes;
        placed.extend(inner.arrangement.placed.into_iter().map(|mut p| {
            p.lane += first_inner;
            p
        }));
        bands.extend(inner.bands.into_iter().map(|mut b| {
            b.lane += first_inner;
            b
        }));
        sections.push(Section {
            who,
            name,
            face: options.faces,
            lane,
            lanes,
            from,
            days,
        });
        lane += lanes;
    }
    (
        Arrangement {
            placed,
            lanes: lane,
        },
        bands,
        sections,
    )
}

// }}}

// related {{{
/// What of a plan is about someone: the tasks the schedule books them on and the groups those
/// are in, then whatever is linked to those by dependencies in either direction, chained on
/// through milestones, buffers and delays. The chain stops at other people's tasks and at groups
/// with none of theirs in them. Every group above what is kept is kept too.
pub fn related(plan: &Plan, state: Option<&PlanVolatileState>, who: Uuid) -> HashSet<PlanNode> {
    let Some(state) = state else {
        return HashSet::new();
    };
    let mine: Vec<PlanNode> = state
        .tasks
        .iter()
        .filter(|(id, t)| {
            t.assignments.contains_key(&Assignee::User(who)) && plan.tasks().contains_key(id)
        })
        .map(|(id, _)| PlanNode::Task(*id))
        .collect();
    let groups_above = |node: PlanNode| {
        let mut groups = Vec::new();
        let mut at = model::parent_of(plan, node);
        while let Parent::Node(group) = at {
            groups.push(PlanNode::TaskGroup(group));
            at = model::parent_of(plan, PlanNode::TaskGroup(group));
        }
        groups
    };
    let mut keep: HashSet<PlanNode> = mine.iter().copied().collect();
    keep.extend(mine.iter().flat_map(|t| groups_above(*t)));

    let mut dependents: HashMap<PlanNode, Vec<PlanNode>> = HashMap::new();
    for node in model::nodes(plan) {
        for before in model::dependencies(plan, node) {
            dependents.entry(before).or_default().push(node);
        }
    }
    let mut queue: Vec<PlanNode> = keep.iter().copied().collect();
    while let Some(node) = queue.pop() {
        let next = model::dependencies(plan, node)
            .into_iter()
            .chain(dependents.get(&node).into_iter().flatten().copied());
        for other in next {
            // tasks and groups are only kept when they are the person's, which they already are
            let passes = matches!(
                other,
                PlanNode::Milestone(_) | PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_)
            );
            if passes && keep.insert(other) {
                queue.push(other);
            }
        }
    }
    for node in keep.clone() {
        keep.extend(groups_above(node));
    }
    keep
}
// }}}

// plan_entries {{{
fn plan_entries(
    shown: &Shown,
    keep: Option<&HashSet<PlanNode>>,
    collapsed: &HashSet<Uuid>,
) -> Vec<Entry> {
    let (plan, state) = (shown.plan, shown.state);
    let targets: HashSet<PlanNode> = plan.targets().values().map(|t| t.node()).collect();
    let mut children: HashMap<Parent, Vec<PlanNode>> = HashMap::new();
    for node in model::nodes(plan) {
        if keep.is_some_and(|k| !k.contains(&node)) || model::span_of(state, node).is_none() {
            continue;
        }
        children
            .entry(model::parent_of(plan, node))
            .or_default()
            .push(node);
    }
    let context = Context {
        plan,
        hours: shown.hours,
        state,
        collapsed,
        targets: &targets,
        children: &children,
    };
    context.entries(Parent::Plan)
}

fn unplaced_of(shown: &Shown, keep: Option<&HashSet<PlanNode>>) -> Vec<Unplaced> {
    let (plan, state) = (shown.plan, shown.state);
    model::nodes(plan)
        .into_iter()
        .filter(|node| keep.is_none_or(|k| k.contains(node)))
        .filter(|node| model::span_of(state, *node).is_none())
        .map(|node| {
            let reason = state.and_then(|s| s.unscheduled.get(&node)).copied();
            Unplaced {
                node,
                name: node_name(plan, node),
                reason: reason
                    .map_or("Not scheduled yet", model::reason)
                    .to_string(),
                dropped: reason == Some(UnscheduledReason::Dropped),
            }
        })
        .collect()
}

// }}}

// impl Context {{{
impl Context<'_> {
    fn entries(&self, parent: Parent) -> Vec<Entry> {
        let nodes = self.children.get(&parent).into_iter().flatten().copied();
        nodes
            .filter_map(|node| {
                let span = model::span_of(self.state, node)?;
                let members = match node {
                    PlanNode::TaskGroup(id) => self.entries(Parent::Node(id)),
                    _ => Vec::new(),
                };
                let (name, span) = match node {
                    PlanNode::PlanBuffer(id) => match self.plan.plan_buffers().get(&id) {
                        Some(buffer) if buffer.name().is_some() => {
                            (node_name(self.plan, node), self.buffer(id, span).1)
                        }
                        _ => self.buffer(id, span),
                    },
                    // an unnamed delay's shape tells it from a buffer, so it shows only its days
                    PlanNode::PlanDelay(id) => match self.plan.plan_delays().get(&id) {
                        Some(delay) if delay.name().is_none() => {
                            (format!("{}d", delay.duration()), span)
                        }
                        _ => (node_name(self.plan, node), span),
                    },
                    _ => (node_name(self.plan, node), span),
                };
                Some(Entry {
                    node,
                    name,
                    kind: kind_of(node),
                    span,
                    look: model::look_of(self.plan, self.state, node),
                    violated: self.state.is_some_and(|s| s.constraint_violations.contains_key(&node)),
                    pinned: matches!(node, PlanNode::PlanBuffer(id)
                        if self.plan.plan_buffers().get(&id).is_some_and(|b| b.set_start_day().is_some())),
                    target: self.targets.contains(&node),
                    members,
                    collapsed: matches!(node, PlanNode::TaskGroup(id) if self.collapsed.contains(&id)),
                })
            })
            .collect()
    }
}

impl Context<'_> {
    /// Its label is the working days left, and the days given when they differ. A buffer with no
    /// days left still spans a day, to be clickable
    fn buffer(&self, id: Uuid, span: (NaiveDate, NaiveDate)) -> (String, (NaiveDate, NaiveDate)) {
        let availability = self.hours;
        let now = span
            .0
            .iter_days()
            .take_while(|d| *d < span.1)
            .filter(|d| availability.value_on(*d).is_working())
            .count();
        let given = self
            .plan
            .plan_buffers()
            .get(&id)
            .map_or(0, |b| *b.duration() as usize);
        let name = if now == given {
            format!("{now}d")
        } else {
            format!("{now}d ({given}d)")
        };
        (name, (span.0, span.1.max(span.0 + chrono::Days::new(1))))
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use plinko::{
        common::{crud::Crud, dates::DateRange, short_id::ShortId},
        planner::items::{
            dependency::PlanNode,
            task::{self, NewTask, TaskPatch},
        },
        planner::{plan::NewPlan, plan_update::PlanUpdate},
        scheduler::state::UnscheduledReason,
    };

    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2024, 1, day).unwrap()
    }

    fn scheduled(state: &mut PlanVolatileState, id: Uuid, from: u32, to: u32) {
        state.tasks.insert(
            id,
            task::VolatileState {
                date_range: DateRange::new(d(from), d(to)).unwrap(),
                assignments: Default::default(),
                workers: Default::default(),
            },
        );
    }

    #[test]
    fn items_get_lanes_leaves_are_marked_and_the_unscheduled_are_listed() {
        let mut plan = Plan::from(NewPlan {
            public: false,
            id: ShortId::new(),
            name: "P".to_string(),
        });
        let ids: Vec<Uuid> = (1..=3).map(Uuid::from_u128).collect();
        for (i, id) in ids.iter().enumerate() {
            let new = NewTask {
                id: *id,
                name: format!("T{i}"),
                parent: Parent::Plan,
            };
            plan.apply_update(PlanUpdate::Task(Crud::Add(new))).unwrap();
        }
        // T1 waits for T0
        let patch = TaskPatch {
            id: ids[1],
            dependencies: Some(vec![PlanNode::Task(ids[0])]),
            ..Default::default()
        };
        plan.apply_update(PlanUpdate::Task(Crud::Update(patch)))
            .unwrap();
        let mut state = PlanVolatileState::default();
        scheduled(&mut state, ids[0], 3, 5);
        scheduled(&mut state, ids[1], 6, 8);
        state
            .unscheduled
            .insert(PlanNode::Task(ids[2]), UnscheduledReason::NoEligibleWorkers);

        let scene = build(&plan, Some(&state), &HashSet::new(), d(1));
        assert_eq!(scene.origin, d(1));
        let get = |name: &str| {
            scene
                .arrangement
                .placed
                .iter()
                .find(|p| p.name == name)
                .unwrap()
        };
        // T0 and T1 in the first lane with a day between them
        assert_eq!(scene.arrangement.placed.len(), 2);
        assert_eq!((get("T0").lane, get("T1").lane), (0, 0));
        assert_eq!(scene.last_day, 7.0);
        assert_eq!(scene.unplaced.len(), 1);
        assert_eq!(scene.unplaced[0].name, "T2");
        assert!(scene.unplaced[0].reason.contains("eligible"));
    }

    #[test]
    fn dropped_tasks_are_unplaced_only_when_asked_for_and_are_no_problem() {
        let mut plan = Plan::from(NewPlan {
            public: false,
            id: ShortId::new(),
            name: "P".to_string(),
        });
        let ids: Vec<Uuid> = (1..=2).map(Uuid::from_u128).collect();
        for (i, id) in ids.iter().enumerate() {
            let new = NewTask {
                id: *id,
                name: format!("T{i}"),
                parent: Parent::Plan,
            };
            plan.apply_update(PlanUpdate::Task(Crud::Add(new))).unwrap();
        }
        let mut state = PlanVolatileState::default();
        let reasons = [
            UnscheduledReason::NoEligibleWorkers,
            UnscheduledReason::Dropped,
        ];
        for (id, reason) in ids.iter().zip(reasons) {
            state.unscheduled.insert(PlanNode::Task(*id), reason);
        }
        let hours = RuleSet::default();
        let shown = Shown {
            id: ShortId::default(),
            plan: &plan,
            state: Some(&state),
            hours: &hours,
        };
        let unplaced = |dropped: bool| {
            let options = Options {
                boxed: false,
                only: None,
                split: None,
                faces: false,
                dropped,
                load: &|_, _, _| Vec::new(),
            };
            let scene = compose(&[shown], &options, &HashSet::new(), d(1));
            let names = scene.unplaced.iter().map(|u| (u.name.clone(), u.dropped));
            names.collect::<Vec<_>>()
        };
        assert_eq!(unplaced(false), [("T0".to_string(), false)]);
        assert_eq!(
            unplaced(true),
            [("T0".to_string(), false), ("T1".to_string(), true)]
        );
    }

    #[test]
    fn a_person_gets_their_tasks_the_milestones_next_to_them_and_their_groups() {
        use plinko::{
            availability::workload::Workload,
            planner::items::{
                milestone::{MilestonePatch, NewMilestone},
                task_group::NewTaskGroup,
            },
        };
        let mut plan = Plan::from(NewPlan {
            public: false,
            id: ShortId::new(),
            name: "P".to_string(),
        });
        let id = Uuid::from_u128;
        let group = NewTaskGroup {
            id: id(10),
            name: "G".to_string(),
            parent: Parent::Plan,
        };
        plan.apply_update(PlanUpdate::TaskGroup(Crud::Add(group)))
            .unwrap();
        for (n, parent) in [(1, Parent::Node(id(10))), (2, Parent::Plan)] {
            let new = NewTask {
                id: id(n),
                name: format!("T{n}"),
                parent,
            };
            plan.apply_update(PlanUpdate::Task(Crud::Add(new))).unwrap();
        }
        // M20 follows my task, M21 someone else's, M22 my group and M23 follows M22
        let after_of = |n: u128| match n {
            20 => PlanNode::Task(id(1)),
            21 => PlanNode::Task(id(2)),
            22 => PlanNode::TaskGroup(id(10)),
            _ => PlanNode::Milestone(id(22)),
        };
        for n in [20, 21, 22, 23] {
            let new = NewMilestone {
                shared_from: None,
                id: id(n),
                name: format!("M{n}"),
                parent: Parent::Plan,
            };
            plan.apply_update(PlanUpdate::Milestone(Crud::Add(new)))
                .unwrap();
            let patch = MilestonePatch {
                id: id(n),
                dependencies: Some(vec![after_of(n)]),
                ..Default::default()
            };
            plan.apply_update(PlanUpdate::Milestone(Crud::Update(patch)))
                .unwrap();
        }
        let mut state = PlanVolatileState::default();
        scheduled(&mut state, id(1), 3, 6);
        scheduled(&mut state, id(2), 3, 6);
        state.task_groups.insert(
            id(10),
            plinko::planner::items::task_group::VolatileState {
                date_range: DateRange::new(d(3), d(6)).unwrap(),
            },
        );
        let who = id(99);
        let hours: BTreeMap<NaiveDate, Workload> = (3..6)
            .map(|d_| (d(d_), Workload::new(8).unwrap()))
            .collect();
        state
            .tasks
            .get_mut(&id(1))
            .unwrap()
            .assignments
            .insert(Assignee::User(who), hours);

        let mine = related(&plan, Some(&state), who);
        let expected: HashSet<PlanNode> = [
            PlanNode::Task(id(1)),
            PlanNode::Milestone(id(20)),
            PlanNode::Milestone(id(22)),
            PlanNode::Milestone(id(23)),
            PlanNode::TaskGroup(id(10)),
        ]
        .into_iter()
        .collect();
        assert_eq!(mine, expected);

        // split, with a day of work on a plan not shown: the band, the lane of that work, then
        // the group with the task in it; the other person has only their band
        let hours = RuleSet::default();
        let shown = [Shown {
            id: ShortId::new(),
            plan: &plan,
            state: Some(&state),
            hours: &hours,
        }];
        let load = |person: Uuid, from: NaiveDate, to: NaiveDate| -> Vec<(u32, u8)> {
            from.iter_days()
                .take_while(|day| *day <= to)
                .map(|day| {
                    let task = (d(3)..d(6)).contains(&day);
                    let other = day == d(8);
                    let booked = if person == who && (task || other) {
                        8
                    } else {
                        0
                    };
                    (booked, 8)
                })
                .collect()
        };
        let options = Options {
            boxed: false,
            only: None,
            split: Some(vec![(who, "Me".to_string()), (id(98), "You".to_string())]),
            faces: true,
            dropped: false,
            load: &load,
        };
        let scene = compose(&shown, &options, &HashSet::new(), d(1));
        let lanes: Vec<(usize, usize)> = scene.sections.iter().map(|s| (s.lane, s.lanes)).collect();
        assert_eq!(lanes, vec![(0, 3), (4, 1)]);
        let me = &scene.sections[0];
        let on = |day: NaiveDate| me.days[(day - me.from).num_days() as usize];
        assert_eq!((on(d(4)).booked, on(d(4)).shown), (8, 8));
        assert_eq!((on(d(8)).booked, on(d(8)).shown), (8, 0));
        assert_eq!(scene.placed(PlanNode::TaskGroup(id(10))).unwrap().lane, 1);
        assert_eq!(scene.placed(PlanNode::Task(id(1))).unwrap().lane, 2);
        assert!(scene.placed(PlanNode::Task(id(2))).is_none());
    }
}
// }}}
