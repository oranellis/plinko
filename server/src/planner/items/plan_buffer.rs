// modules {{{
use crate::helpers::double_option;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

use crate::{
    common::{dates::DateRange, error::PlinkoResult},
    helpers::functions::check_id_match,
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::resources::affinity::BaseAffinity,
    traits::patch::Patchable,
};
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanBuffer {
    id: Uuid,
    parent: Parent,
    dependencies: Vec<PlanNode>,
    set_start_day: Option<NaiveDate>,
    duration: u32,
    /// Its days are counted on the days every one of them allows
    #[serde(default)]
    affinities: HashSet<Uuid>,
    #[serde(default)]
    base_affinity: BaseAffinity,
}

// impl PlanBuffer {{{
impl PlanBuffer {
    pub fn parent(&self) -> Parent {
        self.parent
    }

    pub fn id(&self) -> &Uuid {
        &self.id
    }

    pub fn dependencies(&self) -> &Vec<PlanNode> {
        &self.dependencies
    }

    pub fn set_start_day(&self) -> &Option<NaiveDate> {
        &self.set_start_day
    }

    pub fn affinities(&self) -> &HashSet<Uuid> {
        &self.affinities
    }

    pub fn base_affinity(&self) -> BaseAffinity {
        self.base_affinity
    }

    pub fn duration(&self) -> &u32 {
        &self.duration
    }
}

impl From<NewPlanBuffer> for PlanBuffer {
    fn from(new: NewPlanBuffer) -> Self {
        Self {
            id: new.id,
            parent: new.parent,
            dependencies: Vec::new(),
            set_start_day: None,
            duration: new.duration,
            affinities: HashSet::new(),
            base_affinity: BaseAffinity::default(),
        }
    }
}

impl Patchable<PlanBufferPatch> for PlanBuffer {
    fn apply_patch(&mut self, patch: PlanBufferPatch) -> PlinkoResult<()> {
        check_id_match(*self.id(), patch.id)?;

        if let Some(p) = patch.parent {
            self.parent = p;
        }
        if let Some(p) = patch.dependencies {
            self.dependencies = PlanNode::merged(p);
        }
        if let Some(p) = patch.set_start_day {
            self.set_start_day = p
        }
        if let Some(p) = patch.duration {
            self.duration = p;
        }
        if let Some(a) = patch.affinities {
            self.affinities = a;
        }
        if let Some(b) = patch.base_affinity {
            self.base_affinity = b;
        }
        Ok(())
    }
}
// }}}

// PlanBuffer supporting types {{{
/// Absent when the scheduler could not place the buffer
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VolatileState {
    pub date_range: DateRange,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewPlanBuffer {
    pub id: Uuid,
    pub parent: Parent,
    pub duration: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct PlanBufferPatch {
    pub id: Uuid,
    pub parent: Option<Parent>,
    pub dependencies: Option<Vec<PlanNode>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub set_start_day: Option<Option<NaiveDate>>,
    pub duration: Option<u32>,
    #[serde(default)]
    pub affinities: Option<HashSet<Uuid>>,
    #[serde(default)]
    pub base_affinity: Option<BaseAffinity>,
}
// }}}
