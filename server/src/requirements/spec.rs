// modules {{{
use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::common::{
    error::{PlinkoError, PlinkoResult},
    short_id::ShortId,
};
use crate::requirements::block::Block;
// }}}

/// A collection of requirements: its levels in order, and what is in them
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub(crate) id: ShortId,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) description: String,
    pub(crate) access: Access,
    #[serde(default)]
    pub(crate) viewers: Bin,
    #[serde(default)]
    pub(crate) editors: Bin,
    /// Highest first
    #[serde(default)]
    pub(crate) levels: Vec<Level>,
    #[serde(default)]
    pub(crate) groups: HashMap<Uuid, Group>,
    #[serde(default)]
    pub(crate) requirements: HashMap<Uuid, Requirement>,
    /// Descriptors of people pinned for the whole spec
    #[serde(default)]
    pub(crate) descriptors: BTreeSet<String>,
    /// The lifecycle, in order: the completed events first
    #[serde(default)]
    pub(crate) events: Vec<crate::requirements::timeline::Event>,
    /// What the completed events froze, a scope once each
    #[serde(default)]
    pub(crate) baselines: Vec<crate::requirements::timeline::Baseline>,
    /// The spec as each completed event left it, to compare with
    #[serde(default)]
    pub(crate) snapshots: HashMap<Uuid, Spec>,
}

// Spec supporting types {{{
/// Who sees a spec, as a whole
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Access {
    /// Only those in its bins
    #[default]
    Private,
    /// Everyone sees it, and those in its bins of editors edit it
    ReadOnly,
    /// Everyone sees it and edits it
    Public,
}

/// People and user groups, given a permission
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bin {
    pub users: BTreeSet<Uuid>,
    pub groups: BTreeSet<Uuid>,
}

// impl Bin {{{
impl Bin {
    pub fn is_empty(&self) -> bool {
        self.users.is_empty() && self.groups.is_empty()
    }

    pub fn has(&self, who: Who) -> bool {
        match who {
            Who::User(id) => self.users.contains(&id),
            Who::Group(id) => self.groups.contains(&id),
        }
    }

    /// Returns whether it changed
    pub(crate) fn set(&mut self, who: Who, present: bool) -> bool {
        let set = match who {
            Who::User(id) => (&mut self.users, id),
            Who::Group(id) => (&mut self.groups, id),
        };
        match present {
            true => set.0.insert(set.1),
            false => set.0.remove(&set.1),
        }
    }
}
// }}}

/// Someone a bin can hold
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Who {
    User(Uuid),
    Group(Uuid),
}

/// What satisfies a requirement
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rule {
    /// Being completed or dropped itself
    #[default]
    Own,
    /// Everything it links down to being satisfied
    Below,
    /// Both
    Both,
}

/// The rules of a level, which its groups can override
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rules {
    pub satisfaction: Rule,
    /// What is baselined only changes through an event of the timeline
    #[serde(default)]
    pub lock_baselined: bool,
}

/// A group's own rules, where it differs from what is above it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Overrides {
    pub satisfaction: Option<Rule>,
    #[serde(default)]
    pub lock_baselined: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    /// Starts the keys of its requirements, as `SYS` in `SYS-12`
    pub(crate) prefix: String,
    /// The number the next requirement's key takes
    pub(crate) next: u32,
    #[serde(default)]
    pub(crate) editors: Bin,
    #[serde(default)]
    pub(crate) rules: Rules,
    /// What is in no group, in order
    #[serde(default)]
    pub(crate) members: Vec<Member>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) place: Place,
    #[serde(default)]
    pub(crate) editors: Bin,
    #[serde(default)]
    pub(crate) rules: Overrides,
    /// In order
    #[serde(default)]
    pub(crate) members: Vec<Member>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Requirement {
    pub(crate) id: Uuid,
    /// Given when it is made, and again when it moves to another level
    pub(crate) key: String,
    pub(crate) place: Place,
    /// The short statement
    pub(crate) statement: String,
    /// The longer document, in Markdown
    #[serde(default)]
    pub(crate) document: String,
    /// `None` is a placeholder
    #[serde(default)]
    pub(crate) owner: Option<Uuid>,
    #[serde(default)]
    pub(crate) state: State,
    /// What it links down to, on lower levels
    #[serde(default)]
    pub(crate) links: Vec<Member>,
    /// Its information, beyond the statement and document
    #[serde(default)]
    pub(crate) info: Vec<Block>,
    /// What shows it complete, which changes at once, outside of any edit target
    #[serde(default)]
    pub(crate) evidence: Vec<Block>,
}

