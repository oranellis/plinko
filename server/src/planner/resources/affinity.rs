// modules{{{
use std::collections::HashSet;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    availability::rule_set::{RuleSet, RuleSetUpdate},
    common::error::PlinkoResult,
    helpers::functions::check_id_match,
    traits::patch::Patchable,
};
// }}}

/// The one affinity an item always has, on top of any others it is given
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum BaseAffinity {
    /// The days the plan's default hours have any hours
    #[default]
    PlanDefault,
    AllDays,
    Affinity(Uuid),
}

impl BaseAffinity {
    pub fn affinity(&self) -> Option<Uuid> {
        match self {
            BaseAffinity::Affinity(id) => Some(*id),
            _ => None,
        }
    }
}

/// The days a task, delay or buffer keeps to: those of its base and of every other one
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAffinities {
    #[serde(default)]
    pub base: BaseAffinity,
    #[serde(default)]
    pub others: HashSet<Uuid>,
}

impl ItemAffinities {
    /// The plan's affinities among them
    pub fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.others.iter().copied().chain(self.base.affinity())
    }

    pub fn uses(&self, affinity: Uuid) -> bool {
        self.ids().any(|id| id == affinity)
    }

    pub fn apply(&mut self, patch: ItemAffinitiesPatch) {
        if let Some(base) = patch.base {
            self.base = base;
        }
        if let Some(others) = patch.others {
            self.others = others;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAffinitiesPatch {
    #[serde(default)]
    pub base: Option<BaseAffinity>,
    #[serde(default)]
    pub others: Option<HashSet<Uuid>>,
}

impl ItemAffinitiesPatch {
    pub fn base(base: BaseAffinity) -> Self {
        Self {
            base: Some(base),
            others: None,
        }
    }

    pub fn others(others: impl IntoIterator<Item = Uuid>) -> Self {
        Self {
            base: None,
            others: Some(others.into_iter().collect()),
        }
    }

    /// What changes from `old` to `new`, if anything
    pub fn between(old: &ItemAffinities, new: &ItemAffinities) -> Option<Self> {
        let patch = Self {
            base: (old.base != new.base).then_some(new.base),
            others: (old.others != new.others).then(|| new.others.clone()),
        };
        (patch != Self::default()).then_some(patch)
    }
}

/// Days that linked tasks may be worked on. Every day is allowed until rules change it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Affinity {
    id: Uuid,
    name: String,
    rules: RuleSet<bool>,
}

// impl Affinity {{{
impl Affinity {
    pub fn id(&self) -> &Uuid {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn rules(&self) -> &RuleSet<bool> {
        &self.rules
    }

    pub fn allows(&self, day: NaiveDate) -> bool {
        self.rules.value_on(day)
    }

    pub fn apply_rule_update(&mut self, update: RuleSetUpdate<bool>) -> PlinkoResult<()> {
        self.rules.apply_update(update)
    }
}

impl From<NewAffinity> for Affinity {
    fn from(new: NewAffinity) -> Self {
        Self {
            id: new.id,
            name: new.name,
            rules: RuleSet::default(),
        }
    }
}

impl Patchable<AffinityPatch> for Affinity {
    fn apply_patch(&mut self, patch: AffinityPatch) -> PlinkoResult<()> {
        check_id_match(self.id, patch.id)?;
        if let Some(n) = patch.name {
            self.name = n;
        }
        Ok(())
    }
}
// }}}

// Affinity supporting types {{{
#[derive(Clone, Serialize, Deserialize)]
pub struct NewAffinity {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct AffinityPatch {
    pub id: Uuid,
    pub name: Option<String>,
}
// }}}
