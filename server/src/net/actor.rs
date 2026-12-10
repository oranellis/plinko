//! The only thing that changes a tenant, so updates are logged and sent in one order.

// modules {{{
use std::{cell::Cell, collections::HashMap, sync::Arc, time::Duration};

use chrono::Utc;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::requirements::timeline::EventUpdate;
use crate::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType, Via},
        user::Role,
    },
    net::worker::{self, Applied},
    planner::plan_update::PlanUpdate,
    protocol::{Created, Profile, Resume, ServerMessage, seen_digest},
    requirements::{
        access::Seen,
        update::{Scope, SpecTenantUpdate, SpecUpdate},
    },
    scheduler::{Hints, solution::Solution, state::TenantVolatileState},
    store::Store,
};
// }}}

// constants {{{
/// Messages waiting for a client before it is dropped, to catch up from where it got to
pub const QUEUE: usize = 64;
/// Under the minute a proxy commonly lets a connection idle, and the client gives the server
const HEARTBEAT: Duration = Duration::from_secs(25);
/// The most updates a client is sent to catch up; one further behind is sent a snapshot
pub const LONGEST_RESUME: u64 = 500;
// }}}

pub enum Command {
    /// Answers `None` if there is no such user
    Subscribe {
        user: Uuid,
        token: String,
        out: mpsc::Sender<ServerMessage>,
        resume: Option<Resume>,
        reply: oneshot::Sender<Option<Subscriber>>,
    },
    Unsubscribe(Subscriber),
    SessionEnded(String),
    SessionsOfEnded(Uuid),
    /// The user's sessions ended but for `old`, which goes on as `new`
    SessionRenewed {
        user: Uuid,
        old: Option<String>,
        new: String,
    },
    Update {
        subscriber: Subscriber,
        request: u32,
        update: TenantUpdateType,
    },
    History {
        subscriber: Subscriber,
        request: u32,
        spec: ShortId,
    },
    /// An agent's read: the tenant as `user` sees it, with its schedule. `None` for no such user.
    AgentRead {
        user: Uuid,
        reply: oneshot::Sender<Option<AgentView>>,
    },
    /// An agent's updates, made in order, all or none, or only tried on a copy of the tenant for
    /// a dry run. Something an update adds can be named by the id it was given in that update,
    /// which later ones are told the real one of.
    AgentUpdate {
        user: Uuid,
        via: Via,
        updates: Vec<TenantUpdateType>,
        dry_run: bool,
        reply: oneshot::Sender<Result<AgentOutcome, String>>,
    },
    /// Answers once there is a schedule as of update `after` or later, or of the latest update
    /// for `None`. Never answered if the actor stops first.
    Settled {
        after: Option<u64>,
        reply: oneshot::Sender<()>,
    },
    UserByEmail {
        email: String,
        reply: oneshot::Sender<Option<Uuid>>,
    },
    Profile {
        user: Uuid,
        reply: oneshot::Sender<Option<Profile>>,
    },
    /// Checks whether the day has changed
    Tick,
    Heartbeat,
    /// From the scheduling thread, as of update `seq`. `solution` is `None` when already saved.
    Scheduled {
        seq: u64,
        schedule: TenantVolatileState,
        solution: Option<Solution>,
    },
}

// Command supporting types {{{
pub type Subscriber = u64;

/// The tenant as an agent's user sees it
pub struct AgentView {
    pub seq: u64,
    pub tenant: Box<Tenant>,
    /// As of the last schedule worked out, which trails the tenant while one is being worked out
    pub schedule: Option<Box<TenantVolatileState>>,
    /// The update the schedule is as of
    pub schedule_seq: Option<u64>,
}

/// What an agent's update did, or would do: the tenant as its user sees it before and after
pub struct AgentOutcome {
    /// The last update's, `None` for a dry run, which commits nothing
    pub seq: Option<u64>,
    /// What each update made. Made by a dry run, its id is not the one it would really get.
    pub created: Vec<Option<Created>>,
    pub before: Box<Tenant>,
    pub after: Box<Tenant>,
    /// For a dry run, the whole tenant as it would be, with what the last search found, to be
    /// scheduled to see what the change would move. `None` for a real one, which is scheduled.
    pub tried: Option<Box<Tenant>>,
}

