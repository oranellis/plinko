//! A spec's lifecycle: the timeline that comes in over the requirements to show where the spec
//! is in it, each event's page where it is decided and completed, and the editor where an event
//! is made or changed and its review set chosen.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    requirements::{
        block::WebLink,
        spec::{Member, Spec, State},
        timeline::{
            Checked, Decision, Event, EventPatch, EventUpdate, Frozen, NewEvent, NewReviewItem,
            Outcome, ReviewItem, ReviewKind, ReviewPatch,
        },
        update::SpecUpdate,
    },
};
use uuid::Uuid;

use plinko::{
    multitenancy::tenant_update::TenantUpdateType, requirements::update::SpecTenantUpdate,
};

use crate::{
    icons::{Icon, IconKind},
    keyscope::{Kind, Scope, Table, marked},
    nav::{Route, SpecTab},
    spec::{SpecUi, blocks::LinksBlock, history::hex, markdown::DocumentEditor, settings::send},
    sync::Sync,
    ui::{Choice, KeyBadge, KeyLabel, Modal, Picker, Segmented, use_sync},
};
// }}}

// helpers {{{
/// The icons an event can have, by name and glyph
pub const ICONS: [(&str, &str); 6] = [
    ("review", "◆"),
    ("baseline", "❄"),
    ("flag", "⚑"),
    ("change", "✎"),
    ("star", "★"),
    ("dot", "●"),
];

pub fn glyph(icon: &str) -> &'static str {
    ICONS
        .iter()
        .find(|(name, _)| *name == icon)
        .map_or("●", |(_, glyph)| glyph)
}

fn event_update(spec: ShortId, update: EventUpdate) {
    send(spec, SpecUpdate::Event(update));
}

fn to_spec(spec: ShortId, update: EventUpdate) -> TenantUpdateType {
    TenantUpdateType::Spec(SpecTenantUpdate::Update(
        spec,
        Box::new(SpecUpdate::Event(update)),
    ))
}

/// Sends an update that adds an event, then acts with the id the server gave it. The reply comes
/// outside any owner, so what it does is given the connection rather than finding it.
fn add_event_then(spec: ShortId, new: NewEvent, then: impl FnOnce(Sync, Uuid) + 'static) {
    let sync = use_sync();
    sync.send_then(to_spec(spec, EventUpdate::Add(new)), move |created| {
        if let Some(plinko::protocol::Created::Item(id)) = created {
            then(sync, id);
        }
    });
}

/// Whether you edit the whole spec, and whether you edit any of it
fn use_rights(spec: ShortId) -> (Memo<bool>, Memo<bool>) {
    let sync = use_sync();
    let rights = move |any: bool| {
        Memo::new(move |_| {
            let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
            let Some(me) = me else {
                return false;
            };
            sync.tenant
                .with(|t| {
                    let t = t.as_ref()?;
                    let s = t.specs().get(&spec)?;
                    Some(match any {
                        true => t.edits_any_of(s, &me),
                        false => t.edits_spec(s, &me),
                    })
                })
                .unwrap_or(false)
        })
    };
    (rights(false), rights(true))
}

fn use_spec(spec: ShortId) -> Memo<Option<Spec>> {
    let sync = use_sync();
    Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref()?.specs().get(&spec).cloned())
    })
}

/// A staged edit in words, with the names of things as `ahead` has them
pub fn describe_update(ahead: &Spec, before: &Spec, update: &SpecUpdate) -> String {
    let requirement = |id: &Uuid| {
        ahead
            .requirements()
            .get(id)
            .or_else(|| before.requirements().get(id))
            .map_or("a requirement".to_string(), |r| r.key().to_string())
    };
    let group = |id: &Uuid| {
        ahead
            .groups()
            .get(id)
            .or_else(|| before.groups().get(id))
            .map_or("a group".to_string(), |g| format!("group {}", g.name()))
    };
    let member = |m: &Member| match m {
        Member::Requirement(id) => requirement(id),
        Member::Group(id) => group(id),
    };
    match update {
        SpecUpdate::Requirement(Crud::Add(new)) => {
            format!("Adds {}: {}", requirement(&new.id), new.statement)
        }
        SpecUpdate::Requirement(Crud::Update(p)) => {
            let mut what = Vec::new();
            if let Some(statement) = &p.statement {
                what.push(format!("its statement to “{statement}”"));
            }
            if p.document.is_some() {
                what.push("its document".to_string());
            }
            if p.owner.is_some() {
                what.push("its owner".to_string());
            }
            if p.links.is_some() {
                what.push("its links".to_string());
            }
            if p.info.is_some() {
                what.push("its information".to_string());
            }
            format!("Changes {} {}", requirement(&p.id), what.join(", "))
        }
        SpecUpdate::Requirement(Crud::Remove(id)) => format!("Deletes {}", requirement(id)),
        SpecUpdate::Group(Crud::Add(new)) => format!("Adds group {}", new.name),
        SpecUpdate::Group(Crud::Update(p)) => match &p.name {
            Some(name) => format!("Renames {} to {name}", group(&p.id)),
            None => format!("Changes {}", group(&p.id)),
        },
        SpecUpdate::Group(Crud::Remove(id)) => format!("Deletes {}", group(id)),
        SpecUpdate::Move { items, .. } => format!(
            "Moves {}",
            items.iter().map(member).collect::<Vec<_>>().join(", ")
        ),
        _ => "Changes the spec".to_string(),
    }
}

/// A staged change in words, and how it stands: met by another change, or lost
fn describe_change(spec: &Spec, change: Uuid) -> (String, Option<String>) {
    let staged = spec
        .events()
        .iter()
        .flat_map(|e| e.staged())
        .find(|s| s.id == change);
    let Some(staged) = staged else {
        return ("A change taken off".to_string(), None);
    };
    let projection = spec.projected(None);
    let what = describe_update(&projection.spec, spec, &staged.update);
    let stands = match staged.outcome {
        Some(Outcome::Made) => Some("Made".to_string()),
        Some(Outcome::Rejected) => Some("Not made".to_string()),
        Some(Outcome::Lost) => Some("Lost: what it changed was deleted first".to_string()),
        None if projection.lost.contains(&change) => {
            Some("⚠ It can no longer be made: what it changes is deleted first".to_string())
        }
        None if projection.met.iter().any(|(id, _)| *id == change) => {
            Some("⚠ Another change has met it since it was staged".to_string())
        }
        None => None,
    };
    (what, stands)
}

