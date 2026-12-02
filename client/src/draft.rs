//! An item's unsaved edits, applied to the plan only on save so they can be discarded whole.

// modules {{{

use chrono::{Duration, NaiveDate};
use leptos::prelude::*;
use plinko::{
    common::{
        crud::Crud,
        dates::{NodeConstraint, NodeEnd},
        short_id::ShortId,
    },
    planner::items::{
        dependency::PlanNode,
        milestone::{NewMilestone, SharedFrom},
        parent::Parent,
        plan_buffer::NewPlanBuffer,
        plan_delay::NewPlanDelay,
        task::{Allocation, NewTask, PersistentState, Worker},
        task_group::NewTaskGroup,
    },
    planner::{
        plan::{DefaultWorker, Plan},
        plan_update::PlanUpdate,
        resources::affinity::{BaseAffinity, ItemAffinities},
    },
};
use uuid::Uuid;

use crate::model::NodeKind;
use crate::{
    gantt::shift::{Held, Pin},
    model,
    sync::Sync,
};
// }}}

/// Who a new task asks for, half a day: whoever the plan gives new tasks, or its maker when only
/// their items show. A maker is only given one while they are in the plan.
fn default_allocation(plan: &Plan, me: Option<Uuid>, mine: bool) -> Allocation {
    let member = me.filter(|me| plan.users().contains_key(me));
    let worker = match (plan.scheduler_data().default_worker(), member) {
        (_, Some(me)) if mine => Worker::User(me),
        (DefaultWorker::Creator, Some(me)) => Worker::User(me),
        (DefaultWorker::Creator, None) | (DefaultWorker::Placeholder, _) => Worker::Placeholder,
        (DefaultWorker::Chosen(worker), _) => worker.clone(),
    };
    Allocation::new(worker, 4)
}

// constants {{{
pub const NEW_DAYS: u32 = 3;
// }}}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub node: PlanNode,
    /// Not in the plan yet, so saving adds it
    pub new: bool,
    /// Empty for a buffer, and for a delay shown by its days
    pub name: String,
    /// A milestone has no end to choose
    pub constraint: NodeConstraint,
    /// The last pin chosen (from the plan or moved since), which holding it again goes back to
    pub chosen: Option<Pin>,
    /// Workers and their hours a day, in the order added
    pub allocations: Vec<Allocation>,
    /// Tasks, delays and buffers only
    pub affinities: ItemAffinities,
    pub parent: Parent,
    pub dependencies: Vec<PlanNode>,
    pub dependents: Vec<PlanNode>,
    /// `None` for kinds without days
    pub duration: Option<u32>,
    /// Days the actual start and actual end are shifted by
    pub moved: (i32, i32),
    /// The lit card handle, which chart clicks then answer to
    pub pick: Option<Pick>,
    /// While its day is picked, where it would go, if not where it is
    pub aim: Option<NaiveDate>,
    /// A shared milestone's copy, whose name and date constraint are set in its own plan
    pub shared_from: Option<SharedFrom>,
}

// Draft supporting types {{{
/// What a chart click does while a card handle is lit
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// The item waits for what is clicked
    Before,
    /// What is clicked waits for the item
    After,
    /// The item goes in the group clicked, or the group of the item clicked
    Group,
    /// The day the item is held to moves to the day clicked
    Day,
}

// }}}

// impl Draft {{{
impl Draft {
    /// Its affinities as rows: the default, then the rest by name
    pub fn affinity_rows(&self, plan: &Plan) -> Vec<BaseAffinity> {
        let base = self.affinities.base;
        let mut rest: Vec<(String, Uuid)> = self
            .affinities
            .others
            .iter()
            .filter(|id| base.affinity() != Some(**id))
            .map(|id| {
                let name = plan.affinities().get(id).map(|a| a.name().to_string());
                (name.unwrap_or_default(), *id)
            })
            .collect();
        rest.sort();
        std::iter::once(base)
            .chain(rest.into_iter().map(|(_, id)| BaseAffinity::Affinity(id)))
            .collect()
    }

    /// Only the first row can be one of the built in ones
    pub fn set_affinity_row(&mut self, plan: &Plan, row: usize, to: BaseAffinity) {
        let rows = self.affinity_rows(plan);
        let affinities = &mut self.affinities;
        if row == 0 {
            affinities.base = to;
            if let Some(id) = to.affinity() {
                affinities.others.remove(&id);
            }
        } else if let (Some(was), Some(id)) =
            (rows.get(row).and_then(|r| r.affinity()), to.affinity())
        {
            affinities.others.remove(&was);
            affinities.others.insert(id);
        }
    }

