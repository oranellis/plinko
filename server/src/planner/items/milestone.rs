// modules{{{
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::{dates::TimeConstraint, error::PlinkoResult, short_id::ShortId},
    helpers::functions::check_id_match,
    planner::items::core::{ItemCore, core_accessors},
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::resources::data_block::DataBlocks,
    traits::patch::Patchable,
};
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Milestone {
    core: ItemCore,
    name: String,
    time_constraint: TimeConstraint,
    description: Option<String>,
    data: DataBlocks,
    persistent_state: PersistentState,
    shared_from: Option<SharedFrom>,
}

// impl Milestone{{{
impl Milestone {
    core_accessors!();

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn persistent_state(&self) -> &PersistentState {
        &self.persistent_state
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub(crate) fn set_description(&mut self, description: Option<String>) {
        self.description = description;
    }

    pub fn data(&self) -> &DataBlocks {
        &self.data
    }

    pub(crate) fn data_mut(&mut self) -> &mut DataBlocks {
        &mut self.data
    }

    pub fn time_constraint(&self) -> TimeConstraint {
        self.time_constraint
    }

    /// The milestone this is a copy of, in another plan
    pub fn shared_from(&self) -> Option<SharedFrom> {
        self.shared_from
    }

    /// Takes on what a copy shows of its original
    pub(crate) fn follow(&mut self, original: &Milestone) {
        self.name = original.name.clone();
        self.time_constraint = original.time_constraint;
        self.description = original.description.clone();
        self.persistent_state = original.persistent_state.clone();
    }
}

impl From<NewMilestone> for Milestone {
    fn from(new: NewMilestone) -> Self {
        Self {
            core: ItemCore::new(new.id, new.parent),
            name: new.name,
            time_constraint: TimeConstraint::None,
            description: None,
            data: DataBlocks::default(),
            persistent_state: PersistentState::default(),
            shared_from: new.shared_from,
        }
    }
}

impl Patchable<MilestonePatch> for Milestone {
    fn apply_patch(&mut self, patch: MilestonePatch) -> PlinkoResult<()> {
        check_id_match(*self.id(), patch.id)?;
        crate::traits::patch::take!(self.core, patch; parent, dependencies => PlanNode::merged);
        crate::traits::patch::take!(self, patch; name, time_constraint, persistent_state);
        Ok(())
    }
}
// }}}

// Milestone supporting types {{{
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistentState {
    pub actual_date: Option<NaiveDate>,
}

/// Absent when the scheduler could not place the milestone
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VolatileState {
    pub derived_status: DerivedStatus,
    pub date: NaiveDate,
}

/// Derived from what the milestone depends on
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DerivedStatus {
    #[default]
    NotStarted,
    InProgress,
    Completed,
}

/// Shared into another plan, a milestone is one point in time in both
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SharedFrom {
    pub plan: ShortId,
    pub milestone: Uuid,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewMilestone {
    pub id: Uuid,
    pub name: String,
    pub parent: Parent,
    /// Makes it a copy of a milestone in another plan, which its name and date constraint follow
    pub shared_from: Option<SharedFrom>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct MilestonePatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub parent: Option<Parent>,
    pub time_constraint: Option<TimeConstraint>,
    pub dependencies: Option<Vec<PlanNode>>,
    pub persistent_state: Option<PersistentState>,
}
// }}}

// impl VolatileState {{{
impl VolatileState {
    /// Exclusive, so dependents treat it like any other node
    pub fn end(&self) -> NaiveDate {
        self.date + chrono::Days::new(1)
    }
}
// }}}
