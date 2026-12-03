//! The client's copy of the tenant, kept in step with the server over the WebSocket.

// modules {{{
use std::collections::HashMap;
use std::time::Duration;

use futures_channel::{
    mpsc::{UnboundedSender, unbounded},
    oneshot,
};
use futures_util::{
    SinkExt, StreamExt,
    future::{Either, select},
};
use gloo_net::websocket::{Message, WebSocketError, futures::WebSocket};
use leptos::{prelude::*, task::spawn_local};
use plinko::{
    codec,
    common::short_id::ShortId,
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdateType},
        user::Role,
    },
    planner::{plan::Plan, plan_update::PlanUpdate},
    protocol::{
        ClientMessage, Created, OUTDATED, Profile, Resume, ServerMessage, seen_digest, socket_query,
    },
    scheduler::state::TenantVolatileState,
};
use uuid::Uuid;
// }}}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Live,
    Down,
    /// The server is of another build, or sends what this page cannot read
    Outdated,
}

/// Set while the page reloads to get a newer release, so it does so only once
const RELOADED: &str = "plinko-reloaded";
/// The wait after the link first drops, doubled each time it fails again up to `LONGEST_WAIT`
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// How often a server that does not answer at all is tried, as when it is restarting: asking
/// costs it nothing, and it is used as soon as it is back
const UNREACHABLE_WAIT: Duration = Duration::from_secs(2);
/// The server sends something at least every 25 seconds, so a link this quiet is dead
const SILENCE: Duration = Duration::from_secs(60);

// Link supporting types {{{
type Then = Box<dyn FnOnce(Option<Created>)>;

/// A spec's history and the head of the chain, or `None` if it did not come
pub type History = Option<(Vec<plinko::requirements::history::Stored>, Vec<u8>)>;
type HistoryThen = Box<dyn FnOnce(History)>;

#[derive(Clone, Copy)]
pub struct Sync {
    pub tenant: RwSignal<Option<Tenant>>,
    /// The seq is the update the schedule is for, which can trail `seq`
    pub schedule: RwSignal<Option<(u64, TenantVolatileState)>>,
    pub seq: RwSignal<u64>,
    pub me: RwSignal<Option<Profile>>,
    pub link: RwSignal<Link>,
    pub notice: RwSignal<Option<String>>,
    outbox: StoredValue<Option<UnboundedSender<ClientMessage>>>,
    pending: StoredValue<HashMap<u32, Then>, LocalStorage>,
    histories: StoredValue<HashMap<u32, HistoryThen>, LocalStorage>,
    next_request: StoredValue<u32>,
    /// Drops the connection and starts again
    resync: StoredValue<bool>,
    /// The copy of the tenant failed to take an update, so it is not worth resuming from
    stale: StoredValue<bool>,
    /// Identifies the current connection loop; any other one stops
    epoch: StoredValue<u64>,
    /// Dropping it closes the open socket
    stop: StoredValue<Option<oneshot::Sender<()>>>,
    /// Attempts since the link was last live, which the wait before the next one grows with
    failures: StoredValue<u32>,
    /// Ends the wait before reconnecting
    wake: StoredValue<Option<oneshot::Sender<()>>>,
    /// Notified when something of one plan changes, so what shows one plan follows only it
    plan_changes: StoredValue<HashMap<ShortId, ArcTrigger>>,
    /// Notified when something every plan reads changes, such as people or the day
    all_changes: Trigger,
}
// }}}

// impl Sync {{{
impl Sync {
    /// Reads a plan, tracked; `None` while the tenant or the plan is not there
    pub fn with_plan<R>(&self, plan: ShortId, f: impl FnOnce(&Plan) -> Option<R>) -> Option<R> {
        self.tenant.with(|t| f(t.as_ref()?.plans().get(&plan)?))
    }

    /// Reads a plan with the tenant it is in, tracked
    pub fn with_tenant_plan<R>(
        &self,
        plan: ShortId,
        f: impl FnOnce(&Tenant, &Plan) -> Option<R>,
    ) -> Option<R> {
        self.tenant.with(|t| {
            let t = t.as_ref()?;
            f(t, t.plans().get(&plan)?)
        })
    }