/// What an item of a review set is of, and how it stands now
pub(crate) fn describe(spec: &Spec, kind: ReviewKind) -> (String, Option<String>) {
    let level = |id| {
        spec.level(id)
            .map_or("a deleted level", |l| l.name())
            .to_string()
    };
    let group = |id| {
        spec.groups()
            .get(&id)
            .map_or("a deleted group", |g| g.name())
            .to_string()
    };
    let satisfaction = spec.satisfaction();
    let count = |ids: Vec<Uuid>| {
        let open: Vec<Uuid> = ids
            .into_iter()
            .filter(|id| {
                spec.requirements()
                    .get(id)
                    .is_some_and(|r| r.state() != State::Dropped)
            })
            .collect();
        let done = open
            .iter()
            .filter(|id| satisfaction.get(id).is_some_and(|s| s.satisfied))
            .count();
        format!("{done} of {} satisfied", open.len())
    };
    match kind {
        ReviewKind::Change(change) => describe_change(spec, change),
        ReviewKind::Satisfied(Checked::Requirement(id)) => {
            let r = spec.requirements().get(&id);
            let name = r.map_or("A deleted requirement".to_string(), |r| {
                format!("{} {}", r.key(), r.statement())
            });
            let now = satisfaction.get(&id).map(|s| match s.satisfied {
                true => "Satisfied".to_string(),
                false => "Not satisfied".to_string(),
            });
            (format!("Satisfied: {name}"), now)
        }
        ReviewKind::Satisfied(Checked::Group(id)) => (
            format!("Satisfied: everything in {}", group(id)),
            Some(count(spec.requirements_in(id))),
        ),
        ReviewKind::Satisfied(Checked::Level(id)) => {
            let ids = spec
                .requirements()
                .values()
                .filter(|r| r.place().level == id)
                .map(|r| r.id())
                .collect();
            (
                format!("Satisfied: every requirement of {}", level(id)),
                Some(count(ids)),
            )
        }
        ReviewKind::Baseline(Frozen::Level(id)) => (format!("Baseline: {}", level(id)), None),
        ReviewKind::Baseline(Frozen::Group(id)) => (format!("Baseline: {}", group(id)), None),
    }
}

/// Why an event cannot be completed yet, if it cannot
fn blocked(spec: &Spec, event: &Event) -> Option<&'static str> {
    if event.completed().is_some() {
        return Some("It is completed.");
    }
    let at = spec.events().iter().position(|e| e.id() == event.id())?;
    if spec.events()[..at].iter().any(|e| e.completed().is_none()) {
        return Some("An earlier event is still open; events are completed in order.");
    }
    if event.items().iter().any(|i| i.decision.is_none()) {
        return Some("Every item of the review needs a decision first.");
    }
    None
}

fn day(day: chrono::NaiveDate) -> String {
    day.format("%e %b %Y").to_string()
}
// }}}

// keys {{{
pub static EVENT_KEYS: Table = Table {
    name: "An event's page",
    rows: &[
        marked(&["e"], "Change the event and what its review set holds"),
        marked(&["s"], "Sign it off, or take your sign off back"),
        marked(
            &["c"],
            "Complete it, once every item of its review set is decided",
        ),
        marked(&["t"], "Back to the timeline"),
    ],
    parent: None,
    leave: None,
};

pub static EVENT_EDIT_KEYS: Table = Table {
    name: "Making or changing an event",
    rows: &[
        marked(&["n"], "Type its name"),
        marked(
            &["a"],
            "Add to its review set: a check that something is satisfied, or a baseline",
        ),
        marked(&["s"], "Save it"),
        crate::keyscope::doc(&["escape"], "Leave it as it was"),
    ],
    parent: None,
    leave: None,
};

pub static ADD_REVIEW_KEYS: Table = Table {
    name: "Adding to a review set",
    rows: &[
        marked(&["c"], "Check that something is satisfied"),
        marked(&["b"], "Baseline a level or a group"),
        marked(&["p"], "Pick it on the board"),
        marked(&["f"], "Find it by name"),
    ],
    parent: None,
    leave: None,
};
// }}}

// EventDraft {{{
/// What a review set is being given from the board
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFor {
    Satisfied,
    Baseline,
}

/// An item of the review set being chosen: one there, with its id, or one to add
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DraftItem {
    pub id: Option<Uuid>,
    pub kind: ReviewKind,
}

/// An event being made, `id` `None`, or changed, kept until it is saved or left
#[derive(Clone, Debug, PartialEq)]
pub struct EventDraft {
    pub id: Option<Uuid>,
    pub name: String,
    pub icon: String,
    pub target: Option<chrono::NaiveDate>,
    pub notes: String,
    pub links: Vec<WebLink>,
    /// The open event it comes after, `None` for first of those open
    pub after: Option<Uuid>,
    pub items: Vec<DraftItem>,
    /// Saving or leaving it goes back to its page, rather than to the timeline
    pub from_page: bool,
}

/// The open event before `id`, which it comes after
fn after_of(spec: &Spec, id: Uuid) -> Option<Uuid> {
    let at = spec.events().iter().position(|e| e.id() == id)?;
    let before = spec.events()[..at].last()?;
    before.completed().is_none().then(|| before.id())
}

impl EventDraft {
    /// A draft of an open event, or of a new one last in the line
    pub fn of(spec: &Spec, id: Option<Uuid>) -> Option<Self> {
        let Some(id) = id else {
            let last = spec.events().last();
            return Some(Self {
                id: None,
                name: String::new(),
                icon: "review".to_string(),
                target: None,
                notes: String::new(),
                links: Vec::new(),
                after: last.filter(|e| e.completed().is_none()).map(Event::id),
                items: Vec::new(),
                from_page: false,
            });
        };
        let e = spec.event(id)?;
        if e.completed().is_some() {
            return None;
        }
        Some(Self {
            id: Some(id),
            name: e.name().to_string(),
            icon: e.icon().to_string(),
            target: e.target(),
            notes: e.notes().to_string(),
            links: e.links().to_vec(),
            after: after_of(spec, id),
            items: e
                .items()
                .iter()
                .map(|i| DraftItem {
                    id: Some(i.id),
                    kind: i.kind,
                })
                .collect(),
            from_page: false,
        })
    }

    /// Adds an item, once
    pub fn add(&mut self, kind: ReviewKind) {
        if !self.items.iter().any(|i| i.kind == kind) {
            self.items.push(DraftItem { id: None, kind });
        }
    }

