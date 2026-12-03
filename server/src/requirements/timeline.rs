//! A spec's lifecycle: events in order, each with a review set of items to decide, completed in
//! order, and the baselines of levels and groups they freeze.

// modules {{{
use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::{
        crud::Crud,
        error::{PlinkoError, PlinkoResult},
    },
    helpers::double_option,
    requirements::{
        block::WebLink,
        spec::{Group, Member, Place, Requirement, Spec},
        update::SpecUpdate,
    },
};
// }}}

// constants {{{
pub const MAX_ICON: usize = 20;
pub const MAX_NOTES: usize = 200_000;
pub const MAX_ITEMS: usize = 500;
pub const MAX_NOTE: usize = 4000;
// }}}

// types {{{
/// Who does an update, when and on which day, which some of the timeline's updates record
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub actor: Uuid,
    pub time: DateTime<Utc>,
    pub today: NaiveDate,
    /// Made by completing an event, which may change what is baselined
    pub through_event: bool,
}

/// What a baseline freezes: a whole level, or a group and all in it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Frozen {
    Level(Uuid),
    Group(Uuid),
}

/// What a satisfaction check is of
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Checked {
    Requirement(Uuid),
    Group(Uuid),
    /// Every requirement of a level
    Level(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReviewKind {
    /// An edit staged with the event as its target, made when the event is completed if accepted
    Change(Uuid),
    /// What is checked must be satisfied by the event; the review decides whether to pass
    Satisfied(Checked),
    /// A scope frozen when the event is completed, if accepted
    Baseline(Frozen),
}

/// Accepted: the change is made, the check passes, the scope is frozen
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Decision {
    Accept,
    Reject,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewItem {
    pub id: Uuid,
    pub kind: ReviewKind,
    pub decision: Option<Decision>,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Signoff {
    pub who: Uuid,
    pub time: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Completion {
    pub by: Uuid,
    pub time: DateTime<Utc>,
    pub day: NaiveDate,
    /// The head of the chain of spec histories as it was completed, which vouches for all of it
    pub head: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    /// A name of an icon
    #[serde(default)]
    pub(crate) icon: String,
    /// Only where the line places it; the order is what counts
    #[serde(default)]
    pub(crate) target: Option<NaiveDate>,
    /// Markdown
    #[serde(default)]
    pub(crate) notes: String,
    #[serde(default)]
    pub(crate) links: Vec<WebLink>,
    #[serde(default)]
    pub(crate) items: Vec<ReviewItem>,
    #[serde(default)]
    pub(crate) signoffs: Vec<Signoff>,
    #[serde(default)]
    pub(crate) completed: Option<Completion>,
    /// The completed event this amends
    #[serde(default)]
    pub(crate) amends: Option<Uuid>,
    /// Edits made with the event as their target, in the order made
    #[serde(default)]
    pub(crate) staged: Vec<Staged>,
}

/// What became of a staged change when its event was completed
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Outcome {
    Made,
    Rejected,
    /// It could no longer be made, as what it changed was deleted
    Lost,
}

/// An edit kept on an event until the event is completed
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Staged {
    pub id: Uuid,
    pub update: SpecUpdate,
    pub by: Uuid,
    pub time: DateTime<Utc>,
    /// The keys it gave requirements when it was staged, which are kept for them
    #[serde(default)]
    pub keys: Vec<(Uuid, String)>,
    /// A digest of each item it changes as it was when staged, to tell when another change has
    /// met it since
    #[serde(default)]
    pub seen: Vec<(Member, Vec<u8>)>,
    #[serde(default)]
    pub outcome: Option<Outcome>,
}

/// The spec as it will be once some events have happened
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub spec: Spec,
    /// Staged changes that can no longer be made
    pub lost: Vec<Uuid>,
    /// Staged changes, and an item each changes that another change met since
    pub met: Vec<(Uuid, Member)>,
}

/// How an item differs from what it is compared with
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    Added,
    /// The names of the fields that changed: statement, document, state, owner, links, info,
    /// evidence, group, name, members
    Changed(Vec<&'static str>),
    Removed,
}

/// A scope as an event froze it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    pub(crate) scope: Frozen,
    pub(crate) event: Uuid,
    pub(crate) day: NaiveDate,
    pub(crate) requirements: Vec<Requirement>,
    pub(crate) groups: Vec<Group>,
}
// }}}

// updates {{{
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewEvent {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    /// `None` puts it first among those still open
    pub after: Option<Uuid>,
    /// Makes it an amendment of this completed event, just after it
    #[serde(default)]
    pub amends: Option<Uuid>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EventPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub icon: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub target: Option<Option<NaiveDate>>,
    pub notes: Option<String>,
    pub links: Option<Vec<WebLink>>,
    /// Moves it after another open event, or first among those still open for `Some(None)`
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub after: Option<Option<Uuid>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewReviewItem {
    pub id: Uuid,
    pub kind: ReviewKind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewPatch {
    pub id: Uuid,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub decision: Option<Option<Decision>>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EventUpdate {
    Add(NewEvent),
    Update(EventPatch),
    /// Only an open event
    Remove(Uuid),
    Item(Uuid, Crud<NewReviewItem, ReviewPatch>),
    /// The actor signs the open event off
    Sign(Uuid),
    /// The actor takes back their sign off of the open event
    Unsign(Uuid),
    /// Keeps an edit on an open event until it is completed
    Stage {
        event: Uuid,
        id: Uuid,
        update: Box<SpecUpdate>,
    },
    /// Takes a staged edit off its event
    Unstage(Uuid, Uuid),
    /// Completes it once every earlier event is and its items are decided. The server sets
    /// `head`, whatever the client sends.
    Complete {
        id: Uuid,
        head: Vec<u8>,
    },
}

// impl EventUpdate {{{
impl EventUpdate {
    pub(crate) fn assign_ids(&mut self) {
        match self {
            EventUpdate::Add(new) => new.id = Uuid::new_v4(),
            EventUpdate::Item(_, Crud::Add(new)) => new.id = Uuid::new_v4(),
            EventUpdate::Stage { id, update, .. } => {
                *id = Uuid::new_v4();
                update.assign_ids();
            }
            _ => {}
        }
    }

    pub fn added(&self) -> Option<Uuid> {
        match self {
            EventUpdate::Add(new) => Some(new.id),
            EventUpdate::Item(_, Crud::Add(new)) => Some(new.id),
            EventUpdate::Stage { update, .. } => update.added(),
            _ => None,
        }
    }
}
// }}}
// }}}

// impl Event {{{
impl Event {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn icon(&self) -> &str {
        &self.icon
    }

    pub fn target(&self) -> Option<NaiveDate> {
        self.target
    }

    pub fn notes(&self) -> &str {
        &self.notes
    }

    pub fn links(&self) -> &[WebLink] {
        &self.links
    }

    pub fn items(&self) -> &[ReviewItem] {
        &self.items
    }

    pub fn signoffs(&self) -> &[Signoff] {
        &self.signoffs
    }

    pub fn completed(&self) -> Option<&Completion> {
        self.completed.as_ref()
    }

    pub fn amends(&self) -> Option<Uuid> {
        self.amends
    }

    pub fn staged(&self) -> &[Staged] {
        &self.staged
    }

    /// Whether a staged change is still to be made: not rejected in the review
    fn counts(&self, staged: Uuid) -> bool {
        !self
            .items
            .iter()
            .any(|i| i.kind == ReviewKind::Change(staged) && i.decision == Some(Decision::Reject))
    }
}

impl Baseline {
    pub fn scope(&self) -> Frozen {
        self.scope
    }

    pub fn event(&self) -> Uuid {
        self.event
    }

    pub fn day(&self) -> NaiveDate {
        self.day
    }

    pub fn requirements(&self) -> &[Requirement] {
        &self.requirements
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }
}
// }}}

fn text(text: &str, what: &str, most: usize) -> PlinkoResult<String> {
    let trimmed = text.trim();
    if trimmed.chars().count() > most {
        return Err(PlinkoError::Generic(format!(
            "{what} is at most {most} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn named(name: &str) -> PlinkoResult<String> {
    let name = text(
        name,
        "an event's name",
        crate::requirements::update::MAX_NAME,
    )?;
    match name.is_empty() {
        true => Err("an event has a name".into()),
        false => Ok(name),
    }
}

/// The items an update changes that exist before it
pub fn touches(update: &SpecUpdate) -> Vec<Member> {
    match update {
        SpecUpdate::Requirement(Crud::Update(p)) => vec![Member::Requirement(p.id)],
        SpecUpdate::Requirement(Crud::Remove(id)) => vec![Member::Requirement(*id)],
        SpecUpdate::Group(Crud::Update(p)) => vec![Member::Group(p.id)],
        SpecUpdate::Group(Crud::Remove(id)) => vec![Member::Group(*id)],
        SpecUpdate::Move { items, .. } => items.clone(),
        _ => Vec::new(),
    }
}

/// A digest of an item as it is in a spec, empty where it is not there
fn digest(spec: &Spec, member: Member) -> Vec<u8> {
    let bytes = match member {
        Member::Requirement(id) => spec.requirements.get(&id).map(rmp_serde::to_vec),
        Member::Group(id) => spec.groups.get(&id).map(rmp_serde::to_vec),
    };
    // FNV-1a, the same on the server and in the client, and from one build to the next
    match bytes {
        Some(Ok(bytes)) => bytes
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
            })
            .to_le_bytes()
            .to_vec(),
        _ => Vec::new(),
    }
}

/// How each item of `now` differs from `then`, the items removed since included
pub fn compare(then: &Spec, now: &Spec) -> HashMap<Member, Mark> {
    let mut marks = HashMap::new();
    for (id, r) in &now.requirements {
        let member = Member::Requirement(*id);
        let Some(was) = then.requirements.get(id) else {
            marks.insert(member, Mark::Added);
            continue;
        };
        // a move between levels is a removal and an addition
        if was.place.level != r.place.level {
            marks.insert(member, Mark::Added);
            continue;
        }
        let mut fields = Vec::new();
        let mut differ = |name, changed: bool| {
            if changed {
                fields.push(name);
            }
        };
        differ("statement", was.statement != r.statement);
        differ("document", was.document != r.document);
        differ("state", was.state != r.state);
        differ("owner", was.owner != r.owner);
        differ("links", was.links != r.links);
        differ("info", was.info != r.info);
        differ("evidence", was.evidence != r.evidence);
        differ("group", was.place.group != r.place.group);
        if !fields.is_empty() {
            marks.insert(member, Mark::Changed(fields));
        }
    }
    for (id, g) in &now.groups {
        let member = Member::Group(*id);
        let Some(was) = then.groups.get(id) else {
            marks.insert(member, Mark::Added);
            continue;
        };
        if was.place.level != g.place.level {
            marks.insert(member, Mark::Added);
            continue;
        }
        let mut fields = Vec::new();
        if was.name != g.name {
            fields.push("name");
        }
        if was.place.group != g.place.group {
            fields.push("group");
        }
        if !fields.is_empty() {
            marks.insert(member, Mark::Changed(fields));
        }
    }
    let gone = |member: Member, level: Uuid| match member {
        Member::Requirement(id) => now
            .requirements
            .get(&id)
            .is_none_or(|r| r.place.level != level),
        Member::Group(id) => now.groups.get(&id).is_none_or(|g| g.place.level != level),
    };
    for r in then.requirements.values() {
        if gone(Member::Requirement(r.id), r.place.level) {
            marks
                .entry(Member::Requirement(r.id))
                .or_insert(Mark::Removed);
        }
    }
    for g in then.groups.values() {
        if gone(Member::Group(g.id), g.place.level) {
            marks.entry(Member::Group(g.id)).or_insert(Mark::Removed);
        }
    }
    marks
}

// impl Spec {{{
impl Spec {
    pub fn event(&self, id: Uuid) -> Option<&Event> {
        self.events.iter().find(|e| e.id == id)
    }

    fn event_at(&self, id: Uuid) -> PlinkoResult<usize> {
        self.events
            .iter()
            .position(|e| e.id == id)
            .ok_or(PlinkoError::ItemDoesNotExist(id))
    }

    fn open_event(&mut self, id: Uuid) -> PlinkoResult<&mut Event> {
        let at = self.event_at(id)?;
        let event = &mut self.events[at];
        match event.completed {
            Some(_) => Err("a completed event is changed only by an amendment".into()),
            None => Ok(event),
        }
    }

    /// Where open events start: after every completed one
    fn first_open(&self) -> usize {
        self.events
            .iter()
            .rposition(|e| e.completed.is_some())
            .map_or(0, |i| i + 1)
    }

    /// Where an open event goes after `after`, or first among the open for `None`
    fn open_place(&self, after: Option<Uuid>) -> PlinkoResult<usize> {
        let at = match after {
            None => self.first_open(),
            Some(after) => self.event_at(after)? + 1,
        };
        match at < self.first_open() {
            true => Err("an open event goes after every completed one".into()),
            false => Ok(at),
        }
    }

    fn check_kind(&self, kind: ReviewKind) -> PlinkoResult<()> {
        let found = match kind {
            ReviewKind::Change(_) => false,
            ReviewKind::Satisfied(Checked::Requirement(id)) => self.requirements.contains_key(&id),
            ReviewKind::Satisfied(Checked::Group(id)) | ReviewKind::Baseline(Frozen::Group(id)) => {
                self.groups.contains_key(&id)
            }
            ReviewKind::Satisfied(Checked::Level(id)) | ReviewKind::Baseline(Frozen::Level(id)) => {
                self.level(id).is_some()
            }
        };
        match found {
            true => Ok(()),
            false => Err("a review item is of something in the spec".into()),
        }
    }

    pub(crate) fn event_update(&mut self, update: EventUpdate, ctx: &Context) -> PlinkoResult<()> {
        match update {
            EventUpdate::Add(new) => {
                if self.event(new.id).is_some() {
                    return Err(PlinkoError::ItemExists(new.id));
                }
                let at = match new.amends {
                    // only the latest completed event, and just after it
                    Some(amended) => {
                        let at = self.event_at(amended)?;
                        if self.events[at].completed.is_none() || at + 1 != self.first_open() {
                            return Err("only the latest completed event can be amended".into());
                        }
                        at + 1
                    }
                    None => self.open_place(new.after)?,
                };
                let event = Event {
                    id: new.id,
                    name: named(&new.name)?,
                    icon: text(&new.icon, "an icon", MAX_ICON)?,
                    target: None,
                    notes: String::new(),
                    links: Vec::new(),
                    items: Vec::new(),
                    signoffs: Vec::new(),
                    completed: None,
                    amends: new.amends,
                    staged: Vec::new(),
                };
                self.events.insert(at, event);
                Ok(())
            }
            EventUpdate::Update(patch) => {
                let at = self.event_at(patch.id)?;
                let completed = self.events[at].completed.is_some();
                if completed && (patch.target.is_some() || patch.after.is_some()) {
                    return Err("a completed event keeps its place".into());
                }
                let event = &mut self.events[at];
                if let Some(name) = patch.name {
                    event.name = named(&name)?;
                }
                if let Some(icon) = patch.icon {
                    event.icon = text(&icon, "an icon", MAX_ICON)?;
                }
                if let Some(target) = patch.target {
                    event.target = target;
                }
                if let Some(notes) = patch.notes {
                    if notes.chars().count() > MAX_NOTES {
                        return Err("an event's notes are too long".into());
                    }
                    event.notes = notes;
                }
                if let Some(links) = patch.links {
                    let block = crate::requirements::block::Block {
                        id: Uuid::nil(),
                        name: String::new(),
                        kind: crate::requirements::block::BlockKind::Links(links.clone()),
                    };
                    crate::requirements::block::check(&[block], MAX_NOTES)?;
                    event.links = links;
                }
                if let Some(after) = patch.after {
                    if after == Some(patch.id) {
                        return Err("an event cannot go after itself".into());
                    }
                    let event = self.events.remove(at);
                    let place = self.open_place(after);
                    match place {
                        Ok(place) => self.events.insert(place, event),
                        Err(error) => {
                            self.events.insert(at, event);
                            return Err(error);
                        }
                    }
                }
                Ok(())
            }
            EventUpdate::Remove(id) => {
                self.open_event(id)?;
                let at = self.event_at(id)?;
                self.events.remove(at);
                Ok(())
            }
            EventUpdate::Item(event, update) => {
                let kind = match &update {
                    Crud::Add(new) => Some(new.kind),
                    _ => None,
                };
                if let Some(kind) = kind {
                    self.check_kind(kind)?;
                }
                let event = self.open_event(event)?;
                match update {
                    Crud::Add(new) => {
                        if event.items.len() >= MAX_ITEMS {
                            return Err("an event has too many items".into());
                        }
                        if event
                            .items
                            .iter()
                            .any(|i| i.id == new.id || i.kind == new.kind)
                        {
                            return Err("the event has that item already".into());
                        }
                        event.items.push(ReviewItem {
                            id: new.id,
                            kind: new.kind,
                            decision: None,
                            note: String::new(),
                        });
                    }
                    Crud::Update(patch) => {
                        let item = event
                            .items
                            .iter_mut()
                            .find(|i| i.id == patch.id)
                            .ok_or(PlinkoError::ItemDoesNotExist(patch.id))?;
                        if let Some(decision) = patch.decision {
                            item.decision = decision;
                        }
                        if let Some(note) = patch.note {
                            item.note = text(&note, "a note", MAX_NOTE)?;
                        }
                    }
                    Crud::Remove(id) => {
                        let unstaged = event.items.iter().find_map(|i| match i.kind {
                            ReviewKind::Change(c) if i.id == id => Some(c),
                            _ => None,
                        });
                        event.items.retain(|i| i.id != id);
                        if let Some(c) = unstaged {
                            event.staged.retain(|s| s.id != c);
                        }
                    }
                }
                Ok(())
            }
            EventUpdate::Stage { event, id, update } => self.stage(event, id, *update, ctx),
            EventUpdate::Unstage(event, id) => {
                let event = self.open_event(event)?;
                event.staged.retain(|s| s.id != id);
                event.items.retain(|i| i.kind != ReviewKind::Change(id));
                Ok(())
            }
            EventUpdate::Unsign(id) => {
                let event = self.open_event(id)?;
                event.signoffs.retain(|s| s.who != ctx.actor);
                Ok(())
            }
            EventUpdate::Sign(id) => {
                let event = self.open_event(id)?;
                if !event.signoffs.iter().any(|s| s.who == ctx.actor) {
                    event.signoffs.push(Signoff {
                        who: ctx.actor,
                        time: ctx.time,
                    });
                }
                Ok(())
            }
            EventUpdate::Complete { id, head } => {
                let at = self.event_at(id)?;
                if at != self.first_open() || self.events[at].completed.is_some() {
                    return Err("events are completed in order".into());
                }
                if self.events[at].items.iter().any(|i| i.decision.is_none()) {
                    return Err("every item of the review is decided first".into());
                }
                self.make_staged(at, ctx);
                let frozen: Vec<Frozen> = self.events[at]
                    .items
                    .iter()
                    .filter(|i| i.decision == Some(Decision::Accept))
                    .filter_map(|i| match i.kind {
                        ReviewKind::Baseline(scope) => Some(scope),
                        _ => None,
                    })
                    .collect();
                for scope in frozen {
                    self.freeze(scope, id, ctx.today);
                }
                self.events[at].completed = Some(Completion {
                    by: ctx.actor,
                    time: ctx.time,
                    day: ctx.today,
                    head,
                });
                let mut snapshot = self.clone();
                snapshot.events.clear();
                snapshot.baselines.clear();
                snapshot.snapshots.clear();
                self.snapshots.insert(id, snapshot);
                Ok(())
            }
        }
    }

    /// Keeps an edit on an event, once it is sure to apply to the spec as it will be by then
    fn stage(
        &mut self,
        event: Uuid,
        id: Uuid,
        update: SpecUpdate,
        ctx: &Context,
    ) -> PlinkoResult<()> {
        let stageable = matches!(
            update,
            SpecUpdate::Requirement(_) | SpecUpdate::Group(_) | SpecUpdate::Move { .. }
        );
        if !stageable {
            return Err("only requirements, groups and moves are staged on an event".into());
        }
        let at = self.event_at(event)?;
        self.open_event(event)?;
        if self.events[at].staged.len() >= MAX_ITEMS {
            return Err("an event has too many changes".into());
        }
        let Projection {
            spec: mut ahead, ..
        } = self.projected(Some(event));
        let seen = touches(&update)
            .into_iter()
            .map(|m| (m, digest(&ahead, m)))
            .collect();
        let before: HashMap<Uuid, String> = ahead
            .requirements
            .values()
            .map(|r| (r.id, r.key.clone()))
            .collect();
        let replay = Context {
            through_event: true,
            ..*ctx
        };
        ahead.apply_by(update.clone(), &replay)?;
        let keys: Vec<(Uuid, String)> = ahead
            .requirements
            .values()
            .filter(|r| before.get(&r.id) != Some(&r.key))
            .map(|r| (r.id, r.key.clone()))
            .collect();
        // the keys it took are kept from anything made later
        for level in self.levels.iter_mut() {
            if let Some(later) = ahead.level(level.id) {
                level.next = level.next.max(later.next);
            }
        }
        let event = &mut self.events[at];
        event.staged.push(Staged {
            id,
            update,
            by: ctx.actor,
            time: ctx.time,
            keys,
            seen,
            outcome: None,
        });
        // the change's own id, as every copy of the spec makes the same item
        event.items.push(ReviewItem {
            id,
            kind: ReviewKind::Change(id),
            decision: None,
            note: String::new(),
        });
        Ok(())
    }

    /// Applies a staged change, with the keys it was given; false if it can no longer be made
    fn replay(&mut self, staged: &Staged, ctx: &Context) -> bool {
        let ctx = Context {
            through_event: true,
            ..*ctx
        };
        if self.apply_by(staged.update.clone(), &ctx).is_err() {
            return false;
        }
        for (id, key) in &staged.keys {
            if let Some(r) = self.requirements.get_mut(id) {
                r.key = key.clone();
            }
        }
        true
    }

    /// Makes the accepted changes of the event at `at`, recording what became of each
    fn make_staged(&mut self, at: usize, ctx: &Context) {
        let staged = self.events[at].staged.clone();
        let mut outcomes = Vec::new();
        for change in &staged {
            let accepted = self.events[at].items.iter().any(|i| {
                i.kind == ReviewKind::Change(change.id) && i.decision == Some(Decision::Accept)
            });
            let outcome = match accepted {
                false => Outcome::Rejected,
                true => match self.replay(change, ctx) {
                    true => Outcome::Made,
                    false => Outcome::Lost,
                },
            };
            outcomes.push(outcome);
        }
        for (change, outcome) in self.events[at].staged.iter_mut().zip(outcomes) {
            change.outcome = Some(outcome);
        }
    }

    /// The spec as it will be once every open event up to `upto` has happened, with its changes
    /// not rejected made; up to the last for `None`
    pub fn projected(&self, upto: Option<Uuid>) -> Projection {
        let mut spec = self.clone();
        let mut lost = Vec::new();
        let mut met = Vec::new();
        let ctx = Context {
            through_event: true,
            ..Context::default()
        };
        for event in &self.events[self.first_open()..] {
            for change in &event.staged {
                if !event.counts(change.id) {
                    continue;
                }
                for (member, was) in &change.seen {
                    if digest(&spec, *member) != *was {
                        met.push((change.id, *member));
                    }
                }
                if !spec.replay(change, &ctx) {
                    lost.push(change.id);
                }
            }
            if Some(event.id) == upto {
                break;
            }
        }
        Projection { spec, lost, met }
    }

    /// The spec as it was when an event was completed, or as it will be once an open one is
    pub fn at_event(&self, event: Uuid) -> Option<Spec> {
        let found = self.event(event)?;
        match found.completed {
            Some(_) => self.snapshots.get(&event).cloned(),
            None => Some(self.projected(Some(event)).spec),
        }
    }

    /// The spec before an open event's own changes: as the events before it leave it
    pub fn before_event(&self, event: Uuid) -> Spec {
        let at = self.events.iter().position(|e| e.id == event);
        let previous = at
            .filter(|at| *at > self.first_open())
            .map(|at| self.events[at - 1].id);
        match previous {
            Some(previous) => self.projected(Some(previous)).spec,
            None => self.clone(),
        }
    }

    /// Takes a snapshot of a scope, in place of the one it had
    fn freeze(&mut self, scope: Frozen, event: Uuid, day: NaiveDate) {
        let exists = match scope {
            Frozen::Level(l) => self.level(l).is_some(),
            Frozen::Group(g) => self.groups.contains_key(&g),
        };
        if !exists {
            return;
        }
        let (requirements, groups) = match scope {
            Frozen::Level(level) => (
                self.requirements
                    .values()
                    .filter(|r| r.place.level == level)
                    .cloned()
                    .collect(),
                self.groups
                    .values()
                    .filter(|g| g.place.level == level)
                    .cloned()
                    .collect(),
            ),
            Frozen::Group(group) => {
                let inside = self.groups_inside(group);
                (
                    self.requirements
                        .values()
                        .filter(|r| r.place.group.is_some_and(|g| inside.contains(&g)))
                        .cloned()
                        .collect(),
                    inside
                        .iter()
                        .filter_map(|g| self.groups.get(g).cloned())
                        .collect(),
                )
            }
        };
        let mut requirements: Vec<Requirement> = requirements;
        requirements.sort_by_key(|r| r.id);
        let mut groups: Vec<Group> = groups;
        groups.sort_by_key(|g| g.id);
        self.baselines.retain(|b| b.scope != scope);
        self.baselines.push(Baseline {
            scope,
            event,
            day,
            requirements,
            groups,
        });
    }

    /// A group and every group inside it
    pub fn groups_inside(&self, group: Uuid) -> Vec<Uuid> {
        let mut found = vec![group];
        let mut at = 0;
        while at < found.len() {
            let id = found[at];
            for member in self
                .groups
                .get(&id)
                .map(|g| g.members.as_slice())
                .unwrap_or_default()
            {
                if let Member::Group(inner) = member
                    && !found.contains(inner)
                {
                    found.push(*inner);
                }
            }
            at += 1;
        }
        found
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn baselines(&self) -> &[Baseline] {
        &self.baselines
    }

    /// The baselines that cover a place, the nearest first
    pub fn baselines_of(&self, place: Place) -> Vec<&Baseline> {
        let around = self.groups_around(place);
        let mut found: Vec<(usize, &Baseline)> = self
            .baselines
            .iter()
            .filter_map(|b| match b.scope {
                Frozen::Group(g) => around.iter().position(|a| *a == g).map(|i| (i, b)),
                Frozen::Level(l) => (l == place.level).then_some((usize::MAX, b)),
            })
            .collect();
        found.sort_by_key(|(i, _)| *i);
        found.into_iter().map(|(_, b)| b).collect()
    }

    /// The baselines that cover an item; a group is covered by its own
    pub fn baselines_of_member(&self, member: Member) -> Vec<&Baseline> {
        let Some(place) = self.place_of(member) else {
            return Vec::new();
        };
        let inside = match member {
            Member::Group(g) => Place {
                level: place.level,
                group: Some(g),
            },
            Member::Requirement(_) => place,
        };
        self.baselines_of(inside)
    }

    /// Whether what is baselined at a place is changed only through an event
    pub fn locks(&self, place: Place) -> bool {
        if self.baselines_of(place).is_empty() {
            return false;
        }
        self.groups_around(place)
            .iter()
            .find_map(|g| self.groups.get(g)?.rules.lock_baselined)
            .or_else(|| self.level(place.level).map(|l| l.rules.lock_baselined))
            .unwrap_or(false)
    }

    pub fn locks_member(&self, member: Member) -> bool {
        let Some(place) = self.place_of(member) else {
            return false;
        };
        let inside = match member {
            Member::Group(g) => Place {
                level: place.level,
                group: Some(g),
            },
            Member::Requirement(_) => place,
        };
        self.locks(inside)
    }

    /// The requirement as its nearest baseline has it, if one covers it
    pub fn baselined(&self, requirement: Uuid) -> Option<&Requirement> {
        let place = self.requirements.get(&requirement)?.place;
        self.baselines_of(place)
            .into_iter()
            .find_map(|b| b.requirements.iter().find(|r| r.id == requirement))
    }
}
// }}}