    pub fn with_tenant_plan_untracked<R>(
        &self,
        plan: ShortId,
        f: impl FnOnce(&Tenant, &Plan) -> Option<R>,
    ) -> Option<R> {
        self.tenant.with_untracked(|t| {
            let t = t.as_ref()?;
            f(t, t.plans().get(&plan)?)
        })
    }

    pub fn with_plan_untracked<R>(
        &self,
        plan: ShortId,
        f: impl FnOnce(&Plan) -> Option<R>,
    ) -> Option<R> {
        self.tenant
            .with_untracked(|t| f(t.as_ref()?.plans().get(&plan)?))
    }

    /// Lives as long as the app, whose end removes its listeners
    pub fn new() -> Self {
        let sync = Self {
            tenant: RwSignal::new(None),
            schedule: RwSignal::new(None),
            seq: RwSignal::new(0),
            me: RwSignal::new(None),
            link: RwSignal::new(Link::Connecting),
            notice: RwSignal::new(None),
            outbox: StoredValue::new(None),
            pending: StoredValue::new_local(HashMap::new()),
            histories: StoredValue::new_local(HashMap::new()),
            next_request: StoredValue::new(0),
            resync: StoredValue::new(false),
            stale: StoredValue::new(false),
            epoch: StoredValue::new(0),
            stop: StoredValue::new(None),
            failures: StoredValue::new(0),
            wake: StoredValue::new(None),
            plan_changes: StoredValue::new(HashMap::new()),
            all_changes: Trigger::new(),
        };
        crate::ui::window_listener("online", move |_: web_sys::Event| sync.wake());
        // fired at the document, and it bubbles up to the window
        crate::ui::window_listener("visibilitychange", move |_: web_sys::Event| {
            let document = web_sys::window().and_then(|w| w.document());
            if document.is_some_and(|d| !d.hidden()) {
                sync.wake();
            }
        });
        sync
    }

    /// Reconnects at once if the link is waiting to
    fn wake(&self) {
        if self
            .link
            .try_get_untracked()
            .is_none_or(|l| l == Link::Live)
        {
            return;
        }
        if let Some(Some(wake)) = self.wake.try_update_value(Option::take) {
            let _ = wake.send(());
        }
    }

    /// Randomised, so clients that lost the server together do not come back together
    fn backoff(&self) -> Duration {
        let failures = self.failures.get_value();
        self.failures.set_value(failures.saturating_add(1));
        let wait = FIRST_WAIT
            .saturating_mul(1 << failures.min(5))
            .min(LONGEST_WAIT);
        wait.mul_f64(0.5 + js_sys::Math::random())
    }

    pub fn end(&self) {
        self.halt();
        self.tenant.set(None);
        self.schedule.set(None);
        self.seq.set(0);
        self.me.set(None);
        self.link.set(Link::Connecting);
        self.notice.set(None);
    }

    /// Returns the epoch for a new connection loop
    fn halt(&self) -> u64 {
        let epoch = self.epoch.get_value() + 1;
        self.epoch.set_value(epoch);
        self.stop.set_value(None);
        self.wake.set_value(None);
        self.outbox.set_value(None);
        self.resync.set_value(false);
        self.fail_pending();
        epoch
    }

    fn fail_pending(&self) {
        let pending = self.pending.try_update_value(std::mem::take);
        for (_, then) in pending.into_iter().flatten() {
            then(None);
        }
        let asked = self.histories.try_update_value(std::mem::take);
        for (_, then) in asked.into_iter().flatten() {
            then(None);
        }
    }

    /// Asks for a spec's history, which `then` gets
    pub fn history(&self, spec: ShortId, then: impl FnOnce(History) + 'static) {
        let request = self.next_request.try_update_value(|n| {
            *n += 1;
            *n
        });
        let Some(request) = request else {
            return;
        };
        let sent = self.link.get_untracked() == Link::Live
            && self.outbox.with_value(|outbox| {
                outbox.as_ref().is_some_and(|o| {
                    o.unbounded_send(ClientMessage::History { request, spec })
                        .is_ok()
                })
            });
        match sent {
            true => self.histories.update_value(|h| {
                h.insert(request, Box::new(then));
            }),
            false => then(None),
        }
    }