    /// Sends what the draft makes or changes: a new event's details and review set once the
    /// server has given it its id
    fn save(&self, spec: ShortId, now: &Spec) {
        let Some(id) = self.id else {
            let new = NewEvent {
                id: Uuid::new_v4(),
                name: self.name.clone(),
                icon: self.icon.clone(),
                after: self.after,
                amends: None,
            };
            let draft = self.clone();
            add_event_then(spec, new, move |sync, id| {
                draft.send_rest(sync, spec, id, None, None);
            });
            return;
        };
        self.send_rest(use_sync(), spec, id, now.event(id), Some(now));
    }

    /// Sends the changes to an event there, or the details of one just added
    fn send_rest(
        &self,
        sync: Sync,
        spec: ShortId,
        id: Uuid,
        event: Option<&Event>,
        now: Option<&Spec>,
    ) {
        let event_update = |_: ShortId, update: EventUpdate| sync.send(to_spec(spec, update));
        let mut patch = EventPatch {
            id,
            ..Default::default()
        };
        let changed = |was: Option<&str>, to: &str| was != Some(to);
        if let Some(e) = event {
            if changed(Some(e.name()), &self.name) {
                patch.name = Some(self.name.clone());
            }
            if changed(Some(e.icon()), &self.icon) {
                patch.icon = Some(self.icon.clone());
            }
            if now.and_then(|now| after_of(now, id)) != self.after {
                patch.after = Some(self.after);
            }
        }
        if event.map_or(self.target.is_some(), |e| e.target() != self.target) {
            patch.target = Some(self.target);
        }
        if changed(event.map(Event::notes), &self.notes)
            && !(event.is_none() && self.notes.is_empty())
        {
            patch.notes = Some(self.notes.clone());
        }
        if event.map_or(!self.links.is_empty(), |e| {
            e.links() != self.links.as_slice()
        }) {
            patch.links = Some(self.links.clone());
        }
        let untouched = EventPatch {
            id,
            ..Default::default()
        };
        if patch != untouched {
            event_update(spec, EventUpdate::Update(patch));
        }
        // items taken out, then those put in
        if let Some(e) = event {
            for item in e.items() {
                if !self.items.iter().any(|d| d.id == Some(item.id)) {
                    event_update(spec, EventUpdate::Item(id, Crud::Remove(item.id)));
                }
            }
        }
        for item in self.items.iter().filter(|i| i.id.is_none()) {
            event_update(
                spec,
                EventUpdate::Item(
                    id,
                    Crud::Add(NewReviewItem {
                        id: Uuid::new_v4(),
                        kind: item.kind,
                    }),
                ),
            );
        }
    }
}
// }}}

// Choose {{{
/// What is chosen on the timeline: where edits go, or what the spec is compared with
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    Target,
    Compare,
}

pub const AD_HOC: &str = "Ad Hoc, at once";
pub const NOTHING: &str = "Nothing";

/// A stop on the timeline: an event, or now, which sits after the last completed one
#[derive(Clone, Debug, PartialEq)]
enum Stop {
    Now,
    Event(Box<Event>),
}

impl Stop {
    fn id(&self) -> Option<Uuid> {
        match self {
            Stop::Now => None,
            Stop::Event(e) => Some(e.id()),
        }
    }
}
// }}}