    /// The last row is kept; taking away the first moves the next up to be the default
    pub fn remove_affinity_row(&mut self, plan: &Plan, row: usize) {
        let rows = self.affinity_rows(plan);
        if rows.len() < 2 {
            return;
        }
        if row == 0 {
            self.set_affinity_row(plan, 0, rows[1]);
        } else if let Some(id) = rows.get(row).and_then(|r| r.affinity()) {
            self.affinities.others.remove(&id);
        }
    }
    pub fn of(plan: &Plan, node: PlanNode) -> Option<Self> {
        let duration = match node {
            PlanNode::Task(id) => Some(plan.tasks().get(&id)?.duration()),
            PlanNode::PlanBuffer(id) => Some(*plan.plan_buffers().get(&id)?.duration()),
            PlanNode::PlanDelay(id) => Some(*plan.plan_delays().get(&id)?.duration()),
            PlanNode::Milestone(_) | PlanNode::TaskGroup(_) => None,
        };
        let (name, constraint) = match node {
            PlanNode::Task(id) => {
                let task = plan.tasks().get(&id)?;
                (task.name().to_string(), task.time_constraint())
            }
            PlanNode::Milestone(id) => {
                let milestone = plan.milestones().get(&id)?;
                let constraint = NodeConstraint {
                    constraint: milestone.time_constraint(),
                    ..NodeConstraint::default()
                };
                (milestone.name().to_string(), constraint)
            }
            PlanNode::TaskGroup(id) => {
                let group = plan.task_groups().get(&id)?;
                (group.name().to_string(), group.time_constraint())
            }
            PlanNode::PlanDelay(id) => {
                let name = plan.plan_delays().get(&id)?.name().unwrap_or_default();
                (name.to_string(), NodeConstraint::default())
            }
            PlanNode::PlanBuffer(id) => {
                let name = plan.plan_buffers().get(&id)?.name().unwrap_or_default();
                (name.to_string(), NodeConstraint::default())
            }
        };
        let task = match node {
            PlanNode::Task(id) => plan.tasks().get(&id),
            _ => None,
        };
        let allocations = task.map(|t| t.allocations().to_vec()).unwrap_or_default();
        let affinities = plan.item_affinities(node).cloned().unwrap_or_default();
        Some(Self {
            node,
            new: false,
            name,
            constraint,
            chosen: Pin::of(
                constraint.constraint,
                constraint.end == NodeEnd::End || matches!(node, PlanNode::Milestone(_)),
            ),
            allocations,
            affinities,
            parent: model::parent_of(plan, node),
            dependencies: model::dependencies(plan, node),
            dependents: model::dependents(plan, node),
            duration,
            moved: (0, 0),
            pick: None,
            aim: None,
            shared_from: match node {
                PlanNode::Milestone(id) => plan.milestones().get(&id)?.shared_from(),
                _ => None,
            },
        })
    }

    /// Added in the plan's default place, it takes the plan's default links one at a time,
    /// leaving out any that would make a loop
    pub fn new(plan: &Plan, node: PlanNode, parent: Parent) -> Self {
        let defaults = plan.scheduler_data();
        let duration = node.has_days().then_some(NEW_DAYS);
        let name = node.new_name();
        let mut draft = Self {
            node,
            new: true,
            name: name.to_string(),
            constraint: NodeConstraint::default(),
            chosen: None,
            allocations: Vec::new(),
            affinities: ItemAffinities::default(),
            parent,
            dependencies: Vec::new(),
            dependents: Vec::new(),
            duration,
            moved: (0, 0),
            pick: None,
            aim: None,
            shared_from: None,
        };
        if parent == defaults.default_parent() {
            for other in defaults.default_dependencies() {
                let _ = draft.link(plan, Pick::Before, *other);
            }
            for other in defaults.default_dependents() {
                let _ = draft.link(plan, Pick::After, *other);
            }
        }
        draft
    }