    pub fn recalculating(&self) -> bool {
        let scheduled = self.schedule.with(|s| s.as_ref().map(|(seq, _)| *seq));
        scheduled.is_none_or(|scheduled| scheduled < self.seq.get())
    }

    /// `then` gets `None` if the server made nothing or refused
    pub fn send_then(
        &self,
        update: TenantUpdateType,
        then: impl FnOnce(Option<Created>) + 'static,
    ) {
        let request = self.next_request.try_update_value(|n| {
            *n += 1;
            *n
        });
        let Some(request) = request else {
            return;
        };
        // until the snapshot is in, a change would be made from what may be out of date
        let live = self.link.get_untracked() == Link::Live;
        let sent = live
            && self.outbox.with_value(|outbox| {
                outbox.as_ref().is_some_and(|o| {
                    o.unbounded_send(ClientMessage::Update { request, update })
                        .is_ok()
                })
            });
        if sent {
            self.pending.update_value(|p| {
                p.insert(request, Box::new(then));
            });
        } else {
            self.notice
                .set(Some("Not connected, the change was not made".to_string()));
            then(None);
        }
    }

    pub fn send(&self, update: TenantUpdateType) {
        self.send_then(update, |_| {});
    }

    pub fn plan(&self, plan: ShortId, update: PlanUpdate) {
        self.send(TenantUpdateType::Plan(PlanTenantUpdate::Update(
            plan,
            Box::new(update),
        )));
    }

    pub fn plan_then(
        &self,
        plan: ShortId,
        update: PlanUpdate,
        then: impl FnOnce(Option<Created>) + 'static,
    ) {
        let update = TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
        self.send_then(update, then);
    }

    /// Set only when it changed, as what reads it is rebuilt each time it is set
    fn set_me(&self, tenant: &Tenant, user: Uuid) -> bool {
        let Some(found) = tenant.users().get(&user) else {
            return false;
        };
        let profile = Profile {
            id: user,
            name: found.name().to_string(),
            admin: found.role() == Role::Admin,
        };
        if self.me.with_untracked(|m| m.as_ref() != Some(&profile)) {
            self.me.set(Some(profile));
        }
        true
    }

    fn live(&self) {
        self.failures.set_value(0);
        self.link.set(Link::Live);
    }

    /// Where the server can carry on from, if this copy is good to keep
    fn resume(&self) -> Option<Resume> {
        if self.stale.get_value() {
            return None;
        }
        let user = self.me.with_untracked(|m| m.as_ref().map(|m| m.id))?;
        let plans = self.tenant.with_untracked(|t| {
            let t = t.as_ref()?;
            Some(seen_digest(
                t.plans().keys().copied(),
                t.specs().keys().copied(),
            ))
        })?;
        // every update the client may see up to a schedule was sent before it
        let scheduled = self
            .schedule
            .with_untracked(|s| s.as_ref().map_or(0, |(seq, _)| *seq));
        let seq = self.seq.get_untracked().max(scheduled);
        Some(Resume { seq, user, plans })
    }

    /// Tracks what can change `plan` as shown, for reading the tenant and the schedule untracked:
    /// its own updates and schedule, and what is the whole tenant's
    pub fn track_plan(&self, plan: ShortId) {
        self.all_changes.track();
        let trigger = self
            .plan_changes
            .try_update_value(|t| t.entry(plan).or_default().clone());
        if let Some(trigger) = trigger {
            trigger.track();
        }
    }

    /// `None` for the whole tenant
    fn changed(&self, plan: Option<ShortId>) {
        match plan {
            Some(plan) => {
                let trigger = self.plan_changes.with_value(|t| t.get(&plan).cloned());
                if let Some(trigger) = trigger {
                    trigger.notify();
                }
            }
            None => self.all_changes.notify(),
        }
    }

