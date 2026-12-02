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
    #[serde(deserialize_with = "old::allocations")]
    allocations: Vec<Allocation>,
    /// Only worked on days every one of them allows
    affinities: ItemAffinities,
    /// Who worked each allocation, by its id. Filled in when the task starts, by default with
    /// whoever was last scheduled. Allocations without an entry fall back to the scheduler's
    /// choice, or the named user.
    #[serde(deserialize_with = "old::recorded")]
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
    /// A collection's tags in order without repeats, so equal ones are one worker
    pub fn normalised(self) -> Self {
        match self {
            Worker::Collection(c) => Worker::Collection(Collection::new(c.group, c.tags)),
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
    #[serde(default, deserialize_with = "old::some_allocations")]
    pub allocations: Option<Vec<Allocation>>,
    pub affinities: Option<ItemAffinitiesPatch>,
    #[serde(default, deserialize_with = "old::some_recorded")]
    pub actual_workers: Option<HashMap<Uuid, Assignee>>,
    pub persistent_state: Option<PersistentState>,
}
// }}}

// TODO(migrate): remove once the stored data is saved with allocation ids
// old {{{
/// Reads workers saved by worker rather than by allocation. An allocation's id comes from its
/// worker, so a record finds the allocation it was for.
mod old {
    use std::collections::HashMap;

    use serde::{Deserialize, Deserializer};
    use uuid::Uuid;

    use super::{Allocation, Assignee, Worker};
    use crate::availability::workload::Workload;

    fn id_of(worker: &Worker) -> Uuid {
        let bytes = crate::codec::encode(worker).unwrap_or_default();
        let fnv = |seed: u64| {
            bytes.iter().fold(seed, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        };
        let (high, low) = (fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142));
        Uuid::from_u64_pair(high, low)
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Allocations {
        Now(Vec<Allocation>),
        Then(HashMap<Worker, Workload>),
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Recorded {
        Now(HashMap<Uuid, Assignee>),
        Then(HashMap<Worker, Assignee>),
    }

    fn from_allocations(a: Allocations) -> Vec<Allocation> {
        match a {
            Allocations::Now(now) => now,
            Allocations::Then(then) => {
                let mut list: Vec<Allocation> = then
                    .into_iter()
                    .map(|(worker, hours)| Allocation {
                        id: id_of(&worker),
                        worker,
                        hours,
                    })
                    .collect();
                list.sort_by_key(|a| a.id);
                list
            }
        }
    }

    fn from_recorded(r: Recorded) -> HashMap<Uuid, Assignee> {
        match r {
            Recorded::Now(now) => now,
            Recorded::Then(then) => then.into_iter().map(|(w, a)| (id_of(&w), a)).collect(),
        }
    }

    pub fn allocations<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Allocation>, D::Error> {
        Allocations::deserialize(d).map(from_allocations)
    }

    pub fn recorded<'de, D: Deserializer<'de>>(d: D) -> Result<HashMap<Uuid, Assignee>, D::Error> {
        Recorded::deserialize(d).map(from_recorded)
    }

    pub fn some_allocations<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Vec<Allocation>>, D::Error> {
        Option::<Allocations>::deserialize(d).map(|a| a.map(from_allocations))
    }

    pub fn some_recorded<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<HashMap<Uuid, Assignee>>, D::Error> {
        Option::<Recorded>::deserialize(d).map(|r| r.map(from_recorded))
    }
}
// }}}
