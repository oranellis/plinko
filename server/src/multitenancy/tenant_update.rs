// modules{{{
use crate::{
    availability::rule_set::RuleSetUpdate,
    availability::workload::Workload,
    common::{crud::Crud, short_id::ShortId},
    multitenancy::{
        user::{NewTenantLoginUser, TenantLoginUserPatch},
        user_group::{NewTenantUserGroup, TenantUserGroupPatch},
    },
    planner::{
        plan::NewPlan,
        plan_update::PlanUpdate,
        resources::tag::{NewTag, TagPatch},
    },
    requirements::update::SpecTenantUpdate,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
// }}}

#[derive(Clone, Serialize, Deserialize)]
/// Every change to tenant state is one of these, and `time` is the only source of "now" for
/// anything it touches, so replaying is deterministic
pub struct TenantUpdate {
    pub time: DateTime<Utc>,
    pub actor: Uuid,
    /// What the actor made it through. Updates logged before this was kept were all a person's.
    #[serde(default)]
    pub via: Via,
    pub update_type: TenantUpdateType,
}

/// What an update was made through, on behalf of its actor, so an agent's changes can be told
/// from a person's
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Via {
    /// The web page, or anything else signed in as a person
    #[default]
    Person,
    /// An agent, signed in with one of the actor's tokens, named as it was when the update was
    /// made, as a token can be renamed or revoked later
    Agent { token: Uuid, name: String },
    /// The server itself, as when it moves the date on, acting as the first admin
    Server,
}

// TenantUpdate supporting types {{{
#[derive(Clone, Serialize, Deserialize)]
pub enum TenantUpdateType {
    User(Crud<NewTenantLoginUser, TenantLoginUserPatch>),
    UserGroup(Crud<NewTenantUserGroup, TenantUserGroupPatch>),
    Availability(Uuid, RuleSetUpdate<Workload>),
    /// The availability new users and new plans start with
    DefaultSchedule(RuleSetUpdate<Workload>),
    /// Sent by the server runner each day
    SetToday(NaiveDate),
    /// Stars or unstars a plan for the actor
    Favourite(ShortId, bool),
    Plan(PlanTenantUpdate),
    /// The tenant's tags, which people have and collections ask for
    Tag(Crud<NewTag, TagPatch>),
    /// The tenant's name as it shows, not its folder's
    Rename(String),
    /// An IANA time zone the server's day follows, UTC while there is none
    SetTimeZone(Option<String>),
    Spec(SpecTenantUpdate),
    /// Stars or unstars a spec for the actor
    SpecFavourite(ShortId, bool),
    /// A descriptor of people every spec offers, added or taken away, by an admin
    Descriptor(String, bool),
}

#[derive(Clone, Serialize, Deserialize)]
pub enum PlanTenantUpdate {
    Add(NewPlan),
    Remove(ShortId),
    Update(ShortId, Box<PlanUpdate>),
}
// }}}

// impl TenantUpdateType {{{
impl TenantUpdateType {
    /// Replaces whatever ids a client sent for new items
    pub fn assign_ids(&mut self) {
        match self {
            TenantUpdateType::User(update) => update.assign_id(),
            TenantUpdateType::UserGroup(update) => update.assign_id(),
            TenantUpdateType::Tag(update) => update.assign_id(),
            TenantUpdateType::Availability(_, update)
            | TenantUpdateType::DefaultSchedule(update) => update.assign_ids(),
            TenantUpdateType::SetToday(_)
            | TenantUpdateType::Favourite(..)
            | TenantUpdateType::SpecFavourite(..)
            | TenantUpdateType::Descriptor(..)
            | TenantUpdateType::Rename(_)
            | TenantUpdateType::SetTimeZone(_) => {}
            TenantUpdateType::Spec(update) => update.assign_ids(),
            TenantUpdateType::Plan(update) => update.assign_ids(),
        }
    }
}
// }}}

// impl PlanTenantUpdate {{{
impl PlanTenantUpdate {
    fn assign_ids(&mut self) {
        match self {
            PlanTenantUpdate::Add(new) => new.id = ShortId::new(),
            PlanTenantUpdate::Update(_, update) => update.assign_ids(),
            PlanTenantUpdate::Remove(_) => {}
        }
    }
}
// }}}