// TimelinePopover {{{
/// The lifecycle as a line that comes in over the top of the requirements, filled up to now,
/// after the last completed event: each event opens its page, and its pencil its settings.
/// Where edits go and what the spec is compared with are chosen on it, now standing for Ad Hoc
/// and for nothing.
#[component]
pub fn TimelinePopover() -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let spec = ui.spec;
    let sync = use_sync();
    let data = use_spec(spec);
    let (whole, _) = use_rights(spec);
    let choosing = ui.choosing;
    let events = Memo::new(move |_| {
        data.with(|d| d.as_ref().map(|d| d.events().to_vec()))
            .unwrap_or_default()
    });
    let done =
        Memo::new(move |_| events.with(|e| e.iter().filter(|e| e.completed().is_some()).count()));
    let stops = Memo::new(move |_| {
        events.with(|all| {
            let now = all
                .iter()
                .rposition(|e| e.completed().is_some())
                .map_or(0, |at| at + 1);
            let mut stops: Vec<Stop> = all
                .iter()
                .map(|e| Stop::Event(Box::new(e.clone())))
                .collect();
            stops.insert(now, Stop::Now);
            stops
        })
    });
    // filled up to now
    let filled = move || {
        stops.with(|s| {
            let now = s.iter().position(|s| *s == Stop::Now).unwrap_or(0);
            match s.len() {
                0 | 1 => 0.0,
                all => now as f64 / (all - 1) as f64 * 100.0,
            }
        })
    };
    let today = move || sync.tenant.with(|t| t.as_ref().map(|t| t.today()));
    // while choosing, what can be chosen, by the name it is searched by: now, then the events,
    // only those still to come for where edits go
    let choices = Memo::new(move |_| {
        let Some(what) = choosing.get() else {
            return Vec::new();
        };
        let now = match what {
            Choose::Target => "Now, Ad Hoc",
            Choose::Compare => "Now, nothing",
        };
        let mut all = vec![(None, now.to_string())];
        events.with(|e| {
            all.extend(
                e.iter()
                    .filter(|e| what == Choose::Compare || e.completed().is_none())
                    .map(|e| (Some(e.id()), e.name().to_string())),
            );
        });
        all
    });
    let found = crate::searchlist::SearchList::new(move |typed| {
        choices.with(|all| crate::fuzzy::ranked(typed, all, |c| &c.1))
    });
    let offered = Memo::new(move |_| {
        found
            .shown
            .with(|s| s.iter().map(|c| c.0).collect::<Vec<_>>())
    });
    let marked = Memo::new(move |_| {
        let at = found.at.get();
        found.shown.with(|s| s.get(at).map(|c| c.0))
    });
    let current = move |what: Choose| match what {
        Choose::Target => ui.target.get_untracked(),
        Choose::Compare => ui.compare.get_untracked(),
    };
    // choosing starts from what is chosen now, with the search box empty and focused
    let search = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        let Some(what) = choosing.get() else {
            return;
        };
        found.reset();
        let now = current(what);
        let at = choices.with_untracked(|c| c.iter().position(|c| c.0 == now));
        found.at.set(at.unwrap_or(0));
    });
    Effect::new(move |_| {
        choosing.track();
        if let Some(input) = search.get() {
            let _ = input.focus();
        }
    });
    Scope::new(
        Kind::Own,
        move || choosing.get().is_some(),
        Callback::new(move |()| choosing.set(None)),
    );
    let take = move |event: Option<Uuid>| {
        if let Some(what) = choosing.get_untracked() {
            ui.chose(what, event);
        }
    };
    // a press off it closes it; the spec's bar, whose button and choosers open it, a list
    // dropped from one of them and a window over the page are not off it
    crate::ui::window_listener("pointerdown", move |ev: web_sys::PointerEvent| {
        use wasm_bindgen::JsCast;
        let on = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| {
                t.closest(".timelinepop, .specbar, .popover, .backdrop")
                    .ok()
                    .flatten()
                    .is_some()
            });
        if !on {
            ui.timeline.try_set(false);
        }
    });
    let stop_view = move |stop: Stop| {
        let id = stop.id();
        let is_now = id.is_none();
        let first_open =
            events.with_untracked(|e| e.iter().find(|e| e.completed().is_none()).map(Event::id));
        let choice = move || offered.with(|o| o.contains(&id));
        let dim = move || choosing.get().is_some() && !choice();
        let is_marked = move || choosing.get().is_some() && marked.get() == Some(id);
        let open = move || {
            if choosing.get_untracked().is_some() {
                if choice() {
                    take(id);
                }
            } else if let Some(id) = id {
                ui.open_event(id);
            }
        };
        let targeted = move || ui.target.get() == id;
        let compared = move || id.is_some() && ui.compare.get() == id;
        let pointer = move |_| {
            if choosing.get_untracked().is_some()
                && let Some(i) = found
                    .shown
                    .with_untracked(|s| s.iter().position(|c| c.0 == id))
            {
                found.at.set(i);
            }
        };
        let (glyph_of, name, when, stands, state) = match &stop {
            Stop::Now => (
                "◉",
                "Now".to_string(),
                today().map(day).unwrap_or_default(),
                String::new(),
                (false, false, false),
            ),
            Stop::Event(e) => {
                let today = today();
                let open = e.completed().is_none();
                let decided = e.items().iter().filter(|i| i.decision.is_some()).count();
                let late = open && today.is_some_and(|t| e.target().is_some_and(|d| d < t));
                let when = match (e.completed(), e.target()) {
                    (Some(c), _) => format!("Completed {}", day(c.day)),
                    (None, Some(t)) => format!("Target {}", day(t)),
                    (None, None) => "No target date".to_string(),
                };
                let stands = match (open, e.items().len()) {
                    (false, _) => String::new(),
                    (true, 0) => "Nothing to review".to_string(),
                    (true, n) => format!("{decided} of {n} decided"),
                };
                (
                    glyph(e.icon()),
                    e.name().to_string(),
                    when,
                    stands,
                    (!open, first_open == Some(e.id()), late),
                )
            }
        };
        let (is_done, is_next, late) = state;
        let pencil = (!is_now && !is_done && whole.get_untracked()).then(|| {
            let id = id.unwrap_or_default();
            view! {
                <Show when=move || choosing.get().is_none()>
                    <button type="button" class="plain eventpencil" title="Change it" aria-label="Change it" on:click=move |_| ui.edit_event(Some(id), false)>
                        <Icon kind=IconKind::Pencil size=14 />
                    </button>
                </Show>
            }
        });
        let title = match (is_now, is_next) {
            (true, _) => "Now: edits made at once go here",
            (false, true) => "The next event: open its page",
            (false, false) => "Open its page",
        };
        view! {
            <li
                class="trackevent"
                class:now=is_now
                class:done=is_done
                class:next=is_next
                class:late=late
                class:target=targeted
                class:compared=compared
                class:choice=move || choosing.get().is_some() && choice()
                class:dim=dim
                class:at=is_marked
                on:pointerenter=pointer
            >
                <button type="button" class="eventdot" title=move || if choosing.get().is_some() { "Choose it" } else { title } disabled=move || dim() || (is_now && choosing.get().is_none()) on:click=move |_| open()>
                    <span class="eventglyph">{glyph_of}</span>
                    <Show when=targeted>
                        <span class="dotbadge edits" title="Edits go here"><Icon kind=IconKind::Pencil size=12 /></span>
                    </Show>
                    <Show when=compared>
                        <span class="dotbadge seen" title="The spec is compared with it"><Icon kind=IconKind::Eye size=12 /></span>
                    </Show>
                </button>
                <button type="button" class="plain eventname" disabled=move || dim() || (is_now && choosing.get().is_none()) on:click=move |_| open()>{name}</button>
                <span class="small">{when}</span>
                <span class="small">{stands}</span>
                <Show when=move || targeted() && !is_now>
                    <span class="small targeted">"Edits kept here"</span>
                </Show>
                <Show when=move || is_now && targeted() && choosing.get() == Some(Choose::Target)>
                    <span class="small targeted">"Edits made at once"</span>
                </Show>
                <Show when=compared>
                    <span class="small comparedwith">"Compared with"</span>
                </Show>
                {pencil}
            </li>
        }
    };
    let hint = move || match choosing.get() {
        Some(Choose::Target) => {
            "Choose where edits go: now, made at once, or an event, kept for its review"
        }
        Some(Choose::Compare) => {
            "Choose what the spec is compared with: an event, or now for nothing"
        }
        None => "",
    };
    view! {
        <div class="timelinepop" class:choosing=move || choosing.get().is_some() role="region" aria-label="Timeline">
            <div class="popbar">
                <Icon kind=IconKind::Timeline size=18 />
                <strong>"Timeline"</strong>
                <Show when=move || choosing.get().is_some() fallback=move || view! {
                    <span class="small">{move || match events.with(Vec::len) {
                        0 => "No events yet: reviews and baselines, in the order they happen, as SRR, PDR, CDR".to_string(),
                        n => format!("{} of {n} completed", done.get()),
                    }}</span>
                    <Show when=move || whole.get()>
                        <button type="button" class="newevent" on:click=move |_| ui.edit_event(None, false)>
                            <Icon kind=IconKind::Plus size=14 />
                            "New Event"
                        </button>
                    </Show>
                }>
                    <input
                        class="search"
                        node_ref=search
                        placeholder="Search…"
                        prop:value=move || found.typed.get()
                        on:input=move |ev| found.input(&ev)
                        on:keydown=move |ev| {
                            if ev.key() == "Escape" {
                                // so it does not close what is under it too
                                ev.prevent_default();
                                choosing.set(None);
                            } else if found.key(&ev, |c| take(c.0)) {
                                ev.stop_propagation();
                            }
                        }
                    />
                    <span class="small">{hint}</span>
                </Show>
                <button type="button" class="plain popclose" title="Close" aria-label="Close" on:click=move |_| ui.timeline.set(false)>
                    <Icon kind=IconKind::Close size=16 />
                </button>
            </div>
            <div class="track" style=move || format!("--events:{}", stops.with(Vec::len))>
                <div class="trackend left"></div>
                <div class="trackend right"></div>
                <div class="trackline"><div class="trackfill" style=move || format!("width:{}%", filled())></div></div>
                <ol class="trackevents">
                    {move || stops.get().into_iter().map(stop_view).collect_view()}
                </ol>
            </div>
        </div>
    }
}
// }}}