#[derive(Clone)]
pub struct Handle {
    pub commands: mpsc::UnboundedSender<Command>,
    pub store: Arc<Store>,
}

// impl Handle {{{
impl Handle {
    /// Waits until there is a schedule as of update `after`, or of the latest update for `None`.
    /// `false` if `wait` runs out first.
    pub async fn settled(&self, after: Option<u64>, wait: Duration) -> bool {
        let (reply, answer) = oneshot::channel();
        if self
            .commands
            .send(Command::Settled { after, reply })
            .is_err()
        {
            return false;
        }
        matches!(tokio::time::timeout(wait, answer).await, Ok(Ok(())))
    }

    pub async fn user_by_email(&self, email: String) -> Option<Uuid> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command::UserByEmail { email, reply })
            .ok()?;
        answer.await.ok()?
    }

    pub async fn profile(&self, user: Uuid) -> Option<Profile> {
        let (reply, answer) = oneshot::channel();
        self.commands.send(Command::Profile { user, reply }).ok()?;
        answer.await.ok()?
    }

    pub async fn agent_read(&self, user: Uuid) -> Option<AgentView> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command::AgentRead { user, reply })
            .ok()?;
        answer.await.ok()?
    }

    pub async fn agent_update(
        &self,
        user: Uuid,
        via: Via,
        updates: Vec<TenantUpdateType>,
        dry_run: bool,
    ) -> Result<AgentOutcome, String> {
        let (reply, answer) = oneshot::channel();
        let command = Command::AgentUpdate {
            user,
            via,
            updates,
            dry_run,
            reply,
        };
        let gone = || "The server is stopping".to_string();
        self.commands.send(command).map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }

    pub async fn subscribe(
        &self,
        user: Uuid,
        token: String,
        out: mpsc::Sender<ServerMessage>,
        resume: Option<Resume>,
    ) -> Option<Subscriber> {
        let (reply, answer) = oneshot::channel();
        let subscribe = Command::Subscribe {
            user,
            token,
            out,
            resume,
            reply,
        };
        self.commands.send(subscribe).ok()?;
        answer.await.ok()?
    }
}
// }}}

/// A client's socket, which closes once the actor drops `out`
struct Connection {
    user: Uuid,
    token: String,
    out: mpsc::Sender<ServerMessage>,
    /// Its client is too far behind or gone, so it is dropped once the command is done
    stalled: Cell<bool>,
    /// The update of the schedule it was last sent, which the next can be sent as changes to
    schedule: Cell<Option<u64>>,
}

struct Actor {
    tenant: Tenant,
    store: Arc<Store>,
    seq: u64,
    connections: HashMap<Subscriber, Connection>,
    next_connection: Subscriber,
    /// The update it is for, which trails the tenant
    schedule: Option<(u64, TenantVolatileState)>,
    /// What the last search found, which a dry run's own search starts from, so it places things
    /// as the scheduler would
    hints: Hints,
    /// Each waiting for a schedule as of an update
    settling: Vec<(u64, oneshot::Sender<()>)>,
    scheduler: worker::Scheduler,
}
// }}}

// impl Connection {{{
impl Connection {
    /// Never waits for the client
    fn send(&self, message: ServerMessage) {
        if self.out.try_send(message).is_err() {
            self.stalled.set(true);
        }
    }
}
// }}}

// start {{{
pub fn start(store: Arc<Store>) -> crate::common::error::PlinkoResult<Handle> {
    let (tenant, seq) = store.load()?;
    let (scheduler_copy, _) = store.load()?;
    let saved = store.schedule_at(seq)?;
    let hints = saved
        .as_ref()
        .map(|(_, s)| s.hints.clone())
        .unwrap_or_default();
    let (commands, receiver) = mpsc::unbounded_channel();
    let scheduler = worker::start(scheduler_copy, seq, saved, commands.clone());
    let actor = Actor {
        tenant,
        store: store.clone(),
        seq,
        connections: HashMap::new(),
        next_connection: 0,
        schedule: None,
        hints,
        settling: Vec::new(),
        scheduler,
    };
    tokio::spawn(actor.run(receiver));
    // bring the day up to date at startup, not a minute after
    let _ = commands.send(Command::Tick);
    every(Duration::from_secs(60), &commands, || Command::Tick);
    every(HEARTBEAT, &commands, || Command::Heartbeat);
    Ok(Handle { commands, store })
}

