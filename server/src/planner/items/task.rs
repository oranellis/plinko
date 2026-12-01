// modules {{{
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

use crate::{
    availability::workload::Workload,
    common::{
        dates::{DateRange, NodeConstraint},
        error::{PlinkoError, PlinkoResult},
    },
    helpers::functions::check_id_match,
    planner::items::core::{ItemCore, core_accessors},
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::resources::{
        affinity::{ItemAffinities, ItemAffinitiesPatch},
        data_block::DataBlocks,
    },
    traits::patch::Patchable,
};
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    core: ItemCore,
    name: String,
    /// Working days, in one unbroken run
    duration: u32,
    time_constraint: NodeConstraint,
    /// Hours per day
    allocations: HashMap<Worker, Workload>,
    /// Only worked on days every one of them allows
    #[serde(default)]
    affinities: ItemAffinities,
    /// Filled in when the task starts, by default with whoever was last scheduled. Slots without
    /// an entry fall back to the scheduler's choice, or the named user.
    actual_workers: HashMap<Worker, Assignee>,
    description: Option<String>,
    data: DataBlocks,
    persistent_state: PersistentState,
}

// impl Task {{{
impl Task {
    core_accessors!();

    /// Gives every worker it asks for or has recorded as `f` makes it, and whether any changed
    pub(crate) fn map_workers(&mut self, f: impl Fn(&Worker) -> Worker) -> bool {
        let mut changed = false;
        let mut mapped = |w: &Worker| {
            let to = f(w);
            changed |= to != *w;
            to
        };
        self.allocations = self
            .allocations
            .iter()
            .map(|(w, h)| (mapped(w), *h))
            .collect();
        self.actual_workers = self
            .actual_workers
            .iter()
            .map(|(w, a)| (mapped(w), *a))
            .collect();
        changed
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// `worker`'s hours and record go to a placeholder, unless it asks for one already
    pub(crate) fn hand_to_placeholder(&mut self, worker: &Worker) {
        if let Some(hours) = self.allocations.remove(worker) {
            self.allocations.entry(Worker::Placeholder).or_insert(hours);
        }
        if let Some(who) = self.actual_workers.remove(worker) {
            self.actual_workers
                .entry(Worker::Placeholder)
                .or_insert(who);
        }
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub(crate) fn set_description(&mut self, description: Option<String>) {
        self.description = description;
    }

    /// At least 1
    pub fn duration(&self) -> u32 {
        self.duration
    }

    pub fn time_constraint(&self) -> NodeConstraint {
        self.time_constraint
    }

    pub fn allocations(&self) -> &HashMap<Worker, Workload> {
        &self.allocations
    }

    pub fn affinities(&self) -> &ItemAffinities {
        &self.affinities
    }

    pub fn actual_workers(&self) -> &HashMap<Worker, Assignee> {
        &self.actual_workers
    }

    pub fn data(&self) -> &DataBlocks {
        &self.data
    }

    pub(crate) fn data_mut(&mut self) -> &mut DataBlocks {
        &mut self.data
    }

    pub fn persistent_state(&self) -> PersistentState {
        self.persistent_state
    }
}

impl From<NewTask> for Task {
    fn from(new: NewTask) -> Self {
        Self {
            core: ItemCore::new(new.id, new.parent),
            name: new.name,
            duration: 1,
            time_constraint: NodeConstraint::default(),
            allocations: HashMap::new(),
            affinities: ItemAffinities::default(),
            actual_workers: HashMap::new(),
            description: None,
            data: DataBlocks::default(),
            persistent_state: PersistentState::default(),
        }
    }
}

impl Patchable<TaskPatch> for Task {
    fn apply_patch(&mut self, patch: TaskPatch) -> PlinkoResult<()> {
        check_id_match(*self.id(), patch.id)?;
        if patch.duration == Some(0) {
            return Err(PlinkoError::InvalidDuration);
        }

        crate::traits::patch::take!(self.core, patch; parent, dependencies => PlanNode::merged);
        crate::traits::patch::take!(self, patch; name, duration, time_constraint, allocations => current);
        if let Some(a) = patch.affinities {
            self.affinities.apply(a);
        }
        crate::traits::patch::take!(self, patch; actual_workers => current, persistent_state);
        Ok(())
    }
}
// }}}

// Task supporting types {{{
/// Recorded by users. A task put on hold ends that day (see `Plan::apply_update`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistentState {
    pub status: Status,
    pub actual_start_date: Option<NaiveDate>,
    pub actual_end_date: Option<NaiveDate>,
}

/// Absent when the scheduler could not place the task
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VolatileState {
    pub date_range: DateRange,
    /// Includes past days of work already done, and overruns of in-progress tasks
    pub assignments: HashMap<Assignee, BTreeMap<NaiveDate, Workload>>,
    pub workers: HashMap<Worker, Assignee>,
}

/// A `Worker` resolved to a person
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Assignee {
    User(Uuid),
    /// Unlimited, never conflicts with other work
    Placeholder,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Status {
    #[default]
    NotStarted,
    InProgress,
    OnHold,
    Completed,
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Worker {
    /// Read from old data only, and made a collection of the tag when applied
    Tag(Uuid),
    User(Uuid),
    /// Read from old data only, and made a collection of the group when applied
    UserGroup(Uuid),
    /// Always free, available per the plan's default availability
    Placeholder,
    Collection(Collection),
}

/// Anyone in the plan who is in the group, or anyone in the plan without one, and has all the tags
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Collection {
    pub group: Option<Uuid>,
    /// Sorted, with no repeats
    pub tags: Vec<Uuid>,
}

impl Collection {
    pub fn new(group: Option<Uuid>, tags: impl IntoIterator<Item = Uuid>) -> Self {
        let mut tags: Vec<Uuid> = tags.into_iter().collect();
        tags.sort();
        tags.dedup();
        Self { group, tags }
    }
}

impl Worker {
    /// What the old kinds of worker are now
    pub fn current(self) -> Self {
        match self {
            Worker::Tag(tag) => Worker::Collection(Collection::new(None, [tag])),
            Worker::UserGroup(group) => Worker::Collection(Collection::new(Some(group), [])),
            Worker::Collection(c) => Worker::Collection(Collection::new(c.group, c.tags)),
            other => other,
        }
    }
}

fn current<V>(workers: HashMap<Worker, V>) -> HashMap<Worker, V> {
    workers.into_iter().map(|(w, v)| (w.current(), v)).collect()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewTask {
    pub id: Uuid,
    pub name: String,
    pub parent: Parent,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct TaskPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub parent: Option<Parent>,
    pub duration: Option<u32>,
    pub time_constraint: Option<NodeConstraint>,
    pub dependencies: Option<Vec<PlanNode>>,
    pub allocations: Option<HashMap<Worker, Workload>>,
    #[serde(default)]
    pub affinities: Option<ItemAffinitiesPatch>,
    pub actual_workers: Option<HashMap<Worker, Assignee>>,
    pub persistent_state: Option<PersistentState>,
}
// }}}