/// Whether a requirement is done with
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum State {
    #[default]
    Open,
    Completed,
    Dropped,
}

/// Where an item is: its level, and the group it is in, if any
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    pub level: Uuid,
    pub group: Option<Uuid>,
}

/// An item of a level: a requirement or a group
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Member {
    Requirement(Uuid),
    Group(Uuid),
}

// impl Member {{{
impl Member {
    pub fn id(self) -> Uuid {
        match self {
            Member::Requirement(id) | Member::Group(id) => id,
        }
    }
}
// }}}
// }}}

// accessors {{{
impl Spec {
    pub fn id(&self) -> &ShortId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn access(&self) -> Access {
        self.access
    }

    pub fn viewers(&self) -> &Bin {
        &self.viewers
    }

    pub fn editors(&self) -> &Bin {
        &self.editors
    }

    pub fn levels(&self) -> &[Level] {
        &self.levels
    }

    pub fn groups(&self) -> &HashMap<Uuid, Group> {
        &self.groups
    }

    pub fn requirements(&self) -> &HashMap<Uuid, Requirement> {
        &self.requirements
    }

    pub fn descriptors(&self) -> &BTreeSet<String> {
        &self.descriptors
    }
}

impl Level {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn editors(&self) -> &Bin {
        &self.editors
    }

    pub fn rules(&self) -> Rules {
        self.rules
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }
}

impl Group {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn place(&self) -> Place {
        self.place
    }

    pub fn editors(&self) -> &Bin {
        &self.editors
    }

    pub fn rules(&self) -> Overrides {
        self.rules
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }
}

impl Requirement {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn place(&self) -> Place {
        self.place
    }

    pub fn statement(&self) -> &str {
        &self.statement
    }

    pub fn document(&self) -> &str {
        &self.document
    }

    pub fn owner(&self) -> Option<Uuid> {
        self.owner
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn links(&self) -> &[Member] {
        &self.links
    }

    pub fn info(&self) -> &[Block] {
        &self.info
    }

    pub fn evidence(&self) -> &[Block] {
        &self.evidence
    }
}
// }}}

/// Whether a requirement is satisfied by its rule, and how many of what it links down to are
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Satisfaction {
    pub satisfied: bool,
    /// Satisfied, of all it links down to, leaving out what is dropped
    pub below: (usize, usize),
    pub rule: Rule,
}

// impl Spec {{{
impl Spec {
    /// All the plan work its requirements list, in their information and evidence
    pub fn work(&self) -> impl Iterator<Item = crate::requirements::block::Work> + '_ {
        self.requirements.values().flat_map(|r| {
            crate::requirements::block::work(&r.info)
                .chain(crate::requirements::block::work(&r.evidence))
                .collect::<Vec<_>>()
        })
    }

    /// The rule a requirement is satisfied by: its nearest group's own, or else its level's
    pub fn rule_of(&self, requirement: Uuid) -> Rule {
        let Some(place) = self.requirements.get(&requirement).map(|r| r.place) else {
            return Rule::default();
        };
        self.groups_around(place)
            .iter()
            .find_map(|g| self.groups.get(g)?.rules.satisfaction)
            .or_else(|| self.level(place.level).map(|l| l.rules.satisfaction))
            .unwrap_or_default()
    }