    /// `new` is the parent of an item being added; `None` opens one in the plan. `mine` is
    /// whether only the viewer's items show, which gives them a new task.
    pub fn open(
        sync: Sync,
        plan: ShortId,
        node: PlanNode,
        new: Option<Parent>,
        mine: bool,
    ) -> Option<Self> {
        let me = sync.me.get_untracked().map(|m| m.id);
        sync.with_plan_untracked(plan, |plan| match new {
            Some(parent) => {
                let mut draft = Self::new(plan, node, parent);
                if matches!(node, PlanNode::Task(_)) {
                    draft.allocations.push(default_allocation(plan, me, mine));
                }
                Some(draft)
            }
            None => Self::of(plan, node),
        })
    }

    /// Toggles a link: the other is waited for (`Pick::Before`) or waits (`Pick::After`).
    /// Refused if it would make a loop.
    pub fn toggle(&mut self, plan: &Plan, side: Pick, other: PlanNode) -> Result<(), String> {
        let mut next = self.clone();
        let list = match side {
            Pick::After => &mut next.dependents,
            _ => &mut next.dependencies,
        };
        match list.iter().position(|n| *n == other) {
            Some(at) => drop(list.remove(at)),
            None => list.push(other),
        }
        next.checked(plan)?;
        *self = next;
        Ok(())
    }

    /// Like `toggle`, but never unlinks
    pub fn link(&mut self, plan: &Plan, side: Pick, other: PlanNode) -> Result<(), String> {
        let linked = match side {
            Pick::After => self.dependents.contains(&other),
            _ => self.dependencies.contains(&other),
        };
        match linked {
            true => Ok(()),
            false => self.toggle(plan, side, other),
        }
    }

    /// Into the group dropped on, the group of the item dropped on, or the top level for nothing
    pub fn place(&mut self, plan: &Plan, over: Option<PlanNode>) -> Result<(), String> {
        let parent = match over {
            Some(PlanNode::TaskGroup(id)) => Parent::Node(id),
            Some(other) => model::parent_of(plan, other),
            None => Parent::Plan,
        };
        let mut next = self.clone();
        next.parent = parent;
        next.checked(plan)?;
        *self = next;
        Ok(())
    }

    /// Refuses a draft that makes a loop
    fn checked(&self, plan: &Plan) -> Result<(), String> {
        if self.dependencies.contains(&self.node) || self.dependents.contains(&self.node) {
            return Err("An item cannot wait for itself".to_string());
        }
        // the item as drafted, and what waits on it once its dependents change, over the plan
        let mut changes = vec![(self.node, self.parent, self.dependencies.clone())];
        let before = match self.new {
            true => Vec::new(),
            false => model::dependents(plan, self.node),
        };
        for other in before.iter().chain(&self.dependents) {
            let links = self.dependents.contains(other);
            if before.contains(other) == links || changes.iter().any(|(n, ..)| n == other) {
                continue;
            }
            let mut theirs = model::dependencies(plan, *other);
            theirs.retain(|d| *d != self.node);
            if links {
                theirs.push(self.node);
            }
            changes.push((*other, model::parent_of(plan, *other), theirs));
        }
        match plan.would_loop(&changes) {
            true => Err("That would make a loop of items waiting for each other".to_string()),
            false => Ok(()),
        }
    }

    /// A milestone is held by its end
    pub fn pin(&self) -> Option<Pin> {
        let end =
            self.constraint.end == NodeEnd::End || matches!(self.node, PlanNode::Milestone(_));
        Pin::of(self.constraint.constraint, end)
    }

    /// Cycles nothing held, first day held, last day held (a milestone: held or not). Until a
    /// day is chosen it uses the scheduled `first` and `last`; after that only the end changes.
    pub fn hold_next(&mut self, first: NaiveDate, last: NaiveDate) {
        let (start, end) = (
            Pin {
                day: first,
                held: Held::Earliest,
                end: false,
            },
            Pin {
                day: last,
                held: Held::Latest,
                end: true,
            },
        );
        let single = matches!(self.node, PlanNode::Milestone(_));
        let (start, end) = match self.chosen {
            Some(chosen) => (
                Pin {
                    end: false,
                    ..chosen
                },
                Pin {
                    end: true,
                    ..chosen
                },
            ),
            None => (start, end),
        };
        self.hold(match self.pin() {
            None if single => Some(end),
            None => Some(start),
            Some(pin) if !pin.end => Some(end),
            Some(_) => None,
        });
    }

