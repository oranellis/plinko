// modules {{{
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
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
    /// The workers it asks for, in the order they were added
    allocations: Vec<Allocation>,
    /// Only worked on days every one of them allows
    affinities: ItemAffinities,
    /// Who worked each allocation, by its id. Filled in when the task starts, by default with
    /// whoever was last scheduled. Allocations without an entry fall back to the scheduler's
    /// choice, or the named user.
    actual_workers: HashMap<Uuid, Assignee>,
    description: Option<String>,
    data: DataBlocks,
    persistent_state: PersistentState,
}

// impl Task {{{
impl Task {
    core_accessors!();

    pub fn name(&self) -> &str {
        &self.name
    }

    /// `worker`'s allocation asks for a placeholder instead, keeping its hours and record
    pub(crate) fn hand_to_placeholder(&mut self, worker: &Worker) {
        for allocation in &mut self.allocations {
            if allocation.worker == *worker {
                allocation.worker = Worker::Placeholder;
            }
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

    pub fn allocations(&self) -> &[Allocation] {
        &self.allocations
    }

    pub fn affinities(&self) -> &ItemAffinities {
        &self.affinities
    }

    /// The id of the allocation asking for `worker`, the first of them for a placeholder
    pub fn allocation_of(&self, worker: &Worker) -> Option<Uuid> {
        self.allocations
            .iter()
            .find(|a| a.worker == *worker)
            .map(|a| a.id)
    }

    pub fn actual_workers(&self) -> &HashMap<Uuid, Assignee> {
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
            allocations: Vec::new(),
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
        crate::traits::patch::take!(self, patch; name, duration, time_constraint, allocations => normalised);
        if let Some(a) = patch.affinities {
            self.affinities.apply(a);
        }
        crate::traits::patch::take!(self, patch; actual_workers, persistent_state);
        let mut asked = HashSet::new();
        let twice = self
            .allocations
            .iter()
            .filter(|a| a.worker != Worker::Placeholder)
            .any(|a| !asked.insert(&a.worker));
        let mut ids = HashSet::new();
        if twice || !self.allocations.iter().all(|a| ids.insert(a.id)) {
            return Err(PlinkoError::WorkerTwice(*self.id()));
        }
        if self.actual_workers.keys().any(|id| !ids.contains(id)) {
            return Err(PlinkoError::UnknownWorkerSlot(*self.id()));
        }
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
    /// By allocation id
    pub workers: HashMap<Uuid, Assignee>,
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

/// One worker a task asks for. Its id stays as who it asks for changes, so a record of who
/// worked it stays too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Allocation {
    pub id: Uuid,
    pub worker: Worker,
    /// A day
    pub hours: Workload,
}

impl Allocation {
    pub fn new(worker: Worker, hours: u8) -> Self {
        Self {
            id: Uuid::new_v4(),
            worker,
            hours: Workload::new_const(hours.min(8)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Worker {
    User(Uuid),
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
    /// Everyone in the plan who matches works it, each for the allocation's hours, rather than
    /// one of them
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub everyone: bool,
}

impl Collection {
    pub fn new(group: Option<Uuid>, tags: impl IntoIterator<Item = Uuid>) -> Self {
        let mut tags: Vec<Uuid> = tags.into_iter().collect();
        tags.sort();
        tags.dedup();
        Self {
            group,
            tags,
            everyone: false,
        }
    }

    /// The same people, everyone of them or one
    pub fn everyone(self, everyone: bool) -> Self {
        Self { everyone, ..self }
    }
}

impl Worker {
    /// A collection's tags in order without repeats, so equal ones are one worker
    pub fn normalised(self) -> Self {
        match self {
            Worker::Collection(c) => {
                Worker::Collection(Collection::new(c.group, c.tags).everyone(c.everyone))
            }
            other => other,
        }
    }
}

fn normalised(allocations: Vec<Allocation>) -> Vec<Allocation> {
    allocations
        .into_iter()
        .map(|a| Allocation {
            worker: a.worker.normalised(),
            ..a
        })
        .collect()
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
    pub allocations: Option<Vec<Allocation>>,
    pub affinities: Option<ItemAffinitiesPatch>,
    pub actual_workers: Option<HashMap<Uuid, Assignee>>,
    pub persistent_state: Option<PersistentState>,
}
// }}}
