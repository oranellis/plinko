// modules{{{
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    availability::workload::Workload,
    availability::{calendar::Calendar, rule_set::RuleSet},
    common::{error::PlinkoResult, short_id::ShortId},
    helpers::functions::check_id_match,
    traits::patch::Patchable,
};
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TenantLoginUser {
    id: Uuid,
    name: String,
    email: String,
    role: Role,
    pub(super) availability: RuleSet<Workload>,
    pub(super) favourites: HashSet<ShortId>,
    /// Starred specs
    #[serde(default)]
    pub(crate) spec_favourites: HashSet<ShortId>,
    /// The tenant's tags this person has
    pub(super) tags: HashSet<Uuid>,
}

// impl TenantLoginUser{{{
impl From<NewTenantLoginUser> for TenantLoginUser {
    fn from(new: NewTenantLoginUser) -> Self {
        Self {
            id: new.id,
            name: new.name,
            email: new.email,
            role: new.role,
            availability: RuleSet::default(),
            favourites: HashSet::new(),
            spec_favourites: HashSet::new(),
            tags: HashSet::new(),
        }
    }
}

impl TenantLoginUser {
    pub fn new(name: String, email: String, role: Role) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            email,
            role,
            availability: RuleSet::default(),
            favourites: HashSet::new(),
            spec_favourites: HashSet::new(),
            tags: HashSet::new(),
        }
    }

    pub fn tags(&self) -> &HashSet<Uuid> {
        &self.tags
    }

    pub fn id(&self) -> &Uuid {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    /// Ignores case and surrounding spaces
    pub fn has_email(&self, email: &str) -> bool {
        self.email.trim().eq_ignore_ascii_case(email.trim())
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn availability(&self) -> &RuleSet<Workload> {
        &self.availability
    }

    pub fn favourites(&self) -> &HashSet<ShortId> {
        &self.favourites
    }

    pub fn spec_favourites(&self) -> &HashSet<ShortId> {
        &self.spec_favourites
    }
}

impl Patchable<TenantLoginUserPatch> for TenantLoginUser {
    fn apply_patch(&mut self, patch: TenantLoginUserPatch) -> PlinkoResult<()> {
        check_id_match(self.id, patch.id)?;
        crate::traits::patch::take!(self, patch; name, email, role, tags);
        Ok(())
    }
}
// }}}

// TenantLoginUser supporting types {{{
/// Admins see and edit everything, members create plans and edit the plans they are part of
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Admin,
    Member,
}

/// Derived from a user's rules and rebuilt when they change, so never saved
#[derive(Clone, Debug, Default)]
pub struct TenantUserVolatileState {
    pub calendar: Option<Calendar<Workload>>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewTenantLoginUser {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub role: Role,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct TenantLoginUserPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub email: Option<String>,
    pub role: Option<Role>,
    pub tags: Option<HashSet<Uuid>>,
}
// }}}