/// From one period on, until the actor stops
fn every(period: Duration, commands: &mpsc::UnboundedSender<Command>, command: fn() -> Command) {
    let commands = commands.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        loop {
            interval.tick().await;
            if commands.send(command()).is_err() {
                return;
            }
        }
    });
}
// }}}

// impl Actor {{{
impl Actor {
    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        while let Some(command) = commands.recv().await {
            match command {
                Command::Subscribe {
                    user,
                    token,
                    out,
                    resume,
                    reply,
                } => {
                    let _ = reply.send(self.subscribe(user, token, out, resume));
                }
                Command::Unsubscribe(id) => {
                    self.connections.remove(&id);
                }
                Command::SessionEnded(token) => {
                    self.connections.retain(|_, c| c.token != token);
                }
                Command::SessionsOfEnded(user) => {
                    self.connections.retain(|_, c| c.user != user);
                }
                Command::SessionRenewed { user, old, new } => {
                    self.connections.retain(|_, c| {
                        let kept = c.user != user || old.as_ref() == Some(&c.token);
                        if kept && c.user == user {
                            c.token.clone_from(&new);
                        }
                        kept
                    });
                }
                Command::Update {
                    subscriber,
                    request,
                    update,
                } => self.update(subscriber, request, update),
                Command::History {
                    subscriber,
                    request,
                    spec,
                } => self.history(subscriber, request, spec),
                Command::AgentRead { user, reply } => {
                    let _ = reply.send(self.agent_read(user));
                }
                Command::AgentUpdate {
                    user,
                    via,
                    updates,
                    dry_run,
                    reply,
                } => {
                    let _ = reply.send(self.agent_update(user, &via, updates, dry_run));
                }
                Command::Settled { after, reply } => self.settle(after, reply),
                Command::UserByEmail { email, reply } => {
                    let mut users = self.tenant.users().values();
                    let found = users.find(|u| u.has_email(&email));
                    let _ = reply.send(found.map(|u| *u.id()));
                }
                Command::Profile { user, reply } => {
                    let found = self.tenant.users().get(&user);
                    let profile = found.map(|u| Profile {
                        id: user,
                        name: u.name().to_string(),
                        admin: u.role() == Role::Admin,
                    });
                    let _ = reply.send(profile);
                }
                Command::Tick => self.tick(),
                Command::Heartbeat => {
                    for connection in self.connections.values() {
                        connection.send(ServerMessage::Heartbeat);
                    }
                }
                Command::Scheduled {
                    seq,
                    schedule,
                    solution,
                } => self.scheduled(seq, schedule, solution),
            }
            self.connections.retain(|_, c| !c.stalled.get());
        }
    }

    fn snapshot(&self, user: Uuid) -> ServerMessage {
        ServerMessage::Snapshot {
            seq: self.seq,
            user,
            tenant: Box::new(self.tenant.visible_to(&user)),
        }
    }

    fn send_schedule(&self, connection: &Connection) {
        let Some((seq, schedule)) = &self.schedule else {
            return;
        };
        let visible = self.tenant.visible_plans(&connection.user);
        let schedule = schedule.visible_to(&visible);
        connection.send(ServerMessage::Schedule {
            seq: *seq,
            schedule: Box::new(schedule),
        });
        connection.schedule.set(Some(*seq));
    }

    fn subscribe(
        &mut self,
        user: Uuid,
        token: String,
        out: mpsc::Sender<ServerMessage>,
        resume: Option<Resume>,
    ) -> Option<Subscriber> {
        self.tenant.users().get(&user)?;
        // the session may have ended since the socket was asked for
        let live = self.store.session_user(&token).ok().flatten() == Some(user);
        live.then_some(())?;
        let id = self.next_connection;
        self.next_connection += 1;
        let connection = Connection {
            user,
            token,
            out,
            stalled: Cell::new(false),
            schedule: Cell::new(None),
        };
        let missed = resume.and_then(|r| self.missed(user, r));
        connection.send(match missed {
            Some(updates) => ServerMessage::Resumed {
                seq: self.seq,
                updates,
            },
            None => self.snapshot(user),
        });
        self.send_schedule(&connection);
        self.connections.insert(id, connection);
        Some(id)
    }

    /// What `user` would have been sent since `resume`, or `None` if a snapshot is needed
    fn missed(&self, user: Uuid, resume: Resume) -> Option<Vec<(u64, TenantUpdate)>> {
        let behind = self.seq.checked_sub(resume.seq)?;
        let visible = self.tenant.seen(&user);
        let digest = seen_digest(visible.plans.iter().copied(), visible.specs.iter().copied());
        let same = resume.user == user && resume.plans == digest;
        (same && behind <= LONGEST_RESUME).then_some(())?;
        // a snapshot is taken when loading changes old data, which a copy from before lacks
        (resume.seq > self.store.last_snapshot().ok()?).then_some(())?;
        let missed = self.store.since(resume.seq).ok()?;
        let whole = missed.len() as u64 == behind;
        let revealing = missed
            .iter()
            .any(|(_, u)| changes_visibility(&u.update_type));
        (whole && !revealing).then_some(())?;
        // as `apply` sends them, which is with the same plans visible, as none of these changes them
        let seen = missed.into_iter().filter(|(_, u)| sent_to(u, &visible));
        Some(seen.collect())
    }

    fn history(&self, subscriber: Subscriber, request: u32, spec: ShortId) {
        let Some(connection) = self.connections.get(&subscriber) else {
            return;
        };
        let seen = self
            .tenant
            .specs()
            .get(&spec)
            .is_some_and(|s| self.tenant.sees_spec(s, &connection.user));
        let found = match seen {
            true => self
                .store
                .spec_history(&spec)
                .and_then(|entries| Ok((entries, self.store.history_head()?)))
                .map_err(|e| e.to_string()),
            false => Err("That spec is not there".to_string()),
        };
        connection.send(match found {
            Ok((entries, head)) => ServerMessage::History {
                request,
                spec,
                entries,
                head,
            },
            Err(error) => ServerMessage::Rejected { request, error },
        });
    }

    fn update(&mut self, subscriber: Subscriber, request: u32, update_type: TenantUpdateType) {
        let Some(connection) = self.connections.get(&subscriber) else {
            return;
        };
        let user = connection.user;
        let zone = matches!(update_type, TenantUpdateType::SetTimeZone(_));
        let answer = match self
            .prepare(update_type)
            .and_then(|update_type| self.apply(user, &Via::Person, update_type))
        {
            Ok((seq, created)) => ServerMessage::Ack {
                request,
                seq,
                created,
            },
            Err(error) => ServerMessage::Rejected { request, error },
        };
        // a new zone can make it another day there already
        if zone {
            self.tick();
        }
        // gone if the update removed its own user
        if let Some(connection) = self.connections.get(&subscriber) {
            connection.send(answer);
        }
    }

    /// The checks only the server can make before an update is applied, whoever sent it, and
    /// what only it fills in
    fn prepare(&self, update_type: TenantUpdateType) -> Result<TenantUpdateType, String> {
        if matches!(update_type, TenantUpdateType::SetToday(_)) {
            return Err("The date is always today".to_string());
        }
        // only the server knows the zones, so it checks them before they are logged
        if let TenantUpdateType::SetTimeZone(Some(zone)) = &update_type
            && zone.parse::<chrono_tz::Tz>().is_err()
        {
            return Err(format!("{zone} is not a time zone"));
        }
        let mut update_type = update_type;
        // a completed event records the head of the history as it was, which only the store
        // knows, in the update that goes in the log
        if let TenantUpdateType::Spec(SpecTenantUpdate::Update(_, update)) = &mut update_type
            && let SpecUpdate::Event(EventUpdate::Complete { head, .. }) = &mut **update
        {
            *head = self.store.history_head().unwrap_or_default();
        }
        Ok(update_type)
    }

    fn agent_read(&self, user: Uuid) -> Option<AgentView> {
        self.tenant.users().get(&user)?;
        let schedule = self.schedule.as_ref().map(|(_, schedule)| {
            let visible = self.tenant.visible_plans(&user);
            Box::new(schedule.visible_to(&visible))
        });
        Some(AgentView {
            seq: self.seq,
            tenant: Box::new(self.tenant.visible_to(&user)),
            schedule,
            schedule_seq: self.schedule.as_ref().map(|(seq, _)| *seq),
        })
    }

    /// An update after the latest is never logged, so waits for the latest
    fn settle(&mut self, after: Option<u64>, reply: oneshot::Sender<()>) {
        let after = after.map_or(self.seq, |a| a.min(self.seq));
        match &self.schedule {
            Some((seq, _)) if *seq >= after => drop(reply.send(())),
            _ => self.settling.push((after, reply)),
        }
    }

    /// As a client's updates, checked the same way. A dry run applies them, and whatever they
    /// make redundant, to a copy of the tenant, and commits nothing; a real one does the same
    /// first, so none is made unless all can be.
    fn agent_update(
        &mut self,
        user: Uuid,
        via: &Via,
        updates: Vec<TenantUpdateType>,
        dry_run: bool,
    ) -> Result<AgentOutcome, String> {
        if !self.tenant.users().contains_key(&user) {
            return Err("The token's user is gone".to_string());
        }
        let count = updates.len();
        let step = |i: usize, why: String| match count {
            1 => why,
            _ => format!("In step {} of {count}: {why}", i + 1),
        };
        let updates = updates
            .into_iter()
            .enumerate()
            .map(|(i, u)| self.prepare(u).map_err(|why| step(i, why)))
            .collect::<Result<Vec<_>, _>>()?;
        let zone = updates
            .iter()
            .any(|u| matches!(u, TenantUpdateType::SetTimeZone(_)));
        let before = Box::new(self.tenant.visible_to(&user));
        // on a copy first, so a real batch is all or nothing
        let mut copy = self.tenant.clone();
        let mut tried = Vec::new();
        let mut renamed = Vec::new();
        for (i, update) in updates.iter().enumerate() {
            let update = renaming(update.clone(), &renamed);
            let asked = Created::by(&update);
            let last = self.schedule.as_ref().map(|(_, s)| s);
            let mut staged = copy.stage_from(last, Utc::now(), user, update);
            staged.via = via.clone();
            let created = Created::by(&staged.update_type);
            let kind = staged.update_type.clone();
            copy.apply_update(staged)
                .map_err(|e| step(i, e.to_string()))?;
            for extra in copy.simplifications(&kind) {
                let mut staged = copy.stage_from(last, Utc::now(), user, extra);
                staged.via = via.clone();
                copy.apply_update(staged)
                    .map_err(|e| step(i, e.to_string()))?;
            }
            renamed.extend(asked.zip(created));
            tried.push(created);
        }
        if dry_run {
            let after = Box::new(copy.visible_to(&user));
            copy.store_hints(self.hints.clone());
            return Ok(AgentOutcome {
                seq: None,
                created: tried,
                before,
                after,
                tried: Some(Box::new(copy)),
            });
        }
        let mut made = Vec::new();
        let mut renamed = Vec::new();
        let mut seq = None;
        for (i, update) in updates.into_iter().enumerate() {
            let update = renaming(update, &renamed);
            let asked = Created::by(&update);
            let (at, created) = self.apply(user, via, update).map_err(|why| step(i, why))?;
            renamed.extend(asked.zip(created));
            made.push(created);
            seq = Some(at);
        }
        if zone {
            self.tick();
        }
        Ok(AgentOutcome {
            seq,
            created: made,
            before,
            after: Box::new(self.tenant.visible_to(&user)),
            tried: None,
        })
    }

    fn apply(
        &mut self,
        actor: Uuid,
        via: &Via,
        update_type: TenantUpdateType,
    ) -> Result<(u64, Option<Created>), String> {
        let last = self.schedule.as_ref().map(|(_, s)| s);
        let mut staged = self.tenant.stage_from(last, Utc::now(), actor, update_type);
        staged.via = via.clone();
        let before: HashMap<Subscriber, _> = self
            .connections
            .iter()
            .map(|(id, c)| (*id, self.tenant.seen(&c.user)))
            .collect();
        let copy = staged.clone();
        let created = Created::by(&staged.update_type);
        let seq = self
            .store
            .commit(&mut self.tenant, self.seq, staged)
            .map_err(|e| e.to_string())?;
        self.seq = seq;
        if let TenantUpdateType::User(Crud::Remove(removed)) = copy.update_type {
            if let Err(error) = self.store.end_sessions_of(removed) {
                eprintln!("the sessions of a removed user did not end: {error}");
            }
            if let Err(error) = self.store.end_tokens_of(removed) {
                eprintln!("the tokens of a removed user were not revoked: {error}");
            }
            self.connections.retain(|_, c| c.user != removed);
        }
        for (id, connection) in &self.connections {
            let visible = self.tenant.seen(&connection.user);
            let message = if visible != before[id] {
                // a snapshot drops the schedule the client had, so the last one follows it
                connection.send(self.snapshot(connection.user));
                self.send_schedule(connection);
                continue;
            } else if sent_to(&copy, &visible) {
                ServerMessage::Update {
                    seq,
                    update: copy.clone(),
                }
            } else {
                continue;
            };
            connection.send(message);
        }
        // a new dependency can make others redundant; those go as updates of their own
        let extras = self.tenant.simplifications(&copy.update_type);
        let _ = self.scheduler.send(Applied { seq, update: copy });
        for extra in extras {
            if let Err(error) = self.apply(actor, via, extra) {
                eprintln!("a dependency was not simplified: {error}");
            }
        }
        Ok((seq, created))
    }

    /// Only the server moves the date, acting as the first admin. A socket whose session has
    /// expired closes, as the session is only checked when it opens.
    fn tick(&mut self) {
        let store = &self.store;
        self.connections.retain(|_, c| {
            let ended = matches!(store.session_user(&c.token), Ok(None));
            !ended
        });
        let today = today_in(self.tenant.time_zone());
        let users = self.tenant.users().iter();
        let admin = users
            .filter(|(_, u)| u.role() == Role::Admin)
            .map(|(id, _)| *id)
            .min();
        let (true, Some(admin)) = (today != self.tenant.today(), admin) else {
            return;
        };
        if let Err(error) = self.apply(admin, &Via::Server, TenantUpdateType::SetToday(today)) {
            eprintln!("the clock did not move on: {error}");
        }
    }

    fn scheduled(&mut self, seq: u64, schedule: TenantVolatileState, solution: Option<Solution>) {
        if let Some(solution) = solution {
            if let Err(error) = self.store.save_schedule(seq, &solution) {
                eprintln!("the schedule of update {seq} was not saved: {error}");
            }
            self.hints = solution.hints;
        }
        let (done, waiting) = std::mem::take(&mut self.settling)
            .into_iter()
            .partition(|(after, _)| *after <= seq);
        self.settling = waiting;
        for (_, reply) in done {
            let _ = reply.send(());
        }
        let earlier = self.schedule.as_ref();
        let changes = earlier.map(|(base, earlier)| (*base, schedule.changes_since(earlier)));
        self.schedule = Some((seq, schedule));
        for connection in self.connections.values() {
            let Some((base, changes)) = changes
                .as_ref()
                .filter(|(base, _)| connection.schedule.get() == Some(*base))
            else {
                self.send_schedule(connection);
                continue;
            };
            // what the client sees has not changed since it was sent the base, or it would have
            // been sent a snapshot and the schedule again
            let visible = self.tenant.visible_plans(&connection.user);
            connection.send(ServerMessage::ScheduleChanges {
                base: *base,
                seq,
                changes: Box::new(changes.visible_to(&visible)),
            });
            connection.schedule.set(Some(seq));
        }
    }
}
// }}}

