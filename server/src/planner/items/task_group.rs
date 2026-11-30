// modules {{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::{
        dates::{DateRange, NodeConstraint},
        error::PlinkoResult,
    },
    helpers::functions::check_id_match,
    planner::items::core::{ItemCore, core_accessors},
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::resources::data_block::DataBlocks,
    traits::patch::Patchable,
};
// }}}

// constants {{{
/// Calendar days a group with no members lasts
pub const EMPTY_DAYS: i64 = 3;
// }}}

/// Its dependencies decide when members can start; it then spans the first member's start to the
/// last member's end
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskGroup {
    core: ItemCore,
    name: String,
    time_constraint: NodeConstraint,
    description: Option<String>,
    data: DataBlocks,
}

// impl TaskGroup {{{
impl TaskGroup {
    core_accessors!();

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn time_constraint(&self) -> NodeConstraint {
        self.time_constraint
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
}

impl From<NewTaskGroup> for TaskGroup {
    fn from(new: NewTaskGroup) -> Self {
        Self {
            core: ItemCore::new(new.id, new.parent),
            name: new.name,
            time_constraint: NodeConstraint::default(),
            description: None,
            data: DataBlocks::default(),
        }
    }
}

impl Patchable<TaskGroupPatch> for TaskGroup {
    fn apply_patch(&mut self, patch: TaskGroupPatch) -> PlinkoResult<()> {
        check_id_match(*self.id(), patch.id)?;
        crate::traits::patch::take!(self.core, patch; dependencies => PlanNode::merged, parent);
        crate::traits::patch::take!(self, patch; name, time_constraint);
        Ok(())
    }
}
// }}}

// TaskGroup supporting types {{{
#[derive(Clone, Serialize, Deserialize)]
pub struct NewTaskGroup {
    pub id: Uuid,
    pub name: String,
    pub parent: Parent,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct TaskGroupPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub dependencies: Option<Vec<PlanNode>>,
    pub parent: Option<Parent>,
    pub time_constraint: Option<NodeConstraint>,
}

/// Absent when the scheduler could not place the group
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VolatileState {
    pub date_range: DateRange,
}
// }}}