    fn handle(&self, message: ServerMessage) {
        match message {
            ServerMessage::Snapshot { seq, user, tenant } => {
                // the user was removed
                if !self.set_me(&tenant, user) {
                    self.end();
                    return;
                }
                forget_reload();
                // the schedule that follows is for this snapshot
                self.schedule.set(None);
                self.tenant.set(Some(*tenant));
                self.changed(None);
                self.seq.set(seq);
                self.stale.set_value(false);
                self.live();
            }
            ServerMessage::Resumed { seq, updates } => {
                forget_reload();
                for (seq, update) in updates {
                    self.handle(ServerMessage::Update { seq, update });
                    if self.resync.get_value() {
                        return;
                    }
                }
                self.seq.set(seq);
                self.live();
            }
            ServerMessage::Update { seq, update } => {
                let plan = plan_of(&update.update_type);
                let of_plans = shown_on_plans(&update.update_type);
                let applied = self.tenant.try_update(|tenant| match tenant {
                    Some(tenant) => tenant.apply_update(update).is_ok(),
                    None => false,
                });
                if applied != Some(true) {
                    self.stale.set_value(true);
                    self.resync.set_value(true);
                }
                if of_plans {
                    self.changed(plan);
                }
                // a change of name or role is theirs to see at once
                let me = self.me.with_untracked(|m| m.as_ref().map(|m| m.id));
                if let Some(me) = me {
                    self.tenant.with_untracked(|t| {
                        if let Some(t) = t {
                            self.set_me(t, me);
                        }
                    });
                }
                self.seq.set(seq);
            }
            ServerMessage::Schedule { seq, schedule } => {
                self.schedule.set(Some((seq, *schedule)));
                self.changed(None);
            }
            ServerMessage::ScheduleChanges { base, seq, changes } => {
                // people's hours show on every plan they work in
                let plans: Vec<ShortId> = changes.plans.keys().copied().collect();
                let everyone = !changes.users.is_empty();
                let merged = self.schedule.try_update(|schedule| match schedule {
                    Some((at, schedule)) if *at == base => {
                        schedule.apply_changes(*changes);
                        *at = seq;
                        true
                    }
                    _ => false,
                });
                // the copy is good, so resuming sends the whole schedule
                if merged != Some(true) {
                    self.resync.set_value(true);
                }
                match everyone {
                    true => self.changed(None),
                    false => plans.into_iter().for_each(|p| self.changed(Some(p))),
                }
            }
            ServerMessage::Heartbeat => {}
            ServerMessage::Ack {
                request, created, ..
            } => {
                if let Some(then) = self
                    .pending
                    .try_update_value(|p| p.remove(&request))
                    .flatten()
                {
                    then(created);
                }
            }
            ServerMessage::Rejected { request, error } => {
                self.notice.set(Some(error));
                if let Some(then) = self
                    .pending
                    .try_update_value(|p| p.remove(&request))
                    .flatten()
                {
                    then(None);
                }
                if let Some(then) = self
                    .histories
                    .try_update_value(|h| h.remove(&request))
                    .flatten()
                {
                    then(None);
                }
            }
            ServerMessage::History {
                request,
                entries,
                head,
                ..
            } => {
                if let Some(then) = self
                    .histories
                    .try_update_value(|h| h.remove(&request))
                    .flatten()
                {
                    then(Some((entries, head)));
                }
            }
        }
    }

    /// Reconnects whenever the link drops, carrying on from the copy it has where the server can;
    /// stops any loop already running
    pub fn connect(&self) {
        let sync = *self;
        let epoch = sync.halt();
        let current = move || sync.epoch.get_value() == epoch;
        spawn_local(async move {
            let mut resynced = false;
            while current() {
                sync.link.set(Link::Connecting);
                if let Ok(socket) = WebSocket::open(&socket_url(sync.resume())) {
                    sync.run(socket, epoch).await;
                }
                if !current() {
                    return;
                }
                sync.link.set(Link::Down);
                sync.outbox.set_value(None);
                sync.fail_pending();
                // the session was good a moment ago; a second resync in a row waits, in case
                // something keeps failing
                let again = resynced;
                resynced = sync.resync.get_value();
                if resynced && !again {
                    continue;
                }
                // an ended session needs a new login; an unreachable server is retried soon, and
                // one that answers but keeps refusing the socket less and less often
                let asked = crate::api::me().await;
                if !current() {
                    return;
                }
                if matches!(asked, Ok(None)) {
                    sync.end();
                    return;
                }
                let wait = match asked {
                    Err(()) => UNREACHABLE_WAIT.mul_f64(0.5 + js_sys::Math::random()),
                    Ok(_) => sync.backoff(),
                };
                let (wake, woken) = oneshot::channel();
                sync.wake.set_value(Some(wake));
                select(gloo_timers::future::sleep(wait), woken).await;
                if current() {
                    sync.wake.set_value(None);
                }
            }
        });
    }

