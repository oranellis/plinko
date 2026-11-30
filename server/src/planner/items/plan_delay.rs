// modules {{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::helpers::double_option;
use crate::{
    common::{dates::DateRange, error::PlinkoResult},
    helpers::functions::check_id_match,
    planner::items::core::{ItemCore, core_accessors},
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::resources::affinity::{ItemAffinities, ItemAffinitiesPatch},
    traits::patch::Patchable,
};
// }}}

/// A wait of `duration` calendar days from when its dependencies end; nothing else moves it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanDelay {
    core: ItemCore,
    name: Option<String>,
    duration: u32,
    #[serde(default)]
    affinities: ItemAffinities,
}

// impl PlanDelay {{{
impl PlanDelay {
    core_accessors!();

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn affinities(&self) -> &ItemAffinities {
        &self.affinities
    }

    pub fn duration(&self) -> &u32 {
        &self.duration
    }
}

impl From<NewPlanDelay> for PlanDelay {
    fn from(new: NewPlanDelay) -> Self {
        Self {
            core: ItemCore::new(new.id, new.parent),
            name: new.name.filter(|n| !n.is_empty()),
            duration: new.duration,
            affinities: ItemAffinities::default(),
        }
    }
}

impl Patchable<PlanDelayPatch> for PlanDelay {
    fn apply_patch(&mut self, patch: PlanDelayPatch) -> PlinkoResult<()> {
        check_id_match(*self.id(), patch.id)?;

        if let Some(n) = patch.name {
            self.name = n.filter(|n| !n.is_empty());
        }
        crate::traits::patch::take!(self.core, patch; parent, dependencies => PlanNode::merged);
        crate::traits::patch::take!(self, patch; duration);
        if let Some(a) = patch.affinities {
            self.affinities.apply(a);
        }
        Ok(())
    }
}
// }}}

// PlanDelay supporting types {{{
/// Absent when the scheduler could not place the delay
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VolatileState {
    pub date_range: DateRange,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewPlanDelay {
    pub id: Uuid,
    pub name: Option<String>,
    pub parent: Parent,
    pub duration: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct PlanDelayPatch {
    pub id: Uuid,
    /// `Some(None)` clears the name
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub name: Option<Option<String>>,
    pub parent: Option<Parent>,
    pub dependencies: Option<Vec<PlanNode>>,
    pub duration: Option<u32>,
    #[serde(default)]
    pub affinities: Option<ItemAffinitiesPatch>,
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn delay(duration: u32) -> PlanDelay {
        PlanDelay::from(NewPlanDelay {
            id: Uuid::new_v4(),
            name: None,
            parent: Parent::Plan,
            duration,
        })
    }

    #[test]
    fn names_are_optional_and_clearable() {
        let mut d = delay(1);
        let id = *d.id();
        assert_eq!(d.name(), None);
        let rename = |name| PlanDelayPatch {
            id,
            name,
            ..Default::default()
        };
        let patch = rename(Some(Some("Cure".into())));
        d.apply_patch(patch).unwrap();
        assert_eq!(d.name(), Some("Cure"));
        d.apply_patch(rename(None)).unwrap();
        assert_eq!(d.name(), Some("Cure"));
        d.apply_patch(rename(Some(Some(String::new())))).unwrap();
        assert_eq!(d.name(), None);
    }
}
// }}}
