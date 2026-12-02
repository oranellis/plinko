// modules {{{
use crate::helpers::double_option;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::{dates::DateRange, error::PlinkoResult},
    helpers::functions::check_id_match,
    planner::items::core::{ItemCore, core_accessors},
    planner::items::{dependency::PlanNode, parent::Parent},
    planner::resources::affinity::{ItemAffinities, ItemAffinitiesPatch},
    traits::patch::Patchable,
};
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanBuffer {
    core: ItemCore,
    name: Option<String>,
    set_start_day: Option<NaiveDate>,
    duration: u32,
    affinities: ItemAffinities,
}

// impl PlanBuffer {{{
impl PlanBuffer {
    core_accessors!();

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn set_start_day(&self) -> &Option<NaiveDate> {
        &self.set_start_day
    }

    pub fn affinities(&self) -> &ItemAffinities {
        &self.affinities
    }

    pub fn duration(&self) -> &u32 {
        &self.duration
    }
}

impl From<NewPlanBuffer> for PlanBuffer {
    fn from(new: NewPlanBuffer) -> Self {
        Self {
            core: ItemCore::new(new.id, new.parent),
            name: new.name.filter(|n| !n.is_empty()),
            set_start_day: None,
            duration: new.duration,
            affinities: ItemAffinities::default(),
        }
    }
}

impl Patchable<PlanBufferPatch> for PlanBuffer {
    fn apply_patch(&mut self, patch: PlanBufferPatch) -> PlinkoResult<()> {
        check_id_match(*self.id(), patch.id)?;
        if let Some(n) = patch.name {
            self.name = n.filter(|n| !n.is_empty());
        }

        crate::traits::patch::take!(self.core, patch; parent, dependencies => PlanNode::merged);
        crate::traits::patch::take!(self, patch; set_start_day, duration);
        if let Some(a) = patch.affinities {
            self.affinities.apply(a);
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
    pub name: Option<String>,
    pub parent: Parent,
    pub duration: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct PlanBufferPatch {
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub set_start_day: Option<Option<NaiveDate>>,
    pub duration: Option<u32>,
    pub affinities: Option<ItemAffinitiesPatch>,
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_optional_and_clearable() {
        let mut b = PlanBuffer::from(NewPlanBuffer {
            id: Uuid::new_v4(),
            name: Some(String::new()),
            parent: Parent::Plan,
            duration: 1,
        });
        let id = *b.id();
        assert_eq!(b.name(), None);
        let rename = |name| PlanBufferPatch {
            id,
            name,
            ..Default::default()
        };
        b.apply_patch(rename(Some(Some("Float".into())))).unwrap();
        assert_eq!(b.name(), Some("Float"));
        b.apply_patch(rename(None)).unwrap();
        assert_eq!(b.name(), Some("Float"));
        b.apply_patch(rename(Some(Some(String::new())))).unwrap();
        assert_eq!(b.name(), None);
    }
}
// }}}
