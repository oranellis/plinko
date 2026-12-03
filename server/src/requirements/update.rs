// modules {{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::{
        crud::Crud,
        error::{PlinkoError, PlinkoResult},
        short_id::ShortId,
    },
    helpers::double_option,
    requirements::block::{self, Block},
    requirements::spec::{
        Access, Group, Level, Member, Overrides, Place, Requirement, Rules, Spec, State, Who,
    },
    requirements::timeline::{Context, EventUpdate},
    traits::identified::Identified,
};
// }}}

// constants {{{
pub const MAX_NAME: usize = 200;
pub const MAX_PREFIX: usize = 12;
pub const MAX_STATEMENT: usize = 4_000;
pub const MAX_DOCUMENT: usize = 200_000;
pub const MAX_DESCRIPTOR: usize = 60;
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SpecTenantUpdate {
    Add(NewSpec),
    Remove(ShortId),
    Update(ShortId, Box<SpecUpdate>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewSpec {
    pub id: ShortId,
    pub name: String,
    pub access: Access,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SpecUpdate {
    Rename(String),
    Describe(String),
    Access(Access),
    /// Puts someone in a bin of editors, or of viewers for the spec as a whole, or takes them out
    Bin {
        scope: Scope,
        editors: bool,
        who: Who,
        present: bool,
    },
    Level(Crud<NewLevel, LevelPatch>),
    Group(Crud<NewGroup, GroupPatch>),
    Requirement(Crud<NewRequirement, RequirementPatch>),
    /// Moves items, in the order given, to a place after an item there, first for none
    Move {
        items: Vec<Member>,
        to: Place,
        after: Option<Member>,
    },
    /// What shows a requirement complete, which changes at once
    Evidence(Uuid, Vec<Block>),
    /// Completes, drops or reopens a requirement
    State(Uuid, State),
    /// Pins a descriptor of people for the whole spec, or unpins it
    Pin(String, bool),
    /// An event of the lifecycle
    Event(EventUpdate),
}

// SpecUpdate supporting types {{{
/// What a bin of editors holds for
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scope {
    Spec,
    Level(Uuid),
    Group(Uuid),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewLevel {
    pub id: Uuid,
    pub name: String,
    pub prefix: String,
    /// The level it goes below, at the top for none
    pub after: Option<Uuid>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub prefix: Option<String>,
    pub rules: Option<Rules>,
    /// Moves it below another level, or to the top
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub after: Option<Option<Uuid>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewGroup {
    pub id: Uuid,
    pub name: String,
    pub place: Place,
    pub after: Option<Member>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GroupPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub rules: Option<Overrides>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewRequirement {
    pub id: Uuid,
    pub statement: String,
    /// Its document, in Markdown
    #[serde(default)]
    pub document: String,
    pub place: Place,
    pub after: Option<Member>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RequirementPatch {
    pub id: Uuid,
    pub statement: Option<String>,
    pub document: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub owner: Option<Option<Uuid>>,
    pub links: Option<Vec<Member>>,
    #[serde(default)]
    pub info: Option<Vec<Block>>,
}

// identified {{{
macro_rules! identified {
    ($($ty:ty),* $(,)?) => {
        $(impl Identified for $ty {
            fn id(&self) -> Uuid {
                self.id
            }
            fn set_id(&mut self, id: Uuid) {
                self.id = id;
            }
        })*
    };
}

identified!(
    NewLevel,
    LevelPatch,
    NewGroup,
    GroupPatch,
    NewRequirement,
    RequirementPatch
);
// }}}
// }}}

// impl SpecTenantUpdate {{{
impl SpecTenantUpdate {
    pub(crate) fn assign_ids(&mut self) {
        match self {
            SpecTenantUpdate::Add(new) => new.id = ShortId::new(),
            SpecTenantUpdate::Update(_, update) => update.assign_ids(),
            SpecTenantUpdate::Remove(_) => {}
        }
    }

    pub fn spec(&self) -> ShortId {
        match self {
            SpecTenantUpdate::Add(new) => new.id,
            SpecTenantUpdate::Remove(id) | SpecTenantUpdate::Update(id, _) => *id,
        }
    }
}
// }}}

// impl SpecUpdate {{{
impl SpecUpdate {
    pub(crate) fn assign_ids(&mut self) {
        match self {
            SpecUpdate::Level(update) => update.assign_id(),
            SpecUpdate::Group(update) => update.assign_id(),
            SpecUpdate::Requirement(update) => update.assign_id(),
            SpecUpdate::Event(update) => update.assign_ids(),
            _ => {}
        }
    }

    /// The item an update makes
    pub fn added(&self) -> Option<Uuid> {
        match self {
            SpecUpdate::Level(Crud::Add(new)) => Some(new.id),
            SpecUpdate::Group(Crud::Add(new)) => Some(new.id),
            SpecUpdate::Requirement(Crud::Add(new)) => Some(new.id),
            SpecUpdate::Event(update) => update.added(),
            _ => None,
        }
    }
}
// }}}

// checks {{{
fn named(name: &str, what: &str, most: usize) -> PlinkoResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > most {
        return Err(PlinkoError::Generic(format!(
            "{what} is 1 to {most} characters"
        )));
    }
    Ok(name.to_string())
}

fn at_most(text: &str, what: &str, most: usize) -> PlinkoResult<()> {
    match text.chars().count() > most {
        true => Err(PlinkoError::Generic(format!(
            "{what} is at most {most} characters"
        ))),
        false => Ok(()),
    }
}

fn prefix(text: &str) -> PlinkoResult<String> {
    let text = named(text, "a level's prefix", MAX_PREFIX)?;
    let plain = text.chars().all(|c| c.is_alphanumeric() || c == '_');
    match plain {
        true => Ok(text),
        false => Err("a level's prefix is letters and digits".into()),
    }
}
// }}}

// impl Spec {{{
impl Spec {
    /// Applies what an update does to the spec alone; who may do it is checked before. Fails
    /// leaving the spec as it was.
    pub(crate) fn apply(&mut self, update: SpecUpdate) -> PlinkoResult<()> {
        self.apply_by(update, &Context::default())
    }

    /// As `apply`, by someone at a time, which the timeline records
    pub(crate) fn apply_by(&mut self, update: SpecUpdate, ctx: &Context) -> PlinkoResult<()> {
        if !ctx.through_event {
            self.check_lock(&update)?;
        }
        if let SpecUpdate::Event(update) = update {
            let before = self.clone();
            let result = self.event_update(update, ctx);
            if result.is_err() {
                *self = before;
            }
            return result;
        }
        let before = self.clone();
        let result = self.apply_unchecked(update);
        if result.is_err() {
            *self = before;
        }
        result
    }

    /// What is baselined where its level, or a group around it, locks it changes only through
    /// an event. Completing, dropping and what shows a requirement complete are not locked.
    fn check_lock(&self, update: &SpecUpdate) -> PlinkoResult<()> {
        let locked = |m: Member| self.locks_member(m);
        let refused = match update {
            SpecUpdate::Requirement(Crud::Add(new)) => self.locks(new.place),
            SpecUpdate::Requirement(Crud::Update(p)) => {
                let content = p.statement.is_some()
                    || p.document.is_some()
                    || p.owner.is_some()
                    || p.links.is_some()
                    || p.info.is_some();
                content && locked(Member::Requirement(p.id))
            }
            SpecUpdate::Requirement(Crud::Remove(id)) => locked(Member::Requirement(*id)),
            SpecUpdate::Group(Crud::Add(new)) => self.locks(new.place),
            SpecUpdate::Group(Crud::Update(p)) => p.name.is_some() && locked(Member::Group(p.id)),
            SpecUpdate::Group(Crud::Remove(id)) => locked(Member::Group(*id)),
            SpecUpdate::Move { items, to, .. } => {
                self.locks(*to) || items.iter().any(|m| locked(*m))
            }
            _ => false,
        };
        match refused {
            true => {
                Err("that is baselined, and changes only through an event of the timeline".into())
            }
            false => Ok(()),
        }
    }

    fn apply_unchecked(&mut self, update: SpecUpdate) -> PlinkoResult<()> {
        match update {
            SpecUpdate::Rename(name) => {
                self.name = named(&name, "a spec's name", MAX_NAME)?;
                Ok(())
            }
            SpecUpdate::Describe(text) => {
                at_most(&text, "a spec's description", MAX_DOCUMENT)?;
                self.description = text;
                Ok(())
            }
            SpecUpdate::Access(access) => {
                self.access = access;
                Ok(())
            }
            SpecUpdate::Bin {
                scope,
                editors,
                who,
                present,
            } => {
                let bin = match (scope, editors) {
                    (Scope::Spec, true) => &mut self.editors,
                    (Scope::Spec, false) => &mut self.viewers,
                    (Scope::Level(id), true) => {
                        &mut self
                            .level_mut(id)
                            .ok_or(PlinkoError::ItemDoesNotExist(id))?
                            .editors
                    }
                    (Scope::Group(id), true) => {
                        &mut self
                            .groups
                            .get_mut(&id)
                            .ok_or(PlinkoError::ItemDoesNotExist(id))?
                            .editors
                    }
                    (_, false) => return Err("only the spec as a whole has viewers".into()),
                };
                bin.set(who, present);
                if self.editors.is_empty() {
                    return Err("a spec keeps an editor".into());
                }
                Ok(())
            }
            SpecUpdate::Level(update) => self.level_update(update),
            SpecUpdate::Group(update) => self.group_update(update),
            SpecUpdate::Requirement(update) => self.requirement_update(update),
            SpecUpdate::Move { items, to, after } => self.move_members(&items, to, after),
            SpecUpdate::State(id, state) => {
                self.requirements
                    .get_mut(&id)
                    .ok_or(PlinkoError::ItemDoesNotExist(id))?
                    .state = state;
                Ok(())
            }
            SpecUpdate::Evidence(id, blocks) => {
                block::check(&blocks, MAX_DOCUMENT)?;
                self.requirements
                    .get_mut(&id)
                    .ok_or(PlinkoError::ItemDoesNotExist(id))?
                    .evidence = blocks;
                Ok(())
            }
            SpecUpdate::Event(_) => Err("an event's update goes through apply_by".into()),
            SpecUpdate::Pin(descriptor, pinned) => {
                let descriptor = named(&descriptor, "a descriptor", MAX_DESCRIPTOR)?;
                match pinned {
                    true => self.descriptors.insert(descriptor),
                    false => self.descriptors.remove(&descriptor),
                };
                Ok(())
            }
        }
    }

    fn level_update(&mut self, update: Crud<NewLevel, LevelPatch>) -> PlinkoResult<()> {
        match update {
            Crud::Add(new) => {
                if self.level(new.id).is_some() {
                    return Err(PlinkoError::ItemExists(new.id));
                }
                let level = Level {
                    id: new.id,
                    name: named(&new.name, "a level's name", MAX_NAME)?,
                    prefix: prefix(&new.prefix)?,
                    next: 0,
                    editors: Default::default(),
                    rules: Rules::default(),
                    members: Vec::new(),
                };
                let at = self.level_position(new.after)?;
                self.levels.insert(at, level);
                Ok(())
            }
            Crud::Update(patch) => {
                let id = patch.id;
                let name = patch
                    .name
                    .map(|n| named(&n, "a level's name", MAX_NAME))
                    .transpose()?;
                let new_prefix = patch.prefix.map(|p| prefix(&p)).transpose()?;
                let level = self
                    .level_mut(id)
                    .ok_or(PlinkoError::ItemDoesNotExist(id))?;
                if let Some(name) = name {
                    level.name = name;
                }
                if let Some(new_prefix) = new_prefix {
                    level.prefix = new_prefix;
                }
                if let Some(rules) = patch.rules {
                    level.rules = rules;
                }
                if let Some(after) = patch.after {
                    if after == Some(id) {
                        return Err("a level cannot go below itself".into());
                    }
                    let at = self.depth(id).ok_or(PlinkoError::ItemDoesNotExist(id))?;
                    let level = self.levels.remove(at);
                    let at = self.level_position(after)?;
                    self.levels.insert(at, level);
                    // links that would point up stop the reorder
                    let ids: Vec<Uuid> = self.requirements.keys().copied().collect();
                    for requirement in ids {
                        if self.check_links(requirement).is_err() {
                            let key = self.requirements[&requirement].key.clone();
                            return Err(PlinkoError::Generic(format!(
                                "the order would turn a link of {key} upside down"
                            )));
                        }
                    }
                }
                Ok(())
            }
            Crud::Remove(id) => {
                let level = self.level(id).ok_or(PlinkoError::ItemDoesNotExist(id))?;
                if !level.members.is_empty() {
                    return Err("a level is emptied before it is deleted".into());
                }
                self.levels.retain(|l| l.id != id);
                Ok(())
            }
        }
    }

    fn level_position(&self, after: Option<Uuid>) -> PlinkoResult<usize> {
        match after {
            None => Ok(0),
            Some(after) => self
                .depth(after)
                .map(|i| i + 1)
                .ok_or(PlinkoError::ItemDoesNotExist(after)),
        }
    }

    fn group_update(&mut self, update: Crud<NewGroup, GroupPatch>) -> PlinkoResult<()> {
        match update {
            Crud::Add(new) => {
                if self.groups.contains_key(&new.id) {
                    return Err(PlinkoError::ItemExists(new.id));
                }
                self.check_place(new.place)?;
                let group = Group {
                    id: new.id,
                    name: named(&new.name, "a group's name", MAX_NAME)?,
                    place: new.place,
                    editors: Default::default(),
                    rules: Overrides::default(),
                    members: Vec::new(),
                };
                self.groups.insert(new.id, group);
                self.insert_member(Member::Group(new.id), new.place, new.after);
                Ok(())
            }
            Crud::Update(patch) => {
                let name = patch
                    .name
                    .map(|n| named(&n, "a group's name", MAX_NAME))
                    .transpose()?;
                let group = self
                    .groups
                    .get_mut(&patch.id)
                    .ok_or(PlinkoError::ItemDoesNotExist(patch.id))?;
                if let Some(name) = name {
                    group.name = name;
                }
                if let Some(rules) = patch.rules {
                    group.rules = rules;
                }
                Ok(())
            }
            Crud::Remove(id) => {
                let group = self
                    .groups
                    .get(&id)
                    .ok_or(PlinkoError::ItemDoesNotExist(id))?;
                if !group.members.is_empty() {
                    return Err("a group is emptied before it is deleted".into());
                }
                self.take_member(Member::Group(id));
                self.groups.remove(&id);
                self.unlink(Member::Group(id));
                Ok(())
            }
        }
    }

    fn requirement_update(
        &mut self,
        update: Crud<NewRequirement, RequirementPatch>,
    ) -> PlinkoResult<()> {
        match update {
            Crud::Add(new) => {
                if self.requirements.contains_key(&new.id) {
                    return Err(PlinkoError::ItemExists(new.id));
                }
                self.check_place(new.place)?;
                at_most(&new.statement, "a statement", MAX_STATEMENT)?;
                at_most(&new.document, "a document", MAX_DOCUMENT)?;
                let key = self.take_key(new.place.level);
                let requirement = Requirement {
                    id: new.id,
                    key,
                    place: new.place,
                    statement: new.statement.trim().to_string(),
                    document: new.document,
                    owner: None,
                    state: State::Open,
                    links: Vec::new(),
                    info: Vec::new(),
                    evidence: Vec::new(),
                };
                self.requirements.insert(new.id, requirement);
                self.insert_member(Member::Requirement(new.id), new.place, new.after);
                Ok(())
            }
            Crud::Update(patch) => {
                let id = patch.id;
                if let Some(statement) = &patch.statement {
                    at_most(statement, "a statement", MAX_STATEMENT)?;
                }
                if let Some(document) = &patch.document {
                    at_most(document, "a document", MAX_DOCUMENT)?;
                }
                if let Some(info) = &patch.info {
                    block::check(info, MAX_DOCUMENT)?;
                }
                let found = self
                    .requirements
                    .get_mut(&id)
                    .ok_or(PlinkoError::ItemDoesNotExist(id))?;
                if let Some(statement) = patch.statement {
                    found.statement = statement.trim().to_string();
                }
                if let Some(document) = patch.document {
                    found.document = document;
                }
                if let Some(owner) = patch.owner {
                    found.owner = owner;
                }
                if let Some(links) = patch.links {
                    found.links = links;
                }
                if let Some(info) = patch.info {
                    found.info = info;
                }
                self.check_links(id)
            }
            Crud::Remove(id) => {
                if !self.requirements.contains_key(&id) {
                    return Err(PlinkoError::ItemDoesNotExist(id));
                }
                self.take_member(Member::Requirement(id));
                self.requirements.remove(&id);
                self.unlink(Member::Requirement(id));
                Ok(())
            }
        }
    }
}
// }}}