    /// The requirements a requirement's links reach: each one linked, and all in each group
    pub fn reached(&self, requirement: Uuid) -> Vec<Uuid> {
        let mut found = Vec::new();
        let links = self
            .requirements
            .get(&requirement)
            .map(|r| r.links.as_slice());
        for link in links.unwrap_or_default() {
            match link {
                Member::Requirement(id) => found.push(*id),
                Member::Group(group) => found.extend(self.requirements_in(*group)),
            }
        }
        found.sort();
        found.dedup();
        found
    }

    /// Whether each requirement is satisfied. Links point down, so the lowest level is worked out
    /// first and each level above reads the one below.
    pub fn satisfaction(&self) -> HashMap<Uuid, Satisfaction> {
        let mut done: HashMap<Uuid, Satisfaction> = HashMap::new();
        let mut order: Vec<&Requirement> = self.requirements.values().collect();
        order.sort_by_key(|r| std::cmp::Reverse(self.depth(r.place.level).unwrap_or(0)));
        for requirement in order {
            let rule = self.rule_of(requirement.id);
            let below: Vec<bool> = self
                .reached(requirement.id)
                .into_iter()
                .filter(|id| {
                    self.requirements
                        .get(id)
                        .is_some_and(|r| r.state != State::Dropped)
                })
                .map(|id| done.get(&id).is_some_and(|s| s.satisfied))
                .collect();
            let all_below = below.iter().all(|s| *s);
            let own = requirement.state == State::Completed;
            let satisfied = match rule {
                Rule::Own => own,
                Rule::Below if below.is_empty() => own,
                Rule::Below => all_below,
                Rule::Both => own && all_below,
            };
            let count = below.iter().filter(|s| **s).count();
            done.insert(
                requirement.id,
                Satisfaction {
                    satisfied,
                    below: (count, below.len()),
                    rule,
                },
            );
        }
        done
    }

    pub fn new(id: ShortId, name: String, access: Access) -> Self {
        Self {
            id,
            name,
            description: String::new(),
            access,
            viewers: Bin::default(),
            editors: Bin::default(),
            levels: Vec::new(),
            groups: HashMap::new(),
            requirements: HashMap::new(),
            descriptors: BTreeSet::new(),
            events: Vec::new(),
            baselines: Vec::new(),
            snapshots: HashMap::new(),
        }
    }

    pub fn level(&self, id: Uuid) -> Option<&Level> {
        self.levels.iter().find(|l| l.id == id)
    }

    pub(crate) fn level_mut(&mut self, id: Uuid) -> Option<&mut Level> {
        self.levels.iter_mut().find(|l| l.id == id)
    }

    /// Where the level is in the order, from the top
    pub fn depth(&self, level: Uuid) -> Option<usize> {
        self.levels.iter().position(|l| l.id == level)
    }

    /// Where a requirement or group is
    pub fn place_of(&self, member: Member) -> Option<Place> {
        match member {
            Member::Requirement(id) => self.requirements.get(&id).map(|r| r.place),
            Member::Group(id) => self.groups.get(&id).map(|g| g.place),
        }
    }

    /// The level a requirement or group is on
    pub fn level_of(&self, member: Member) -> Option<Uuid> {
        self.place_of(member).map(|p| p.level)
    }

    pub fn exists(&self, member: Member) -> bool {
        self.place_of(member).is_some()
    }

    /// What is directly in a place, in order
    pub fn members_of(&self, place: Place) -> &[Member] {
        let found = match place.group {
            Some(group) => self.groups.get(&group).map(|g| g.members.as_slice()),
            None => self.level(place.level).map(|l| l.members.as_slice()),
        };
        found.unwrap_or_default()
    }

    fn members_of_mut(&mut self, place: Place) -> Option<&mut Vec<Member>> {
        match place.group {
            Some(group) => self.groups.get_mut(&group).map(|g| &mut g.members),
            None => self.level_mut(place.level).map(|l| &mut l.members),
        }
    }

    /// The groups `place` is inside, the nearest first
    pub fn groups_around(&self, place: Place) -> Vec<Uuid> {
        let mut found = Vec::new();
        let mut next = place.group;
        while let Some(id) = next {
            if found.contains(&id) {
                break;
            }
            found.push(id);
            next = self.groups.get(&id).and_then(|g| g.place.group);
        }
        found
    }