    async fn run(&self, socket: WebSocket, epoch: u64) {
        let (mut write, mut read) = socket.split();
        let (outbox, mut queue) = unbounded::<ClientMessage>();
        let (stop, mut stopped) = oneshot::channel();
        self.outbox.set_value(Some(outbox));
        self.stop.set_value(Some(stop));
        self.resync.set_value(false);
        spawn_local(async move {
            while let Some(message) = queue.next().await {
                let Ok(bytes) = codec::encode(&message) else {
                    continue;
                };
                if write.send(Message::Bytes(bytes)).await.is_err() {
                    break;
                }
            }
        });
        // dropping both halves closes the socket
        loop {
            let next = select(
                read.next(),
                select(&mut stopped, gloo_timers::future::sleep(SILENCE)),
            )
            .await;
            let bytes = match next {
                Either::Left((Some(Ok(Message::Bytes(bytes))), _)) => bytes,
                Either::Left((Some(Err(WebSocketError::ConnectionClose(close))), _))
                    if close.code == OUTDATED =>
                {
                    self.outdated();
                    break;
                }
                _ => break,
            };
            if self.epoch.get_value() != epoch {
                break;
            }
            let Ok(message) = codec::decode::<ServerMessage>(&bytes) else {
                self.outdated();
                break;
            };
            self.handle(message);
            if self.resync.get_value() {
                break;
            }
        }
    }

    /// The page reloads to get the server's release, once, and after that says it is out of
    /// date rather than reloading for ever
    fn outdated(&self) {
        let window = web_sys::window();
        let storage = window
            .as_ref()
            .and_then(|w| w.session_storage().ok().flatten());
        let reloaded = storage
            .as_ref()
            .and_then(|s| s.get_item(RELOADED).ok().flatten())
            .is_some();
        if let (false, Some(storage), Some(window)) = (reloaded, storage, window)
            && storage.set_item(RELOADED, "1").is_ok()
            && window.location().reload().is_ok()
        {
            return;
        }
        self.halt();
        self.link.set(Link::Outdated);
    }
}

impl Default for Sync {
    fn default() -> Self {
        Self::new()
    }
}
// }}}

// plan_of {{{
/// The plan an update is to, `None` for one that every plan can show
fn plan_of(update: &TenantUpdateType) -> Option<ShortId> {
    match update {
        TenantUpdateType::Plan(PlanTenantUpdate::Add(new)) => Some(new.id),
        TenantUpdateType::Plan(
            PlanTenantUpdate::Update(plan, _) | PlanTenantUpdate::Remove(plan),
        )
        | TenantUpdateType::Favourite(plan, _) => Some(*plan),
        _ => None,
    }
}
// }}}

/// Whether a plan can show what the update changes, which a spec's own does not
fn shown_on_plans(update: &TenantUpdateType) -> bool {
    !matches!(
        update,
        TenantUpdateType::Spec(_)
            | TenantUpdateType::SpecFavourite(..)
            | TenantUpdateType::Descriptor(..)
    )
}
// }}}

// forget_reload {{{
/// A snapshot was read, so this page is the server's release
fn forget_reload() {
    let storage = web_sys::window().and_then(|w| w.session_storage().ok().flatten());
    if let Some(storage) = storage {
        let _ = storage.remove_item(RELOADED);
    }
}
// }}}

// socket_url {{{
fn socket_url(resume: Option<Resume>) -> String {
    let location = web_sys::window().expect("a browser").location();
    let secure = location.protocol().is_ok_and(|p| p == "https:");
    let host = location.host().unwrap_or_default();
    let query = socket_query(resume);
    format!("{}://{host}/ws{query}", if secure { "wss" } else { "ws" })
}
// }}}