// EventPage {{{
/// An event where it is held: its review set decided, signed off, and completed
#[component]
pub fn EventPage(spec: ShortId, id: Uuid) -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let sync = use_sync();
    let data = use_spec(spec);
    let (whole, any) = use_rights(spec);
    let event = Memo::new(move |_| data.with(|d| d.as_ref()?.event(id).cloned()));
    let open =
        Memo::new(move |_| event.with(|e| e.as_ref().is_some_and(|e| e.completed().is_none())));
    let decides = Signal::derive(move || whole.get() && open.get());
    let reason = Memo::new(move |_| {
        data.with(|d| {
            let d = d.as_ref()?;
            blocked(d, d.event(id)?)
        })
    });
    // the latest completed event, which an amendment can follow
    let amendable = Memo::new(move |_| {
        data.with(|d| {
            let d = d.as_ref()?;
            let last = d.events().iter().rposition(|e| e.completed().is_some())?;
            Some(d.events()[last].id() == id)
        })
        .unwrap_or(false)
    });
    let amend = move |_| {
        let name = event.with_untracked(|e| e.as_ref().map(|e| format!("{} amendment", e.name())));
        let new = NewEvent {
            id: Uuid::new_v4(),
            name: name.unwrap_or_default(),
            icon: "change".to_string(),
            after: None,
            amends: Some(id),
        };
        add_event_then(spec, new, move |_, made| ui.open_event(made));
    };
    let signed = Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
        event.with(|e| {
            e.as_ref()
                .is_some_and(|e| e.signoffs().iter().any(|s| Some(s.who) == me))
        })
    });
    let person = move |who: Uuid| {
        sync.tenant
            .with_untracked(|t| t.as_ref()?.users().get(&who).map(|u| u.name().to_string()))
            .unwrap_or_else(|| "Someone removed".to_string())
    };
    let back = move || {
        ui.timeline.set(true);
        crate::nav::navigate(Route::Spec(spec, SpecTab::Requirements, None));
    };
    crate::keyscope::listen_page((), |_| Some(&EVENT_KEYS));
    view! {
        <Show when=move || event.with(Option::is_some) fallback=move || view! {
            <div class="empty"><p>"That event is not there."</p><button type="button" on:click=move |_| back()>"The timeline"</button></div>
        }>
            <div class="people eventpage">
                <header class="eventhead">
                    <button type="button" class="iconbtn" title="Back to the timeline" aria-label="Back to the timeline" data-key="t" on:click=move |_| back()>
                        <Icon kind=IconKind::Back size=20 />
                        <KeyBadge key="t" of=&EVENT_KEYS />
                    </button>
                    <span class="eventglyph big">{move || event.with(|e| glyph(e.as_ref().map_or("", |e| e.icon())))}</span>
                    <div class="eventtitle">
                        <h2>{move || event.with(|e| e.as_ref().map(|e| e.name().to_string()))}</h2>
                        <span class="small">{move || event.with(|e| {
                            let e = e.as_ref()?;
                            Some(match (e.completed(), e.target(), e.amends().is_some()) {
                                (Some(c), ..) => format!("Completed {} by {}", day(c.day), person(c.by)),
                                (None, Some(t), amends) => format!("{}Target {}", if amends { "An amendment. " } else { "" }, day(t)),
                                (None, None, true) => "An amendment".to_string(),
                                (None, None, false) => "Open, with no target date".to_string(),
                            })
                        })}</span>
                    </div>
                    <Show when=move || decides.get()>
                        <button type="button" class="ctx" title="Change it" aria-label="Change it" data-key="e" on:click=move |_| ui.edit_event(Some(id), true)>
                            <Icon kind=IconKind::Pencil size=20 />
                            <KeyBadge key="e" of=&EVENT_KEYS />
                        </button>
                    </Show>
                </header>
                {move || event.with(|e| e.as_ref().and_then(|e| e.completed().cloned())).map(|c| view! {
                    <p class="small chainhead" title="The head of the chain of spec histories as it was completed, which vouches for everything before it">
                        {format!("Chain head {}", hex(&c.head))}
                    </p>
                })}
                {move || data.with(|d| {
                    let d = d.as_ref()?;
                    order_warning(d, id)
                }).map(|warning| view! { <p class="problem small">{warning}</p> })}
                <section>
                    <h2>"Review Set"</h2>
                    <ReviewSet spec=spec id=id data=data decides=decides />
                </section>
                <section class="eventsign">
                    <h2>"Sign Off"</h2>
                    <ul class="signoffs">
                        {move || event.with(|e| e.as_ref().map(|e| e.signoffs().to_vec())).unwrap_or_default().into_iter().map(|s| view! {
                            <li>{person(s.who)}" "<span class="small">{s.time.format("%e %b %Y, %H:%M UTC").to_string()}</span></li>
                        }).collect_view()}
                    </ul>
                    <div class="row">
                        <Show when=move || any.get() && open.get()>
                            <button type="button" data-key="s" on:click=move |_| match signed.get_untracked() {
                                true => event_update(spec, EventUpdate::Unsign(id)),
                                false => event_update(spec, EventUpdate::Sign(id)),
                            }>
                                {move || match signed.get() {
                                    true => view! { <KeyLabel text="Take Back My Sign Off" key='S' /> }.into_any(),
                                    false => view! { <KeyLabel text="Sign Off" key='S' /> }.into_any(),
                                }}
                            </button>
                        </Show>
                        <Show when=move || decides.get()>
                            <button
                                type="button"
                                class="primary"
                                data-key="c"
                                disabled=move || reason.get().is_some()
                                title=move || reason.get().unwrap_or("Complete it, freezing the baselines accepted")
                                on:click=move |_| event_update(spec, EventUpdate::Complete { id, head: Vec::new() })
                            ><KeyLabel text="Complete Event" key='C' /></button>
                            <span class="small">{move || reason.get()}</span>
                        </Show>
                        <Show when=move || whole.get() && amendable.get()>
                            <button type="button" on:click=amend>"Amend"</button>
                        </Show>
                    </div>
                </section>
                <crate::ties::EventMilestones spec=spec event=id editable=whole />
                <Show when=move || event.with(|e| e.as_ref().is_some_and(|e| !e.notes().is_empty() || !e.links().is_empty()))>
                    <section>
                        <h2>"Notes"</h2>
                        <DocumentEditor
                            value=Signal::derive(move || event.with(|e| e.as_ref().map(|e| e.notes().to_string())).unwrap_or_default())
                            readonly=Signal::stored(true)
                            on_change=Callback::new(|_: String| {})
                        />
                        {move || {
                            let links = event.with(|e| e.as_ref().map(|e| e.links().to_vec())).unwrap_or_default();
                            view! { <LinksBlock links=links editable=Signal::stored(false) on_change=Callback::new(|_| {}) /> }
                        }}
                    </section>
                </Show>
            </div>
        </Show>
    }
}

