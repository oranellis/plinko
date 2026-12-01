// modules{{{
use serde::{Deserialize, Serialize};

use uuid::Uuid;

use crate::{common::error::PlinkoResult, traits::patch::Patchable};
// }}}

/// Someone in the plan, who has nothing of their own in it beyond being there
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanUserData {}

// impl PlanUserData {{{
impl From<NewPlanUser> for PlanUserData {
    fn from(_: NewPlanUser) -> Self {
        Self::default()
    }
}

impl Patchable<PlanUserDataPatch> for PlanUserData {
    fn apply_patch(&mut self, _patch: PlanUserDataPatch) -> PlinkoResult<()> {
        Ok(())
    }
}
// }}}

// PlanUserData supporting types {{{
#[derive(Clone, Serialize, Deserialize)]
pub struct NewPlanUser {
    pub id: Uuid,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct PlanUserDataPatch {
    pub id: Uuid,
}
// }}}