    /// Also remembered in `chosen`
    pub fn hold_as(&mut self, held: Held) {
        if let Some(pin) = self.pin() {
            self.hold(Some(Pin { held, ..pin }));
            self.chosen = self.chosen.map(|chosen| Pin { held, ..chosen });
        }
    }

    /// Toggles the lit handle
    pub fn pick(&mut self, pick: Pick) {
        self.pick = Some(pick).filter(|p| self.pick != Some(*p));
        self.aim = None;
    }

    /// From the current aim, or from the pinned day if there is none
    pub fn aim_by(&mut self, days: i64) {
        if let Some(pin) = self.pin() {
            let from = self.aim.unwrap_or(pin.day);
            self.aim = from.checked_add_signed(Duration::days(days)).or(Some(from));
        }
    }

    /// Moves the pin to the aim and ends the picking
    pub fn aimed(&mut self) {
        if let Some(pin) = self.pin() {
            let day = self.aim.unwrap_or(pin.day);
            self.hold(Some(Pin { day, ..pin }));
            self.chosen = self.pin();
        }
        self.pick = None;
        self.aim = None;
    }

    /// `None` also ends any day picking
    pub fn hold(&mut self, pin: Option<Pin>) {
        if self.shared_from.is_some() {
            return;
        }
        if pin.is_none() {
            self.pick = self.pick.filter(|p| *p != Pick::Day);
        }
        self.constraint = match pin {
            Some(pin) => NodeConstraint {
                constraint: pin.constraint(),
                end: if pin.end {
                    NodeEnd::End
                } else {
                    NodeEnd::Start
                },
            },
            None => NodeConstraint::default(),
        };
    }

    /// The actual dates shifted by `moved`, never ending before they start
    pub fn dates(&self, state: PersistentState) -> PersistentState {
        let by = |day: NaiveDate, days: i32| day.checked_add_signed(Duration::days(days.into()));
        let start = state.actual_start_date.and_then(|d| by(d, self.moved.0));
        let end = state.actual_end_date.and_then(|d| by(d, self.moved.1));
        PersistentState {
            actual_start_date: start,
            actual_end_date: end.map(|e| start.map_or(e, |s| e.max(s))),
            ..state
        }
    }

    pub fn adding(&self) -> PlanUpdate {
        let name = self.name.clone();
        let (id, parent) = (self.node.id(), self.parent);
        match self.node {
            PlanNode::Task(_) => PlanUpdate::Task(Crud::Add(NewTask { id, name, parent })),
            PlanNode::Milestone(_) => PlanUpdate::Milestone(Crud::Add(NewMilestone {
                id,
                name,
                parent,
                shared_from: None,
            })),
            PlanNode::TaskGroup(_) => {
                PlanUpdate::TaskGroup(Crud::Add(NewTaskGroup { id, name, parent }))
            }
            PlanNode::PlanBuffer(_) => PlanUpdate::PlanBuffer(Crud::Add(NewPlanBuffer {
                id,
                name: Some(name.clone()).filter(|n| !n.is_empty()),
                parent,
                duration: self.duration.unwrap_or(NEW_DAYS),
            })),
            PlanNode::PlanDelay(_) => PlanUpdate::PlanDelay(Crud::Add(NewPlanDelay {
                id,
                name: Some(name).filter(|n| !n.is_empty()),
                parent,
                duration: self.duration.unwrap_or(NEW_DAYS),
            })),
        }
    }

    /// Replays the changes `self` made to `was` (as opened) onto `now`, so concurrent edits by
    /// others survive: only changed fields are taken, and lists keep others' additions and removals
    pub fn onto(&self, was: &Draft, now: Draft) -> Draft {
        fn pick<T: PartialEq + Clone>(mine: &T, was: &T, now: T) -> T {
            if mine == was { now } else { mine.clone() }
        }
        fn merge<T: PartialEq + Clone>(mine: &[T], was: &[T], mut now: Vec<T>) -> Vec<T> {
            now.retain(|n| mine.contains(n) || !was.contains(n));
            let added = mine.iter().filter(|m| !was.contains(m) && !now.contains(m));
            let added: Vec<T> = added.cloned().collect();
            now.extend(added);
            now
        }
        let others = |d: &Draft| d.affinities.others.iter().copied().collect::<Vec<_>>();
        let merged = merge(&others(self), &others(was), others(&now));
        Draft {
            name: pick(&self.name, &was.name, now.name),
            constraint: pick(&self.constraint, &was.constraint, now.constraint),
            chosen: pick(&self.chosen, &was.chosen, now.chosen),
            allocations: pick(&self.allocations, &was.allocations, now.allocations),
            affinities: ItemAffinities {
                base: pick(
                    &self.affinities.base,
                    &was.affinities.base,
                    now.affinities.base,
                ),
                others: merged.into_iter().collect(),
            },
            parent: pick(&self.parent, &was.parent, now.parent),
            dependencies: merge(&self.dependencies, &was.dependencies, now.dependencies),
            dependents: merge(&self.dependents, &was.dependents, now.dependents),
            duration: pick(&self.duration, &was.duration, now.duration),
            moved: self.moved,
            ..now
        }
    }