/// A target date out of order with the events either side
fn order_warning(spec: &Spec, id: Uuid) -> Option<String> {
    let at = spec.events().iter().position(|e| e.id() == id)?;
    let target = spec.events()[at].target()?;
    let before = spec.events()[..at].iter().rev().find_map(|e| e.target());
    let after = spec.events()[at + 1..].iter().find_map(|e| e.target());
    match (before, after) {
        (Some(b), _) if b > target => Some(format!(
            "Its target date is before an earlier event's, {}. The order wins.",
            day(b)
        )),
        (_, Some(a)) if a < target => Some(format!(
            "Its target date is after a later event's, {}. The order wins.",
            day(a)
        )),
        _ => None,
    }
}

/// The review set where it is decided
#[component]
fn ReviewSet(
    spec: ShortId,
    id: Uuid,
    data: Memo<Option<Spec>>,
    #[prop(into)] decides: Signal<bool>,
) -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let items = Memo::new(move |_| {
        data.with(|d| d.as_ref()?.event(id).map(|e| e.items().to_vec()))
            .unwrap_or_default()
    });
    view! {
        <Show when=move || items.with(Vec::is_empty)>
            <p class="small">
                "Nothing to review. "
                <Show when=move || decides.get()>
                    <button type="button" class="plain link" on:click=move |_| ui.edit_event(Some(id), true)>"Choose what it reviews"</button>
                </Show>
            </p>
        </Show>
        <ul class="reviewset">
            <For each=move || items.get() key=|i| crate::ui::hashed(i) children=move |item| {
                view! { <ReviewRow spec=spec event=id item=item data=data decides=decides /> }
            } />
        </ul>
    }
}

#[component]
fn ReviewRow(
    spec: ShortId,
    event: Uuid,
    item: ReviewItem,
    data: Memo<Option<Spec>>,
    #[prop(into)] decides: Signal<bool>,
) -> impl IntoView {
    let id = item.id;
    let kind = item.kind;
    let described = Memo::new(move |_| {
        data.with(|d| d.as_ref().map(|d| describe(d, kind)))
            .unwrap_or_default()
    });
    let options: Vec<(&'static str, &'static str)> = match kind {
        ReviewKind::Change(_) => {
            vec![
                ("", "Undecided"),
                ("accept", "Accept"),
                ("reject", "Reject"),
            ]
        }
        ReviewKind::Satisfied(_) => vec![("", "Undecided"), ("accept", "Pass"), ("reject", "Fail")],
        ReviewKind::Baseline(_) => {
            vec![("", "Undecided"), ("accept", "Freeze"), ("reject", "Leave")]
        }
    };
    let value = match item.decision {
        None => "",
        Some(Decision::Accept) => "accept",
        Some(Decision::Reject) => "reject",
    };
    let decide = move |v: String| {
        let decision = match v.as_str() {
            "accept" => Some(Decision::Accept),
            "reject" => Some(Decision::Reject),
            _ => None,
        };
        let patch = ReviewPatch {
            id,
            decision: Some(decision),
            ..Default::default()
        };
        event_update(spec, EventUpdate::Item(event, Crud::Update(patch)));
    };
    let decided = item.decision.is_some();
    view! {
        <li class="reviewrow" class:decided=decided class:warned=move || described.with(|d| d.1.as_ref().is_some_and(|t| t.starts_with('⚠')))>
            <span class="reviewkind">{kind_icon(kind)}</span>
            <div class="reviewwhat">
                <span>{move || described.get().0}</span>
                <span class="small">{move || described.get().1}</span>
            </div>
            <Show when=move || decides.get() fallback=move || view! {
                <span class="small">{match item.decision {
                    None => "Undecided",
                    Some(Decision::Accept) => match kind { ReviewKind::Baseline(_) => "Frozen", ReviewKind::Change(_) => "Accepted", _ => "Passed" },
                    Some(Decision::Reject) => match kind { ReviewKind::Baseline(_) => "Left", ReviewKind::Change(_) => "Rejected", _ => "Failed" },
                }}</span>
            }>
                <Segmented value=Signal::stored(value.to_string()) options=options.clone() on_change=Callback::new(decide) />
            </Show>
        </li>
    }
}

/// The icon of a kind of review item
fn kind_icon(kind: ReviewKind) -> AnyView {
    match kind {
        ReviewKind::Satisfied(_) => view! { <Icon kind=IconKind::Complete size=16 /> }.into_any(),
        ReviewKind::Baseline(_) => view! { <span class="glyph">"❄"</span> }.into_any(),
        ReviewKind::Change(_) => view! { <Icon kind=IconKind::Pencil size=14 /> }.into_any(),
    }
}
// }}}

