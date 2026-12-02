// modules{{{
use serde::{Deserialize, Serialize};

use uuid::Uuid;

use crate::{common::error::PlinkoResult, traits::patch::Patchable};
// }}}

/// Someone in the plan, added by name, through a group the plan takes in, or both. They stay
/// while either holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanUserData {
    /// Added by name; everyone saved before groups were was
    #[serde(default = "added_by_name")]
    explicit: bool,
    /// In one of the plan's groups, or a group below one, as of the tenant's last check
    #[serde(default)]
    enrolled: bool,
}

fn added_by_name() -> bool {
    true
}

// impl PlanUserData {{{
impl PlanUserData {
    pub fn explicit(&self) -> bool {
        self.explicit
    }

    pub fn enrolled(&self) -> bool {
        self.enrolled
    }

    pub(crate) fn set_explicit(&mut self, explicit: bool) {
        self.explicit = explicit;
    }

    pub(crate) fn set_enrolled(&mut self, enrolled: bool) {
        self.enrolled = enrolled;
    }

    /// Through a group only
    pub(crate) fn by_group() -> Self {
        Self {
            explicit: false,
            enrolled: true,
        }
    }
}

impl From<NewPlanUser> for PlanUserData {
    fn from(_: NewPlanUser) -> Self {
        Self {
            explicit: true,
            enrolled: false,
        }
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