    /// Updates to items that stop waiting for it, then to those that start, once it is `node` in
    /// the plan. Its own update goes between, as it may come to wait on one that stops.
    pub fn dependent_updates(
        &self,
        plan: &Plan,
        node: PlanNode,
    ) -> (Vec<PlanUpdate>, Vec<PlanUpdate>) {
        let before = match self.new {
            true => Vec::new(),
            false => model::dependents(plan, self.node),
        };
        let changed = |other: &&PlanNode| before.contains(other) != self.dependents.contains(other);
        let all = before.iter().chain(&self.dependents).filter(changed);
        let mut seen: Vec<PlanNode> = Vec::new();
        let (mut released, mut linked) = (Vec::new(), Vec::new());
        for other in all {
            if seen.contains(other) {
                continue;
            }
            seen.push(*other);
            let mut theirs = model::dependencies(plan, *other);
            theirs.retain(|d| *d != self.node && *d != node);
            let links = self.dependents.contains(other);
            if links {
                theirs.push(node);
            }
            let update = PlanUpdate::set_dependencies(*other, theirs);
            match links {
                true => linked.push(update),
                false => released.push(update),
            }
        }
        (released, linked)
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;
    use plinko::{
        common::short_id::ShortId,
        planner::plan::{NewPlan, PlanSchedulerDataPatch},
    };

    #[test]
    fn showing_only_your_items_gives_you_a_new_task_while_you_are_in_the_plan() {
        let (mut plan, _, _) = plan();
        let me = Uuid::from_u128(7);
        let worker = |plan: &Plan, mine| default_allocation(plan, Some(me), mine).worker;
        let placeholders = PlanSchedulerDataPatch {
            default_worker: Some(DefaultWorker::Placeholder),
            ..Default::default()
        };
        plan.apply_update(PlanUpdate::SchedulerData(placeholders))
            .unwrap();
        assert_eq!(worker(&plan, true), Worker::Placeholder);
        plan.apply_update(PlanUpdate::join(me)).unwrap();
        assert_eq!(worker(&plan, false), Worker::Placeholder);
        assert_eq!(worker(&plan, true), Worker::User(me));
    }

    /// A plan of three tasks where the second waits for the first, and a group
    fn plan() -> (Plan, [PlanNode; 3], Uuid) {
        let mut plan = Plan::from(NewPlan {
            public: false,
            id: ShortId::new(),
            name: "P".to_string(),
        });
        let tasks = [1u128, 2, 3].map(|n| PlanNode::Task(Uuid::from_u128(n)));
        for task in tasks {
            let draft = Draft::new(&plan, task, Parent::Plan);
            plan.apply_update(draft.adding()).unwrap();
        }
        plan.apply_update(PlanUpdate::set_dependencies(tasks[1], vec![tasks[0]]))
            .unwrap();
        let group = Uuid::from_u128(9);
        let adding = Draft::new(&plan, PlanNode::TaskGroup(group), Parent::Plan);
        plan.apply_update(adding.adding()).unwrap();
        (plan, tasks, group)
    }

    #[test]
    fn a_click_links_and_another_takes_the_link_away() {
        let (plan, [a, b, c], _) = plan();
        let mut draft = Draft::of(&plan, c).unwrap();
        draft.toggle(&plan, Pick::Before, b).unwrap();
        draft.toggle(&plan, Pick::After, a).unwrap_err();
        assert_eq!(
            (&draft.dependencies, &draft.dependents),
            (&vec![b], &vec![])
        );
        draft.toggle(&plan, Pick::Before, b).unwrap();
        assert!(draft.dependencies.is_empty());
        // dropping a link that is there leaves it
        let mut second = Draft::of(&plan, b).unwrap();
        second.link(&plan, Pick::Before, a).unwrap();
        assert_eq!(second.dependencies, vec![a]);
        assert!(second.toggle(&plan, Pick::Before, b).is_err(), "itself");
    }

    #[test]
    fn a_new_item_takes_the_defaults_that_make_no_loop() {
        let (mut plan, [a, b, c], group) = plan();
        let patch = PlanSchedulerDataPatch {
            default_dependencies: Some(vec![c, a]),
            default_dependents: Some(vec![b]),
            ..Default::default()
        };
        plan.apply_update(PlanUpdate::SchedulerData(patch)).unwrap();
        // c now waits for b, so the new item cannot both wait for c and be waited for by b
        plan.apply_update(PlanUpdate::set_dependencies(c, vec![b]))
            .unwrap();
        let node = PlanNode::Task(Uuid::from_u128(7));
        let draft = Draft::new(&plan, node, Parent::Plan);
        assert_eq!((draft.dependencies, draft.dependents), (vec![c, a], vec![]));
        let inside = Draft::new(&plan, node, Parent::Node(group));
        assert!(inside.dependencies.is_empty() && inside.dependents.is_empty());
        let patch = PlanSchedulerDataPatch {
            default_group: Some(Some(group)),
            default_dependents: Some(vec![]),
            ..Default::default()
        };
        plan.apply_update(PlanUpdate::SchedulerData(patch)).unwrap();
        let grouped = Draft::new(&plan, node, Parent::Node(group));
        assert_eq!(grouped.dependencies, vec![c, a]);
        assert!(
            Draft::new(&plan, node, Parent::Plan)
                .dependencies
                .is_empty()
        );
    }

    #[test]
    fn a_new_item_is_checked_like_one_in_the_plan() {
        let (plan, [a, b, _], group) = plan();
        let node = PlanNode::Task(Uuid::from_u128(7));
        let mut draft = Draft::new(&plan, node, Parent::Plan);
        assert!(draft.new && draft.dependencies.is_empty());
        draft.toggle(&plan, Pick::Before, b).unwrap();
        // a waits for the new item, which waits for b, which waits for a
        assert!(draft.toggle(&plan, Pick::After, a).is_err());
        assert!(draft.dependents.is_empty());
        draft
            .place(&plan, Some(PlanNode::TaskGroup(group)))
            .unwrap();
        assert_eq!(draft.parent, Parent::Node(group));
        draft.place(&plan, Some(a)).unwrap();
        assert_eq!(draft.parent, Parent::Plan);
    }

    #[test]
    fn only_what_changed_among_the_dependents_is_updated() {
        let (plan, [a, b, c], _) = plan();
        let mut draft = Draft::of(&plan, a).unwrap();
        assert_eq!(draft.dependents, vec![b]);
        let (released, linked) = draft.dependent_updates(&plan, a);
        assert!(released.is_empty() && linked.is_empty());
        draft.toggle(&plan, Pick::After, c).unwrap();
        draft.toggle(&plan, Pick::After, b).unwrap();
        let (released, linked) = draft.dependent_updates(&plan, a);
        assert_eq!((released.len(), linked.len()), (1, 1));
    }

    #[test]
    fn what_waited_for_an_item_can_become_what_it_waits_for() {
        let (plan, [a, b, _], _) = plan();
        let mut draft = Draft::of(&plan, a).unwrap();
        draft.toggle(&plan, Pick::After, b).unwrap();
        assert!(draft.toggle(&plan, Pick::Before, b).is_ok());
        assert_eq!(draft.dependencies, vec![b]);
    }

    #[test]
    fn saving_keeps_what_others_changed_meanwhile() {
        let (plan, [a, b, c], _) = plan();
        let was = Draft::of(&plan, c).unwrap();
        // here the name was changed and b was linked
        let mut mine = was.clone();
        mine.name = "Mine".to_string();
        mine.dependencies.push(b);
        // someone else gave it days and linked a
        let mut now = was.clone();
        now.duration = Some(9);
        now.dependencies.push(a);
        let saved = mine.onto(&was, now);
        assert_eq!(saved.name, "Mine");
        assert_eq!(saved.duration, Some(9));
        assert_eq!(saved.dependencies, vec![a, b]);
    }
}
// }}}