// EventEditor {{{
/// Making an event or changing one: its name, icon, date and place, its notes and links, and
/// what its review set holds, all saved at once with the tick
#[component]
pub fn EventEditor(spec: ShortId, id: Option<Uuid>) -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let data = use_spec(spec);
    let (whole, _) = use_rights(spec);
    // a draft kept while picking on the board is taken up again
    let kept = ui
        .draft
        .with_untracked(|d| d.as_ref().is_some_and(|d| d.id == id));
    if !kept {
        let fresh = data.with_untracked(|d| d.as_ref().and_then(|d| EventDraft::of(d, id)));
        ui.draft.set(fresh);
    }
    let draft = ui.draft;
    let set = move |f: Box<dyn FnOnce(&mut EventDraft)>| {
        draft.update(|d| {
            if let Some(d) = d {
                f(d);
            }
        });
    };
    let read =
        move |f: fn(&EventDraft) -> String| draft.with(|d| d.as_ref().map(f)).unwrap_or_default();
    let adding = RwSignal::new(false);
    let order = Memo::new(move |_| {
        let mut all = vec![Choice::new(
            String::new(),
            "First of those open".to_string(),
            "",
        )];
        data.with(|d| {
            if let Some(d) = d.as_ref() {
                all.extend(
                    d.events()
                        .iter()
                        .filter(|e| e.completed().is_none() && Some(e.id()) != id)
                        .map(|e| {
                            Choice::new(e.id().to_string(), format!("After {}", e.name()), "")
                        }),
                );
            }
        });
        all
    });
    let named =
        Memo::new(move |_| draft.with(|d| d.as_ref().is_some_and(|d| !d.name.trim().is_empty())));
    let save = move || {
        if !named.get_untracked() || !whole.get_untracked() {
            return;
        }
        draft.with_untracked(|d| {
            data.with_untracked(|now| {
                if let (Some(d), Some(now)) = (d.as_ref(), now.as_ref()) {
                    d.save(spec, now);
                }
            });
        });
        ui.leave_draft(id);
    };
    let cancel = move || ui.leave_draft(None);
    let remove = move |_| {
        if let Some(id) = id {
            event_update(spec, EventUpdate::Remove(id));
        }
        ui.draft.set(None);
        ui.leave_draft(None);
    };
    Scope::new(Kind::Mode, || true, Callback::new(move |()| cancel()));
    crate::keyscope::listen_page((), |_| Some(&EVENT_EDIT_KEYS));
    let name_box = NodeRef::<leptos::html::Input>::new();
    if id.is_none() && !kept {
        crate::ui::focus_when_drawn(name_box);
    }
    view! {
        <Show when=move || draft.with(Option::is_some) fallback=move || view! {
            <div class="empty"><p>"That event is completed, or not there, so it is not changed."</p><button type="button" on:click=move |_| cancel()>"The timeline"</button></div>
        }>
            <div class="modestack" aria-live="polite">
                <div class="mode fadein" style="--i:0" title=if id.is_some() { "Changing the event" } else { "Making an event" }>
                    <Icon kind=if id.is_some() { IconKind::Pencil } else { IconKind::Plus } size=40 />
                </div>
            </div>
            <div class="people eventeditor">
                <header class="eventhead">
                    <span class="eventglyph big">{move || glyph(&read(|d| d.icon.clone()))}</span>
                    <div class="eventtitle">
                        <h2>{move || match id {
                            Some(_) => format!("Changing {}", read(|d| d.name.clone())),
                            None => "New Event".to_string(),
                        }}</h2>
                        <span class="small">"Its review set is chosen here, and decided when the event is held."</span>
                    </div>
                    <div class="savebtns">
                        {id.map(|_| view! {
                            <button type="button" class="ctx danger" title="Delete the event" aria-label="Delete the event" on:click=remove>
                                <Icon kind=IconKind::Bin size=20 />
                            </button>
                        })}
                        <button type="button" class="ctx" title="Leave it as it was" aria-label="Cancel" on:click=move |_| cancel()>
                            <Icon kind=IconKind::Close size=20 />
                        </button>
                        <button type="button" class="ctx save" title="Save" aria-label="Save" data-key="s" disabled=move || !named.get() || !whole.get() on:click=move |_| save()>
                            <Icon kind=IconKind::Tick size=22 />
                            <KeyBadge key="s" of=&EVENT_EDIT_KEYS />
                        </button>
                    </div>
                </header>
                <section class="eventfields">
                    <label class="field">
                        <span><KeyLabel text="Name" key='N' /></span>
                        <input
                            type="text"
                            node_ref=name_box
                            data-key="n"
                            placeholder="As Preliminary Design Review"
                            prop:value=move || read(|d| d.name.clone())
                            on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |d| d.name = v)); }
                            on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); save(); }
                        />
                    </label>
                    <label class="field">
                        <span>"Icon"</span>
                        <Segmented
                            value=Signal::derive(move || read(|d| d.icon.clone()))
                            options=ICONS.iter().map(|(n, g)| (*n, *g)).collect()
                            on_change=Callback::new(move |icon: String| set(Box::new(move |d| d.icon = icon)))
                        />
                    </label>
                    <label class="field">
                        <span>"Target date"</span>
                        <input
                            type="date"
                            prop:value=move || draft.with(|d| d.as_ref().and_then(|d| d.target).map(|t| t.to_string())).unwrap_or_default()
                            on:change=move |ev| { let day = event_target_value(&ev).parse().ok(); set(Box::new(move |d| d.target = day)); }
                        />
                    </label>
                    <label class="field">
                        <span>"In the line"</span>
                        <Picker
                            value=Signal::derive(move || draft.with(|d| d.as_ref().and_then(|d| d.after).map(|a| a.to_string())).unwrap_or_default())
                            choices=order
                            on_change=Callback::new(move |v: String| { let after = v.parse().ok(); set(Box::new(move |d| d.after = after)); })
                        />
                    </label>
                </section>
                <section>
                    <h2>"Review Set"</h2>
                    <Show when=move || draft.with(|d| d.as_ref().is_some_and(|d| d.items.is_empty()))>
                        <p class="small">"Nothing to review yet: add checks that what is needed is satisfied, and the levels or groups to baseline."</p>
                    </Show>
                    <ul class="reviewset">
                        {move || {
                            let items = draft.with(|d| d.as_ref().map(|d| d.items.clone())).unwrap_or_default();
                            items.into_iter().enumerate().map(|(at, item)| {
                                let (what, stands) = data.with_untracked(|d| d.as_ref().map(|d| describe(d, item.kind))).unwrap_or_default();
                                let staged = matches!(item.kind, ReviewKind::Change(_));
                                view! {
                                    <li class="reviewrow" class:new=item.id.is_none()>
                                        <span class="reviewkind">{kind_icon(item.kind)}</span>
                                        <div class="reviewwhat">
                                            <span>{what}</span>
                                            <span class="small">{match (staged, stands) {
                                                (true, _) => Some("An edit kept on the event, taken off on the board".to_string()),
                                                (false, stands) => stands,
                                            }}</span>
                                        </div>
                                        {(!staged).then(|| view! {
                                            <button type="button" class="plain" title="Take it out" aria-label="Take it out" on:click=move |_| set(Box::new(move |d| { d.items.remove(at); }))>
                                                <Icon kind=IconKind::Close size=14 />
                                            </button>
                                        })}
                                    </li>
                                }
                            }).collect_view()
                        }}
                    </ul>
                    <button type="button" class="addreview" data-key="a" on:click=move |_| adding.set(true)>
                        <Icon kind=IconKind::Plus size=14 />
                        <KeyLabel text="Add to the Review Set" key='A' />
                    </button>
                </section>
                <section>
                    <h2>"Notes"</h2>
                    <DocumentEditor
                        value=Signal::derive(move || read(|d| d.notes.clone()))
                        on_change=Callback::new(move |notes: String| set(Box::new(move |d| d.notes = notes)))
                    />
                </section>
                <section>
                    <h2>"Links"</h2>
                    {move || {
                        // drawn again only when the draft is taken up, so typing in a link keeps it
                        let _ = kept;
                        let links = draft.with_untracked(|d| d.as_ref().map(|d| d.links.clone())).unwrap_or_default();
                        view! {
                            <LinksBlock links=links editable=Signal::stored(true) on_change=Callback::new(move |links: Vec<WebLink>| set(Box::new(move |d| d.links = links))) />
                        }
                    }}
                </section>
            </div>
            <Show when=move || adding.get()>
                <AddReview on_close=Callback::new(move |()| adding.set(false)) />
            </Show>
        </Show>
    }
}
// }}}