// today_in {{{
/// The date now in `zone`, or in UTC without one or for one this build does not know
pub fn today_in(zone: Option<&str>) -> chrono::NaiveDate {
    let now = Utc::now();
    match zone.and_then(|z| z.parse::<chrono_tz::Tz>().ok()) {
        Some(zone) => now.with_timezone(&zone).date_naive(),
        None => now.date_naive(),
    }
}
// }}}

// plan_of {{{
/// `None` for an update to the tenant as a whole
fn plan_of(update: &TenantUpdate) -> Option<ShortId> {
    match &update.update_type {
        TenantUpdateType::Plan(PlanTenantUpdate::Add(new)) => Some(new.id),
        TenantUpdateType::Plan(PlanTenantUpdate::Update(id, _) | PlanTenantUpdate::Remove(id))
        | TenantUpdateType::Favourite(id, _) => Some(*id),
        _ => None,
    }
}

/// `None` for an update that is not to a spec
fn spec_of(update: &TenantUpdate) -> Option<ShortId> {
    match &update.update_type {
        TenantUpdateType::Spec(update) => Some(update.spec()),
        TenantUpdateType::SpecFavourite(id, _) => Some(*id),
        _ => None,
    }
}

/// Whether someone who sees `visible` is sent the update, if it did not change what they see
fn sent_to(update: &TenantUpdate, visible: &Seen) -> bool {
    plan_of(update).is_none_or(|p| visible.plans.contains(&p))
        && spec_of(update).is_none_or(|s| visible.specs.contains(&s))
}

