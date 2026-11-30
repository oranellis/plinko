// modules{{{
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use uuid::Uuid;

use crate::{common::error::PlinkoResult, traits::patch::Patchable};
// }}}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanUserData {
    tags: HashSet<Uuid>,
}

// impl User{{{
impl PlanUserData {
    /// Takes its tags, which are the tenant's now
    pub(crate) fn take_tags(&mut self) -> HashSet<Uuid> {
        std::mem::take(&mut self.tags)
    }

    pub fn tags(&self) -> &HashSet<Uuid> {
        &self.tags
    }
}

impl From<NewPlanUser> for PlanUserData {
    fn from(_: NewPlanUser) -> Self {
        Self::default()
    }
}

impl Patchable<PlanUserDataPatch> for PlanUserData {
    fn apply_patch(&mut self, patch: PlanUserDataPatch) -> PlinkoResult<()> {
        if let Some(t) = patch.tags {
            self.tags = t
        }
        Ok(())
    }
}
// }}}

// PlanUserData supporting types {{{
/// Lets anyone in the tenant group be allocated tasks
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanUserGroupData;

#[derive(Clone, Serialize, Deserialize)]
pub struct NewPlanUserGroup {
    pub id: Uuid,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct PlanUserGroupPatch {
    pub id: Uuid,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewPlanUser {
    pub id: Uuid,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct PlanUserDataPatch {
    pub id: Uuid,
    pub tags: Option<HashSet<Uuid>>,
}
// }}}

// impl PlanUserGroupData {{{
impl From<NewPlanUserGroup> for PlanUserGroupData {
    fn from(_: NewPlanUserGroup) -> Self {
        Self
    }
}

impl Patchable<PlanUserGroupPatch> for PlanUserGroupData {
    fn apply_patch(&mut self, _patch: PlanUserGroupPatch) -> PlinkoResult<()> {
        Ok(())
    }
}
// }}}