// AddReview {{{
/// Adds to the draft's review set: first what kind of item, then what it is of, found by name
/// or picked on the board
#[component]
fn AddReview(on_close: Callback<()>) -> impl IntoView {
    let kind = RwSignal::new(None::<PickFor>);
    let title = Signal::derive(move || match kind.get() {
        None => "Add to the Review Set".to_string(),
        Some(PickFor::Satisfied) => "Check It Is Satisfied".to_string(),
        Some(PickFor::Baseline) => "Baseline".to_string(),
    });
    view! {
        <Modal title=title on_close=on_close>
            <AddReviewBody kind=kind on_close=on_close />
        </Modal>
    }
}

#[component]
fn AddReviewBody(kind: RwSignal<Option<PickFor>>, on_close: Callback<()>) -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let data = use_spec(ui.spec);
    crate::keyscope::listen_page((), |_| Some(&ADD_REVIEW_KEYS));
    let typed = RwSignal::new(String::new());
    let search = NodeRef::<leptos::html::Input>::new();
    // what can be chosen for the kind, found by what is typed
    let found = Memo::new(move |_| {
        let Some(kind) = kind.get() else {
            return Vec::new();
        };
        let typed = typed.get().to_lowercase();
        data.with(|d| {
            let Some(d) = d.as_ref() else {
                return Vec::new();
            };
            let mut all: Vec<(ReviewKind, String, &'static str)> = Vec::new();
            for level in d.levels() {
                let item = match kind {
                    PickFor::Satisfied => ReviewKind::Satisfied(Checked::Level(level.id())),
                    PickFor::Baseline => ReviewKind::Baseline(Frozen::Level(level.id())),
                };
                all.push((item, level.name().to_string(), "Level"));
            }
            let mut groups: Vec<_> = d.groups().values().collect();
            groups.sort_by(|a, b| a.name().cmp(b.name()));
            for group in groups {
                let item = match kind {
                    PickFor::Satisfied => ReviewKind::Satisfied(Checked::Group(group.id())),
                    PickFor::Baseline => ReviewKind::Baseline(Frozen::Group(group.id())),
                };
                all.push((item, group.name().to_string(), "Group"));
            }
            if kind == PickFor::Satisfied {
                let mut reqs: Vec<_> = d.requirements().values().collect();
                reqs.sort_by(|a, b| a.key().cmp(b.key()));
                for r in reqs {
                    let item = ReviewKind::Satisfied(Checked::Requirement(r.id()));
                    all.push((
                        item,
                        format!("{} {}", r.key(), r.statement()),
                        "Requirement",
                    ));
                }
            }
            all.retain(|(_, name, _)| typed.is_empty() || name.to_lowercase().contains(&typed));
            all.truncate(60);
            all
        })
    });
    let choose = move |item: ReviewKind| {
        ui.draft.update(|d| {
            if let Some(d) = d {
                d.add(item);
            }
        });
        on_close.run(());
    };
    let start = move |k: PickFor| kind.set(Some(k));
    // the search takes the keys once the kind is chosen and it is drawn
    crate::ui::focus_when_drawn(search);
    view! {
        <div class="addreview">
            <Show when=move || kind.get().is_none() fallback=move || view! {
                <div class="row">
                    <button type="button" data-key="p" on:click=move |_| {
                        if let Some(k) = kind.get_untracked() {
                            on_close.run(());
                            ui.pick(k);
                        }
                    }>
                        <Icon kind=IconKind::Search size=14 />
                        <KeyLabel text="Pick on the Board" key='P' />
                    </button>
                    <span class="small">"or find it:"</span>
                </div>
                <input
                    type="text"
                    class="search"
                    node_ref=search
                    data-key="f"
                    placeholder=move || match kind.get() {
                        Some(PickFor::Satisfied) => "A level, a group or a requirement",
                        _ => "A level or a group",
                    }
                    prop:value=move || typed.get()
                    on:input=move |ev| typed.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" {
                        ev.prevent_default();
                        if let Some((item, ..)) = found.with_untracked(|f| f.first().cloned()) {
                            choose(item);
                        }
                    }
                />
                <ul class="reviewfound">
                    {move || found.get().into_iter().map(|(item, name, what)| view! {
                        <li>
                            <button type="button" class="plain" on:click=move |_| choose(item)>
                                <span class="small">{what}</span>
                                <span>{name}</span>
                            </button>
                        </li>
                    }).collect_view()}
                </ul>
            }>
                <div class="kindchoice">
                    <button type="button" data-key="c" on:click=move |_| start(PickFor::Satisfied)>
                        <Icon kind=IconKind::Complete size=28 />
                        <strong><KeyLabel text="Check Satisfied" key='C' /></strong>
                        <span class="small">"That a level, a group or a requirement is satisfied by its rule"</span>
                    </button>
                    <button type="button" data-key="b" on:click=move |_| start(PickFor::Baseline)>
                        <span class="glyph big">"❄"</span>
                        <strong><KeyLabel text="Baseline" key='B' /></strong>
                        <span class="small">"Freeze a level or a group as it stands, to change only through events"</span>
                    </button>
                </div>
            </Show>
        </div>
    }
}
// }}}