/// Whether it can change the plans someone sees, which those who missed it need a snapshot for.
/// Any change of people or groups counts, for a role or membership.
fn changes_visibility(update: &TenantUpdateType) -> bool {
    match update {
        TenantUpdateType::User(_)
        | TenantUpdateType::UserGroup(_)
        | TenantUpdateType::Plan(PlanTenantUpdate::Add(_) | PlanTenantUpdate::Remove(_))
        | TenantUpdateType::Spec(SpecTenantUpdate::Add(_) | SpecTenantUpdate::Remove(_)) => true,
        TenantUpdateType::Spec(SpecTenantUpdate::Update(_, update)) => matches!(
            **update,
            SpecUpdate::Access(_)
                | SpecUpdate::Bin {
                    scope: Scope::Spec,
                    ..
                }
        ),
        TenantUpdateType::Plan(PlanTenantUpdate::Update(_, update)) => {
            matches!(
                **update,
                PlanUpdate::User(_) | PlanUpdate::Group(..) | PlanUpdate::Public(_)
            )
        }
        _ => false,
    }
}
// }}}

// renaming {{{
/// `update` with each id that an earlier update of the same batch asked for its new thing
/// replaced by the id the server gave it
fn renaming(update: TenantUpdateType, renamed: &[(Created, Created)]) -> TenantUpdateType {
    if renamed.is_empty() {
        return update;
    }
    let Ok(mut value) = serde_json::to_value(&update) else {
        return update;
    };
    let names: Vec<(String, String)> = renamed
        .iter()
        .map(|(asked, given)| (id_text(*asked), id_text(*given)))
        .collect();
    rename_in(&mut value, &names);
    serde_json::from_value(value).unwrap_or(update)
}

fn id_text(created: Created) -> String {
    match created {
        Created::Plan(id) => id.to_string(),
        Created::Item(id) => id.to_string(),
    }
}

fn rename_in(value: &mut serde_json::Value, names: &[(String, String)]) {
    match value {
        serde_json::Value::String(s) => {
            if let Some((_, given)) = names.iter().find(|(asked, _)| asked == s) {
                s.clone_from(given);
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(|v| rename_in(v, names)),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(|v| rename_in(v, names)),
        _ => {}
    }
}
// }}}
