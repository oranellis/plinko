//! WebSocket messages, encoded with `codec`

// modules {{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType},
    },
    planner::plan_update::PlanUpdate,
    requirements::update::SpecTenantUpdate,
    scheduler::state::{ScheduleChanges, TenantVolatileState},
};
// }}}

// constants {{{
/// `git describe` of the source both sides were built from, which they must share
pub const BUILD: &str = env!("PLINKO_BUILD");
/// The close code of a socket from a client of another build, which reloads to get the server's
pub const OUTDATED: u16 = 4000;
// }}}

#[derive(Clone, Serialize, Deserialize)]
pub enum ClientMessage {
    /// `request` comes back in the answer
    Update {
        request: u32,
        update: TenantUpdateType,
    },
    /// A spec's history, answered with `History`, or `Rejected` for a spec the user does not see
    History { request: u32, spec: ShortId },
}

// ClientMessage supporting types {{{
#[derive(Serialize, Deserialize)]
pub enum ServerMessage {
    /// The tenant as `user` may see it, replacing what the client has. Sent on connecting and
    /// whenever what the user may see changes.
    Snapshot {
        seq: u64,
        user: Uuid,
        tenant: Box<Tenant>,
    },
    Update {
        seq: u64,
        update: TenantUpdate,
    },
    /// Instead of a snapshot, for a client that asked to `Resume`: the updates it missed that it
    /// may see, after which it is at `seq`
    Resumed {
        seq: u64,
        updates: Vec<(u64, TenantUpdate)>,
    },
    /// `seq` can trail the latest update while the schedule is worked out
    Schedule {
        seq: u64,
        schedule: Box<TenantVolatileState>,
    },
    /// What changed from the schedule for `base` the client was sent, which only applies to that
    ScheduleChanges {
        base: u64,
        seq: u64,
        changes: Box<ScheduleChanges>,
    },
    /// Sent every so often, so a client can tell a quiet link from a dead one and a proxy does
    /// not close it for being idle
    Heartbeat,
    Ack {
        request: u32,
        seq: u64,
        created: Option<Created>,
    },
    Rejected {
        request: u32,
        error: String,
    },
    /// Every entry of a spec's history, oldest first, and the hash of the newest entry of all
    /// specs, which vouches for everything before it
    History {
        request: u32,
        spec: ShortId,
        entries: Vec<crate::requirements::history::Stored>,
        head: Vec<u8>,
    },
}

/// From `/api/login` and `/api/me`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub admin: bool,
}

/// The query of `/ws` from a client that still has its copy of the tenant
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    /// Every update up to this one that the client may see, it has
    pub seq: u64,
    pub user: Uuid,
    /// `seen_digest` of the plans and specs in its copy
    pub plans: u64,
}

/// So a client can go straight to what its update made
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Created {
    Plan(ShortId),
    Item(Uuid),
}
// }}}

// agent tokens {{{
/// A token an agent signs in to `/mcp` with, as its owner sees it: never the token itself, which
/// is shown once, when it is made
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TokenInfo {
    pub id: Uuid,
    pub name: String,
    /// Seconds since the epoch
    pub created: i64,
    pub expires: Option<i64>,
    pub last_used: Option<i64>,
    /// Whether it may change anything, or only read and try changes as dry runs
    pub writes: bool,
}

/// Asks for a token
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewToken {
    pub name: String,
    /// Lasts this many days, or until revoked if `None`
    pub days: Option<u32>,
    pub writes: bool,
}

/// A token just made: the only time `token` is known
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MadeToken {
    pub token: String,
    pub info: TokenInfo,
}
// }}}

// impl Resume {{{
impl Resume {
    pub fn query(&self) -> String {
        let Self { seq, user, plans } = self;
        format!("seq={seq}&user={user}&plans={plans}")
    }
}
// }}}

// socket_query {{{
/// The query of `/ws`, with the client's build
pub fn socket_query(resume: Option<Resume>) -> String {
    let resume = resume.map(|r| format!("&{}", r.query()));
    format!("?build={BUILD}{}", resume.unwrap_or_default())
}
// }}}

// plans_digest {{{
/// The same on the server and in the browser, whatever the order, unlike the standard hasher
pub fn plans_digest(plans: impl IntoIterator<Item = ShortId>) -> u64 {
    seen_digest(plans, [])
}

/// As `plans_digest`, of specs too, and the same as it while there are none
pub fn seen_digest(
    plans: impl IntoIterator<Item = ShortId>,
    specs: impl IntoIterator<Item = ShortId>,
) -> u64 {
    let plans = plans.into_iter().map(|p| p.to_string());
    let specs = specs.into_iter().map(|s| format!("spec:{s}"));
    let mut plans: Vec<String> = plans.chain(specs).collect();
    plans.sort();
    // FNV-1a
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in plans.iter().flat_map(|p| p.bytes().chain([b','])) {
        digest ^= u64::from(byte);
        digest = digest.wrapping_mul(0x0100_0000_01b3);
    }
    digest
}
// }}}

// impl Created {{{
impl Created {
    pub fn by(update: &TenantUpdateType) -> Option<Self> {
        match update {
            TenantUpdateType::User(Crud::Add(new)) => Some(Created::Item(new.id)),
            TenantUpdateType::UserGroup(Crud::Add(new)) => Some(Created::Item(new.id)),
            TenantUpdateType::Tag(Crud::Add(new)) => Some(Created::Item(new.id)),
            TenantUpdateType::Plan(PlanTenantUpdate::Add(new)) => Some(Created::Plan(new.id)),
            TenantUpdateType::Spec(SpecTenantUpdate::Add(new)) => Some(Created::Plan(new.id)),
            TenantUpdateType::Spec(SpecTenantUpdate::Update(_, inner)) => {
                inner.added().map(Created::Item)
            }
            TenantUpdateType::Plan(PlanTenantUpdate::Update(_, inner)) => match &**inner {
                PlanUpdate::Task(Crud::Add(new)) => Some(Created::Item(new.id)),
                PlanUpdate::Milestone(Crud::Add(new)) => Some(Created::Item(new.id)),
                PlanUpdate::TaskGroup(Crud::Add(new)) => Some(Created::Item(new.id)),
                PlanUpdate::PlanBuffer(Crud::Add(new)) => Some(Created::Item(new.id)),
                PlanUpdate::PlanDelay(Crud::Add(new)) => Some(Created::Item(new.id)),
                _ => None,
            },
            _ => None,
        }
    }
}
// }}}