    /// Every requirement inside a group, through the groups inside it
    pub fn requirements_in(&self, group: Uuid) -> Vec<Uuid> {
        let mut found = Vec::new();
        let mut pending = vec![group];
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            for member in self
                .groups
                .get(&id)
                .map(|g| g.members.as_slice())
                .unwrap_or_default()
            {
                match member {
                    Member::Requirement(r) => found.push(*r),
                    Member::Group(g) => pending.push(*g),
                }
            }
        }
        found
    }

    /// What links down to `member`, as requirements
    pub fn links_up(&self, member: Member) -> Vec<Uuid> {
        let mut found: Vec<Uuid> = self
            .requirements
            .values()
            .filter(|r| r.links.contains(&member))
            .map(|r| r.id)
            .collect();
        found.sort();
        found
    }

    /// A place exists, and its group is on its level
    pub(crate) fn check_place(&self, place: Place) -> PlinkoResult<()> {
        self.level(place.level)
            .ok_or(PlinkoError::ItemDoesNotExist(place.level))?;
        if let Some(group) = place.group {
            let found = self
                .groups
                .get(&group)
                .ok_or(PlinkoError::ItemDoesNotExist(group))?;
            if found.place.level != place.level {
                return Err("a group is on a level of its own".into());
            }
        }
        Ok(())
    }

    /// Puts `member` in `place`, after `after`, first for none and last if it is not there
    pub(crate) fn insert_member(&mut self, member: Member, place: Place, after: Option<Member>) {
        let Some(members) = self.members_of_mut(place) else {
            return;
        };
        let at = match after {
            None => 0,
            Some(after) => members
                .iter()
                .position(|m| *m == after)
                .map_or(members.len(), |i| i + 1),
        };
        members.insert(at, member);
    }

    pub(crate) fn take_member(&mut self, member: Member) {
        let Some(place) = self.place_of(member) else {
            return;
        };
        if let Some(members) = self.members_of_mut(place) {
            members.retain(|m| *m != member);
        }
    }

    /// The next key of a level, taken
    pub(crate) fn take_key(&mut self, level: Uuid) -> String {
        let Some(level) = self.level_mut(level) else {
            return String::new();
        };
        level.next += 1;
        format!("{}-{}", level.prefix, level.next)
    }

    /// Every link points down a level, to something there
    pub(crate) fn check_links(&self, requirement: Uuid) -> PlinkoResult<()> {
        let Some(found) = self.requirements.get(&requirement) else {
            return Ok(());
        };
        let depth = self.depth(found.place.level);
        let mut seen = HashSet::new();
        for link in &found.links {
            if !seen.insert(*link) {
                return Err(PlinkoError::ItemExists(link.id()));
            }
            let lower = self.level_of(*link).and_then(|l| self.depth(l));
            match (depth, lower) {
                (_, None) => return Err(PlinkoError::ItemDoesNotExist(link.id())),
                (Some(depth), Some(lower)) if lower > depth => {}
                _ => return Err("a requirement links only down to a lower level".into()),
            }
        }
        Ok(())
    }

    /// Takes away every link to `member`
    pub(crate) fn unlink(&mut self, member: Member) {
        for requirement in self.requirements.values_mut() {
            requirement.links.retain(|l| *l != member);
        }
    }

    /// The requirements, and groups, inside a group as it moves, with the group itself
    fn moving_with(&self, member: Member) -> Vec<Member> {
        let mut found = vec![member];
        if let Member::Group(group) = member {
            let mut pending = vec![group];
            while let Some(id) = pending.pop() {
                for inner in self
                    .groups
                    .get(&id)
                    .map(|g| g.members.as_slice())
                    .unwrap_or_default()
                {
                    found.push(*inner);
                    if let Member::Group(g) = inner {
                        pending.push(*g);
                    }
                }
            }
        }
        found
    }

    /// Moves items to `place`, after `after`, in the order given. An item moved to another level
    /// keeps only the links that still point down: one moving up takes, for a parent now on its
    /// level or below, that parent's own parents above it; one moving down loses the children
    /// now on its level or above. A requirement moved to another level gets a new key.
    pub(crate) fn move_members(
        &mut self,
        items: &[Member],
        place: Place,
        after: Option<Member>,
    ) -> PlinkoResult<()> {
        self.check_place(place)?;
        for item in items {
            if !self.exists(*item) {
                return Err(PlinkoError::ItemDoesNotExist(item.id()));
            }
            // a group cannot go inside itself
            if let Member::Group(id) = item
                && (place.group == Some(*id) || self.groups_around(place).contains(id))
            {
                return Err(PlinkoError::GroupCycle(*id));
            }
        }
        let mut after = after.filter(|a| !items.contains(a));
        for item in items {
            let from = self.place_of(*item).expect("checked above");
            self.take_member(*item);
            self.insert_member(*item, place, after);
            after = Some(*item);
            match *item {
                Member::Requirement(id) => {
                    if let Some(r) = self.requirements.get_mut(&id) {
                        r.place = place;
                    }
                }
                Member::Group(id) => {
                    if let Some(g) = self.groups.get_mut(&id) {
                        g.place = place;
                    }
                }
            }
            if from.level != place.level {
                for moved in self.moving_with(*item) {
                    self.change_level(moved, place.level);
                }
            }
        }
        Ok(())
    }

    /// The links and key of an item now on `level`, after it moved with what is around it
    fn change_level(&mut self, member: Member, level: Uuid) {
        match member {
            Member::Group(id) => {
                if let Some(g) = self.groups.get_mut(&id) {
                    g.place.level = level;
                }
            }
            Member::Requirement(id) => {
                if let Some(r) = self.requirements.get_mut(&id) {
                    r.place.level = level;
                }
                let key = self.take_key(level);
                if let Some(r) = self.requirements.get_mut(&id) {
                    r.key = key;
                }
            }
        }
        let Some(depth) = self.depth(level) else {
            return;
        };
        let depth_of = |spec: &Spec, m: Member| spec.level_of(m).and_then(|l| spec.depth(l));
        // its own links down that no longer point down go
        if let Member::Requirement(id) = member {
            let links = self
                .requirements
                .get(&id)
                .map(|r| r.links.clone())
                .unwrap_or_default();
            let kept: Vec<Member> = links
                .into_iter()
                .filter(|l| depth_of(self, *l).is_some_and(|d| d > depth))
                .collect();
            if let Some(r) = self.requirements.get_mut(&id) {
                r.links = kept;
            }
        }
        // links to it from its level or below go, each replaced by the parents above it of
        // the one that linked
        let mut replacing: Vec<Uuid> = self
            .links_up(member)
            .into_iter()
            .filter(|p| depth_of(self, Member::Requirement(*p)).is_some_and(|d| d >= depth))
            .collect();
        let mut seen = HashSet::new();
        let mut new_parents = BTreeSet::new();
        while let Some(parent) = replacing.pop() {
            if !seen.insert(parent) {
                continue;
            }
            if let Some(p) = self.requirements.get_mut(&parent) {
                p.links.retain(|l| *l != member);
            }
            for grand in self.parents_of(Member::Requirement(parent)) {
                match depth_of(self, Member::Requirement(grand)).is_some_and(|d| d < depth) {
                    true => {
                        new_parents.insert(grand);
                    }
                    false => replacing.push(grand),
                }
            }
        }
        for parent in new_parents {
            if let Some(p) = self.requirements.get_mut(&parent)
                && !p.links.contains(&member)
            {
                p.links.push(member);
            }
        }
    }

    /// What links down to `member`, directly or to a group it is in
    pub fn parents_of(&self, member: Member) -> Vec<Uuid> {
        let mut found = self.links_up(member);
        if let Some(place) = self.place_of(member) {
            for group in self.groups_around(place) {
                found.extend(self.links_up(Member::Group(group)));
            }
        }
        found.sort();
        found.dedup();
        found
    }
}
// }}}
