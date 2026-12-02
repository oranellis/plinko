// modules{{{
use std::fmt::Debug;

use uuid::Uuid;

use crate::common::short_id::ShortId;
// }}}

#[derive(Debug)]
pub enum PlinkoError {
    Generic(String),
    InvalidWorkload,
    InvalidShortId(String),
    PlanExists(ShortId),
    PlanDoesNotExist(ShortId),
    GroupCycle(Uuid),
    DependencyCycle(Uuid),
    /// The plan's default dependencies would put every new item in a loop
    DefaultsLoop,
    ItemInUse(Uuid),
    InvalidRule(Uuid),
    LastAdmin,
    EmailTaken(String),
    OutOfRange(String),
    UnknownWorkerSlot(Uuid),
    /// A task's workers need more different people than they can be filled by
    NotEnoughPeople(Uuid),
    /// A task asks for the same person or collection twice, or has two allocations of one id
    WorkerTwice(Uuid),
    InvalidDuration,
    Forbidden(Uuid),
    /// A shared milestone's copy, whose name and date constraint are its original's
    SharedCopy(Uuid),
    ItemExists(Uuid),
    ItemDoesNotExist(Uuid),
    IdMismatch(String, String),
    Codec(String),
    Store(String),
}

// impl PlinkoError{{{
impl std::fmt::Display for PlinkoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlinkoError::Generic(s) => write!(f, "{}", s),
            PlinkoError::InvalidWorkload => write!(f, "invalid workload"),
            PlinkoError::PlanExists(short_id) => {
                write!(f, "plan {} already exists in tenant", short_id)
            }
            PlinkoError::PlanDoesNotExist(short_id) => {
                write!(f, "plan {} does not exist in tenant", short_id)
            }
            PlinkoError::GroupCycle(id) => {
                write!(f, "task group {} would contain itself", id)
            }
            PlinkoError::DefaultsLoop => write!(
                f,
                "a new item cannot take all the default dependencies without a loop"
            ),
            PlinkoError::DependencyCycle(id) => {
                write!(f, "item {} would create a dependency cycle", id)
            }
            PlinkoError::SharedCopy(id) => {
                write!(
                    f,
                    "milestone {} is a shared copy, changed in its own plan",
                    id
                )
            }
            PlinkoError::Forbidden(id) => {
                write!(f, "user {} is not allowed to make this change", id)
            }
            PlinkoError::UnknownWorkerSlot(id) => {
                write!(
                    f,
                    "task {} records a person for a worker it does not ask for",
                    id
                )
            }
            PlinkoError::InvalidDuration => write!(f, "a duration must be at least 1 day"),
            PlinkoError::WorkerTwice(id) => {
                write!(f, "task {id} asks for the same worker twice")
            }
            PlinkoError::NotEnoughPeople(_) => write!(
                f,
                "its workers need more different people than they can be filled by"
            ),
            PlinkoError::LastAdmin => write!(f, "the tenant must keep an admin"),
            PlinkoError::EmailTaken(email) => write!(f, "someone already has the email {}", email),
            PlinkoError::OutOfRange(why) => write!(f, "{}", why),
            PlinkoError::InvalidRule(id) => {
                write!(f, "availability rule {} is invalid", id)
            }
            PlinkoError::ItemInUse(id) => {
                write!(f, "item {} is still referenced", id)
            }
            PlinkoError::ItemDoesNotExist(id) => {
                write!(f, "item {} does not exist", id)
            }
            PlinkoError::InvalidShortId(s) => {
                write!(f, "cannot create ShortId, invalid entry: {}", s)
            }
            PlinkoError::ItemExists(id) => {
                write!(f, "item {} already exists", id)
            }
            PlinkoError::Store(why) => write!(f, "storage failed: {}", why),
            PlinkoError::Codec(why) => write!(f, "cannot read or write data: {}", why),
            PlinkoError::IdMismatch(id1, id2) => {
                write!(f, "{} does not match {}", id1, id2)
            }
        }
    }
}

impl std::error::Error for PlinkoError {}

impl From<String> for PlinkoError {
    fn from(value: String) -> Self {
        PlinkoError::Generic(value)
    }
}

impl From<&str> for PlinkoError {
    fn from(value: &str) -> Self {
        PlinkoError::Generic(value.to_string())
    }
}
// }}}

// PlinkoError supporting types {{{
pub type PlinkoResult<T> = Result<T, PlinkoError>;
// }}}
