//! A spec's requirements in three columns: the level being worked on in the middle, the one above
//! on the left and the one below on the right, each side showing what is connected to what is
//! highlighted or selected.

// modules {{{
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    multitenancy::tenant_update::TenantUpdateType,
    protocol::Created,
    requirements::{
        spec::{Member, Place, Spec, State},
        timeline::{self, Checked, EventUpdate, Frozen, Mark, ReviewKind},
        update::{
            GroupPatch, NewGroup, NewRequirement, RequirementPatch, SpecTenantUpdate, SpecUpdate,
        },
    },
};
use uuid::Uuid;

use crate::spec::timeline::PickFor;

use crate::{
    icons::{Icon, IconKind},
    keyscope::{Action, Binding, Kind, Scope, Table, doc},
    spec::rows::{self, Node, Stop, Tie},
    sync::Sync,
    ui::{KeyBadge, use_sync},
};
// }}}

/// Which column
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// The level above the middle one
    Up,
    Centre,
    /// The level below
    Down,
    /// A level further off, this many from the middle
    Far(isize),
}

impl Side {
    /// How many levels from the middle
    pub fn delta(self) -> isize {
        match self {
            Side::Up => -1,
            Side::Centre => 0,
            Side::Down => 1,
            Side::Far(d) => d,
        }
    }

    fn of(delta: isize) -> Self {
        match delta {
            -1 => Side::Up,
            0 => Side::Centre,
            1 => Side::Down,
            d => Side::Far(d),
        }
    }
}

/// Something being written: a requirement's statement, document, owner and data, or a group's
/// name
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub statement: String,
    pub document: String,
    pub owner: Option<Uuid>,
    pub info: Vec<plinko::requirements::block::Block>,
    /// A group's own rules
    pub rules: plinko::requirements::spec::Overrides,
}

/// What a draft makes or changes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Making {
    Requirement(Uuid),
    Group(Uuid),
    NewRequirement { place: Place, after: Option<Member> },
    NewGroup { place: Place, after: Option<Member> },
}

/// Items being moved, and where they would go
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moving {
    pub items: Vec<Member>,
    pub to: (Place, Option<Member>),
}

/// A short list of keys open over the column
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Add,
    State,
}

// Diff {{{
/// How the spec shown differs from what it is compared with
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    pub marks: HashMap<Member, Mark>,
    /// Changed by the events stacked under the targeted one, shown fainter
    pub faint: HashSet<Member>,
    /// What was removed, by level: its key or name, and its statement
    pub removed: Vec<(Uuid, String, String)>,
    /// The targeted event's changes that another change met since they were staged, and those
    /// that can no longer be made
    pub met: usize,
    pub lost: usize,
}

impl Diff {
    fn new(real: &Spec, shown: &Spec, target: Option<Uuid>, against: Option<Uuid>) -> Self {
        let (base, faint) = match (against, target) {
            (Some(against), _) => (real.at_event(against), HashSet::new()),
            (None, Some(target)) => {
                let before = real.before_event(target);
                let faint = timeline::compare(real, &before).into_keys().collect();
                (Some(before), faint)
            }
            (None, None) => (None, HashSet::new()),
        };
        let Some(base) = base else {
            return Self::default();
        };
        let marks = timeline::compare(&base, shown);
        let mut removed: Vec<(Uuid, String, String)> = marks
            .iter()
            .filter(|(_, m)| **m == Mark::Removed)
            .filter_map(|(member, _)| match member {
                Member::Requirement(id) => base.requirements().get(id).map(|r| {
                    (
                        r.place().level,
                        r.key().to_string(),
                        r.statement().to_string(),
                    )
                }),
                Member::Group(id) => base
                    .groups()
                    .get(id)
                    .map(|g| (g.place().level, "Group".to_string(), g.name().to_string())),
            })
            .collect();
        removed.sort();
        let (met, lost) = match target {
            Some(target) => {
                let own: HashSet<Uuid> = real
                    .event(target)
                    .map(|e| e.staged().iter().map(|s| s.id).collect())
                    .unwrap_or_default();
                let projection = real.projected(Some(target));
                let met: HashSet<Uuid> = projection.met.iter().map(|(id, _)| *id).collect();
                (
                    met.intersection(&own).count(),
                    projection.lost.iter().filter(|id| own.contains(id)).count(),
                )
            }
            None => (0, 0),
        };
        Self {
            marks,
            faint,
            removed,
            met,
            lost,
        }
    }

    fn of(&self, member: Member) -> Option<&Mark> {
        self.marks.get(&member)
    }
}
// }}}

// Cols {{{
/// Everything the columns share, which the keys act on
#[derive(Clone, Copy)]
pub struct Cols {
    pub spec: ShortId,
    pub ui: crate::spec::SpecUi,
    sync: Sync,
    /// The spec as shown: as it will be after the targeted event, if one is
    pub data: Memo<Option<Spec>>,
    /// The event edits go to, Ad Hoc for none
    pub target: RwSignal<Option<Uuid>>,
    /// How what is shown differs from what it is compared with
    pub diff: Memo<Diff>,
    /// Whether each requirement is satisfied
    pub satisfaction:
        Memo<std::collections::HashMap<Uuid, plinko::requirements::spec::Satisfaction>>,
    /// The level in the middle
    pub centre: RwSignal<Option<Uuid>>,
    pub highlight: RwSignal<Option<Stop>>,
    /// Stays on as the middle moves between levels
    pub selected: RwSignal<Option<Member>>,
    /// Several items, acted on together
    pub picked: RwSignal<BTreeSet<Member>>,
    /// Where a range of picked items started, while one is being picked
    pub ranging: RwSignal<Option<Stop>>,
    pub collapsed: RwSignal<HashSet<Uuid>>,
    pub making: RwSignal<Option<Making>>,
    pub text: RwSignal<Text>,
    /// What the draft started as, to tell whether it changed
    pub was: RwSignal<Text>,
    /// Escape was pressed on a changed draft, which asks first
    pub asking: RwSignal<bool>,
    pub moving: RwSignal<Option<Moving>>,
    /// The move is following the pointer, from a grab handle
    pub dragging: RwSignal<bool>,
    /// How tall the outline of where moving items would go is, and what it says
    pub room: RwSignal<(f64, String)>,
    /// The side column whose links are being picked
    pub linking: RwSignal<Option<Side>>,
    pub link_at: RwSignal<Option<Member>>,
    pub filter: RwSignal<String>,
    pub menu: RwSignal<Option<Menu>>,
    pub deleting: RwSignal<bool>,
    pub grouping: RwSignal<bool>,
    pub completing: RwSignal<Option<Uuid>>,
    pub search: NodeRef<leptos::html::Input>,
}

impl Cols {
    fn new(spec: ShortId, sync: Sync, selected: Option<Uuid>) -> Self {
        let real = Memo::new(move |_| {
            sync.tenant
                .with(|t| t.as_ref()?.specs().get(&spec).cloned())
        });
        let ui = expect_context::<crate::spec::SpecUi>();
        let (target, compare) = (ui.target, ui.compare);
        let data = Memo::new(move |_| {
            let at = target.get();
            real.with(|r| {
                let r = r.as_ref()?;
                Some(match at {
                    Some(at) => r.projected(Some(at)).spec,
                    None => r.clone(),
                })
            })
        });
        // `real` before `data`, which reads it: see AGENTS.md
        let diff = Memo::new(move |_| {
            let (at, against) = (target.get(), compare.get());
            real.with(|r| {
                let Some(r) = r.as_ref() else {
                    return Diff::default();
                };
                data.with(|d| {
                    let Some(d) = d.as_ref() else {
                        return Diff::default();
                    };
                    Diff::new(r, d, at, against)
                })
            })
        });
        let start = data.with_untracked(|d| {
            let d = d.as_ref()?;
            let found = selected.and_then(|id| d.requirements().get(&id));
            found
                .map(|r| r.place().level)
                .or_else(|| d.levels().first().map(|l| l.id()))
        });
        let satisfaction = Memo::new(move |_| {
            data.with(|d| d.as_ref().map(Spec::satisfaction).unwrap_or_default())
        });
        Self {
            spec,
            ui,
            sync,
            data,
            target,
            diff,
            satisfaction,
            centre: RwSignal::new(start),
            highlight: RwSignal::new(selected.map(Stop::Requirement)),
            selected: RwSignal::new(selected.map(Member::Requirement)),
            picked: RwSignal::new(BTreeSet::new()),
            ranging: RwSignal::new(None),
            collapsed: RwSignal::new(HashSet::new()),
            making: RwSignal::new(None),
            text: RwSignal::new(Text::default()),
            was: RwSignal::new(Text::default()),
            asking: RwSignal::new(false),
            moving: RwSignal::new(None),
            dragging: RwSignal::new(false),
            room: RwSignal::new((28.0, String::new())),
            linking: RwSignal::new(None),
            link_at: RwSignal::new(None),
            filter: RwSignal::new(String::new()),
            menu: RwSignal::new(None),
            deleting: RwSignal::new(false),
            grouping: RwSignal::new(false),
            completing: RwSignal::new(None),
            search: NodeRef::new(),
        }
    }

    pub fn send(self, update: SpecUpdate) {
        self.sync.send(to_spec(self.spec, self.staged(update)));
    }

    pub fn send_then(self, update: SpecUpdate, then: impl FnOnce(Option<Created>) + 'static) {
        self.sync
            .send_then(to_spec(self.spec, self.staged(update)), then);
    }

    /// An edit goes to the targeted event, if one is and the edit is of what is staged
    fn staged(self, update: SpecUpdate) -> SpecUpdate {
        let stageable = matches!(
            update,
            SpecUpdate::Requirement(_) | SpecUpdate::Group(_) | SpecUpdate::Move { .. }
        );
        match self.target.get_untracked() {
            Some(event) if stageable => SpecUpdate::Event(EventUpdate::Stage {
                event,
                id: Uuid::new_v4(),
                update: Box::new(update),
            }),
            _ => update,
        }
    }

    /// The level `delta` from the middle
    fn level_at_untracked(self, delta: isize) -> Option<Uuid> {
        self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            let centre = self.centre.get_untracked()?;
            let at = d.depth(centre)? as isize + delta;
            (at >= 0).then(|| d.levels().get(at as usize).map(|l| l.id()))?
        })
    }

    /// What the actions act on: the picked items, or else the selected, or else the highlighted
    pub fn targets(self) -> Vec<Member> {
        let picked = self.picked.get_untracked();
        if !picked.is_empty() {
            return picked.into_iter().collect();
        }
        let one = self
            .selected
            .get_untracked()
            .or_else(|| self.highlight.get_untracked().and_then(Stop::member));
        one.into_iter().collect()
    }

    /// Where something new goes: at the bottom of the group highlighted, by its head or by
    /// something in it, or of the group selected with nothing highlighted; else at the bottom of
    /// the level
    fn new_place(self) -> Option<(Place, Option<Member>)> {
        let level = self.centre.get_untracked()?;
        self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            let group = match self.highlight.get_untracked() {
                Some(Stop::Empty(place)) if place.level == level => return Some((place, None)),
                Some(Stop::Group(group)) => Some(group),
                Some(Stop::Requirement(id)) => {
                    d.place_of(Member::Requirement(id)).and_then(|p| p.group)
                }
                Some(Stop::Empty(_)) | None => match self.selected.get_untracked() {
                    Some(Member::Group(group)) => Some(group),
                    _ => None,
                },
            }
            .filter(|g| d.level_of(Member::Group(*g)) == Some(level));
            let place = Place { level, group };
            Some((place, d.members_of(place).last().copied()))
        })
    }
}

fn to_spec(spec: ShortId, update: SpecUpdate) -> TenantUpdateType {
    TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(update)))
}
// }}}

// trees {{{
/// The middle column's tree, with the draft of something new in it
fn centre_tree(c: Cols) -> Memo<Vec<Node>> {
    Memo::new(move |_| {
        let Some(level) = c.centre.get() else {
            return Vec::new();
        };
        let collapsed = c.collapsed.get();
        let typed = c.filter.get();
        c.data.with(|d| {
            let Some(d) = d.as_ref() else {
                return Vec::new();
            };
            let keep = found(d, level, &typed, c.linking.get().is_some());
            let nodes = rows::tree(d, level, keep.as_ref(), &collapsed);
            match c.making.get() {
                Some(
                    Making::NewRequirement { place, after } | Making::NewGroup { place, after },
                ) if place.level == level => rows::with_draft(nodes, level, place, after),
                _ => nodes,
            }
        })
    })
}

/// What a search of the middle column finds, while it is not finding links
fn found(d: &Spec, level: Uuid, typed: &str, linking: bool) -> Option<BTreeMap<Member, Tie>> {
    if typed.trim().is_empty() || linking {
        return None;
    }
    let found: Vec<&plinko::requirements::spec::Requirement> = d
        .requirements()
        .values()
        .filter(|r| r.place().level == level)
        .collect();
    let ranked = crate::fuzzy::ranked(typed, &found, |r| r.statement());
    let mut by_key = crate::fuzzy::ranked(typed, &found, |r| r.key());
    by_key.extend(ranked);
    Some(
        by_key
            .into_iter()
            .map(|r| (Member::Requirement(r.id()), Tie::Direct))
            .collect(),
    )
}

/// What is looked at: the selected item, or else the highlighted one
fn focus(c: Cols) -> Memo<Vec<Member>> {
    Memo::new(move |_| {
        let picked = c.picked.get();
        if !picked.is_empty() {
            return picked.into_iter().collect();
        }
        c.selected
            .get()
            .or_else(|| c.highlight.get().and_then(Stop::member))
            .into_iter()
            .collect()
    })
}

/// Everything connected to what is looked at; with nothing looked at, to everything in the middle
fn ties(c: Cols, focus: Memo<Vec<Member>>, centre: Memo<Vec<Node>>) -> Memo<BTreeMap<Member, Tie>> {
    Memo::new(move |_| {
        let mut looked = focus.get();
        if looked.is_empty() {
            looked = rows::stops(&centre.get())
                .into_iter()
                .filter_map(Stop::member)
                .collect();
        }
        c.data
            .with(|d| d.as_ref().map(|d| rows::connected(d, &looked)))
            .unwrap_or_default()
    })
}

/// A side column's tree: what is connected, or everything while its links are being picked
fn side_tree(
    c: Cols,
    level: Uuid,
    side: Memo<Side>,
    ties: Memo<BTreeMap<Member, Tie>>,
    focus: Memo<Vec<Member>>,
) -> Memo<Vec<Node>> {
    Memo::new(move |_| {
        // `ties` is made from `focus`, so focus is read first (see AGENTS.md)
        let looked = focus.get();
        let side = side.get();
        let collapsed = c.collapsed.get();
        let all = c.linking.get() == Some(side);
        let typed = c.filter.get();
        c.data.with(|d| {
            let Some(d) = d.as_ref() else {
                return Vec::new();
            };
            if all {
                let keep = (!typed.trim().is_empty()).then(|| {
                    let found: Vec<&plinko::requirements::spec::Requirement> = d
                        .requirements()
                        .values()
                        .filter(|r| r.place().level == level)
                        .collect();
                    let mut ranked = crate::fuzzy::ranked(&typed, &found, |r| r.key());
                    ranked.extend(crate::fuzzy::ranked(&typed, &found, |r| r.statement()));
                    ranked
                        .into_iter()
                        .map(|r| (Member::Requirement(r.id()), Tie::Direct))
                        .collect::<BTreeMap<_, _>>()
                });
                return rows::tree(d, level, keep.as_ref(), &collapsed);
            }
            // with nothing looked at, a level shows all of itself
            if looked.is_empty() {
                return rows::tree(d, level, None, &collapsed);
            }
            // what is looked at shows in its own column too, as the middle moves away from it
            let mut keep = ties.get();
            for member in looked {
                keep.insert(member, Tie::Direct);
            }
            rows::tree(d, level, Some(&keep), &collapsed)
        })
    })
}

/// Where the cursor of the column being linked from stops: its requirements and, below, groups
fn link_stops(nodes: &[Node], side: Side) -> Vec<Member> {
    let mut found = Vec::new();
    for node in nodes {
        match node {
            Node::Requirement(id) => found.push(Member::Requirement(*id)),
            Node::Group { id, children, .. } => {
                if side == Side::Down {
                    found.push(Member::Group(*id));
                }
                found.extend(link_stops(children, side));
            }
            _ => {}
        }
    }
    found
}
// }}}

// acting {{{
impl Cols {
    /// The middle column's stops, as now
    fn stops(self) -> Vec<Stop> {
        let tree = centre_tree_now(self);
        rows::stops(&tree)
    }

    /// Moves the highlight `delta` stops along the middle column, picking the range as it goes
    fn step(self, delta: isize) -> bool {
        let stops = self.stops();
        if stops.is_empty() {
            return false;
        }
        let at = self
            .highlight
            .get_untracked()
            .and_then(|h| stops.iter().position(|s| *s == h));
        let to = match at {
            None => 0,
            Some(i) => (i as isize + delta).clamp(0, stops.len() as isize - 1) as usize,
        };
        self.highlight.set(Some(stops[to]));
        if let Some(from) = self.ranging.get_untracked()
            && let Some(start) = stops.iter().position(|s| *s == from)
        {
            let (a, b) = (start.min(to), start.max(to));
            let range = stops[a..=b].iter().filter_map(|s| s.member()).collect();
            self.picked.set(range);
        }
        scroll_to_highlight();
        true
    }

    /// Moves the middle column a level up or down, keeping what is selected
    fn shift(self, delta: isize) -> bool {
        let Some(level) = self.level_at_untracked(delta) else {
            return false;
        };
        self.centre.set(Some(level));
        // the highlight goes to the first thing connected to what is selected; with nothing
        // selected it waits for a step, so every level shows whole
        let stops = self.stops();
        let tied = self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            let selected = self.selected.get_untracked()?;
            let ties = rows::connected(d, &[selected]);
            stops
                .iter()
                .find(|s| s.member().is_some_and(|m| ties.contains_key(&m)))
                .copied()
        });
        let here = self
            .selected
            .get_untracked()
            .map(Stop::of)
            .filter(|s| stops.contains(s));
        self.highlight.set(here.or(tied));
        self.ranging.set(None);
        true
    }

    /// Selects what is highlighted, or makes something in the empty space highlighted
    fn choose(self) -> bool {
        match self.highlight.get_untracked() {
            Some(Stop::Empty(_)) => self.start_new(false),
            Some(stop) => {
                let member = stop.member();
                let again = self.selected.get_untracked() == member;
                self.selected.set(if again { None } else { member });
                true
            }
            None => false,
        }
    }

    /// Picks a requirement or a group for the review set of the event being made
    fn pick_member(self, member: Member) -> bool {
        let Some(kind) = self.ui.picking.get_untracked() else {
            return false;
        };
        let group_of = |id| {
            self.data
                .with_untracked(|d| d.as_ref()?.place_of(Member::Requirement(id))?.group)
        };
        let item = match (kind, member) {
            (PickFor::Satisfied, Member::Requirement(id)) => {
                ReviewKind::Satisfied(Checked::Requirement(id))
            }
            (PickFor::Satisfied, Member::Group(id)) => ReviewKind::Satisfied(Checked::Group(id)),
            (PickFor::Baseline, Member::Group(id)) => ReviewKind::Baseline(Frozen::Group(id)),
            // a requirement is baselined with its group
            (PickFor::Baseline, Member::Requirement(id)) => match group_of(id) {
                Some(group) => ReviewKind::Baseline(Frozen::Group(group)),
                None => return false,
            },
        };
        self.ui.picked(item);
        true
    }

    fn pick_highlighted(self) -> bool {
        match self.highlight.get_untracked() {
            Some(Stop::Empty(Place {
                group: Some(group), ..
            })) => self.pick_member(Member::Group(group)),
            Some(stop) => stop.member().is_some_and(|m| self.pick_member(m)),
            None => false,
        }
    }

    /// Picks the level in the middle
    fn pick_level(self) -> bool {
        let (Some(kind), Some(level)) =
            (self.ui.picking.get_untracked(), self.centre.get_untracked())
        else {
            return false;
        };
        self.ui.picked(match kind {
            PickFor::Satisfied => ReviewKind::Satisfied(Checked::Level(level)),
            PickFor::Baseline => ReviewKind::Baseline(Frozen::Level(level)),
        });
        true
    }

    /// Starts writing something new where it goes
    fn start_new(self, group: bool) -> bool {
        let Some((place, after)) = self.new_place() else {
            return false;
        };
        self.menu.set(None);
        let making = match group {
            true => Making::NewGroup { place, after },
            false => Making::NewRequirement { place, after },
        };
        self.text.set(Text::default());
        self.was.set(Text::default());
        self.asking.set(false);
        self.making.set(Some(making));
        true
    }

    /// Edits the requirement or group acted on
    pub fn edit(self) -> bool {
        let target = match self.targets().as_slice() {
            [one] => *one,
            _ => match self.highlight.get_untracked().and_then(Stop::member) {
                Some(one) => one,
                None => return false,
            },
        };
        let text = self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            match target {
                Member::Requirement(id) => d.requirements().get(&id).map(|r| Text {
                    statement: r.statement().to_string(),
                    document: r.document().to_string(),
                    owner: r.owner(),
                    info: r.info().to_vec(),
                    ..Text::default()
                }),
                Member::Group(id) => d.groups().get(&id).map(|g| Text {
                    statement: g.name().to_string(),
                    rules: g.rules(),
                    ..Text::default()
                }),
            }
        });
        let Some(text) = text else {
            return false;
        };
        self.text.set(text.clone());
        self.was.set(text);
        self.asking.set(false);
        self.making.set(Some(match target {
            Member::Requirement(id) => Making::Requirement(id),
            Member::Group(id) => Making::Group(id),
        }));
        // its card is where it is edited
        self.selected.set(Some(target));
        true
    }

    /// Saves the draft; `again` starts another after what was made
    pub fn save(self, again: bool) {
        let Some(making) = self.making.get_untracked() else {
            return;
        };
        let text = self.text.get_untracked();
        let was = self.was.get_untracked();
        self.asking.set(false);
        match making {
            Making::Requirement(id) => {
                if text != was {
                    let patch = RequirementPatch {
                        id,
                        statement: (text.statement != was.statement).then_some(text.statement),
                        document: (text.document != was.document).then_some(text.document),
                        owner: (text.owner != was.owner).then_some(text.owner),
                        info: (text.info != was.info).then_some(text.info),
                        ..Default::default()
                    };
                    self.send(SpecUpdate::Requirement(Crud::Update(patch)));
                }
                self.making.set(None);
            }
            Making::Group(id) => {
                let named = text.statement != was.statement && !text.statement.trim().is_empty();
                let ruled = text.rules != was.rules;
                if named || ruled {
                    let patch = GroupPatch {
                        id,
                        name: named.then_some(text.statement),
                        rules: ruled.then_some(text.rules),
                    };
                    self.send(SpecUpdate::Group(Crud::Update(patch)));
                }
                self.making.set(None);
            }
            Making::NewRequirement { place, after } => {
                if text.statement.trim().is_empty() {
                    self.making.set(None);
                    return;
                }
                let new = NewRequirement {
                    id: Uuid::new_v4(),
                    statement: text.statement,
                    document: text.document,
                    place,
                    after,
                };
                // the next is open at once, so nothing typed waits for the server; once the new
                // one is made, the next moves after it
                match again {
                    true => {
                        self.text.set(Text::default());
                        self.was.set(Text::default());
                    }
                    false => self.making.set(None),
                }
                let cols = self;
                self.send_then(SpecUpdate::Requirement(Crud::Add(new)), move |created| {
                    let Some(Created::Item(id)) = created else {
                        return;
                    };
                    cols.highlight.set(Some(Stop::Requirement(id)));
                    if again && cols.making.get_untracked() == Some(making) {
                        cols.making.set(Some(Making::NewRequirement {
                            place,
                            after: Some(Member::Requirement(id)),
                        }));
                    }
                });
            }
            Making::NewGroup { place, after } => {
                self.making.set(None);
                if text.statement.trim().is_empty() {
                    return;
                }
                let new = NewGroup {
                    id: Uuid::new_v4(),
                    name: text.statement,
                    place,
                    after,
                };
                let cols = self;
                self.send_then(SpecUpdate::Group(Crud::Add(new)), move |created| {
                    if let Some(Created::Item(id)) = created {
                        let inside = Place {
                            level: place.level,
                            group: Some(id),
                        };
                        cols.highlight.set(Some(Stop::Empty(inside)));
                    }
                });
            }
        }
    }

    /// Leaves the draft, asking first if it changed
    pub fn leave(self) {
        if self.making.get_untracked().is_none() {
            return;
        }
        let changed = self.text.get_untracked() != self.was.get_untracked();
        if changed && !self.asking.get_untracked() {
            self.asking.set(true);
            return;
        }
        self.asking.set(false);
        self.making.set(None);
    }

    fn set_state(self, state: State) -> bool {
        self.menu.set(None);
        let ids: Vec<Uuid> = self
            .targets()
            .into_iter()
            .filter_map(|m| match m {
                Member::Requirement(id) => Some(id),
                Member::Group(_) => None,
            })
            .collect();
        // completing one asks for what shows it is done first
        if state == State::Completed && ids.len() == 1 {
            self.completing.set(Some(ids[0]));
            return true;
        }
        for id in ids {
            self.send(SpecUpdate::State(id, state));
        }
        true
    }

    fn collapse(self, all: bool, shut: bool) -> bool {
        let ids: Vec<Uuid> = match all {
            true => self.data.with_untracked(|d| {
                d.as_ref()
                    .map(|d| d.groups().keys().copied().collect())
                    .unwrap_or_default()
            }),
            false => {
                let around = self.data.with_untracked(|d| {
                    let d = d.as_ref()?;
                    match self.highlight.get_untracked()? {
                        // a group's head shuts that group, or once shut, the one around it
                        Stop::Group(id)
                            if !shut || !self.collapsed.with_untracked(|c| c.contains(&id)) =>
                        {
                            Some(id)
                        }
                        Stop::Empty(place) => place.group,
                        stop => d.place_of(stop.member()?)?.group,
                    }
                });
                around.into_iter().collect()
            }
        };
        if ids.is_empty() {
            return false;
        }
        self.collapsed.update(|c| {
            for id in &ids {
                match shut {
                    true => c.insert(*id),
                    false => c.remove(id),
                };
            }
        });
        if shut && !all {
            self.highlight.set(ids.first().map(|g| Stop::Group(*g)));
        }
        true
    }

    /// The group around what is highlighted
    fn outer(self) -> bool {
        let around = self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            match self.highlight.get_untracked()? {
                Stop::Empty(place) => place.group,
                stop => d.place_of(stop.member()?)?.group,
            }
        });
        let Some(group) = around else {
            return false;
        };
        self.highlight.set(Some(Stop::Group(group)));
        self.selected.set(Some(Member::Group(group)));
        true
    }

    fn toggle_pick(self) -> bool {
        let Some(member) = self.highlight.get_untracked().and_then(Stop::member) else {
            return false;
        };
        self.picked.update(|p| {
            if !p.remove(&member) {
                p.insert(member);
            }
        });
        true
    }

    fn start_range(self) -> bool {
        let Some(stop) = self.highlight.get_untracked() else {
            return false;
        };
        match self.ranging.get_untracked() {
            Some(_) => self.ranging.set(None),
            None => {
                self.ranging.set(Some(stop));
                self.picked.set(stop.member().into_iter().collect());
            }
        }
        true
    }
}

/// The middle column's tree, worked out again for a key handler
fn centre_tree_now(c: Cols) -> Vec<Node> {
    let Some(level) = c.centre.get_untracked() else {
        return Vec::new();
    };
    let collapsed = c.collapsed.get_untracked();
    let typed = c.filter.get_untracked();
    let linking = c.linking.get_untracked().is_some();
    c.data.with_untracked(|d| {
        d.as_ref()
            .map(|d| {
                let keep = found(d, level, &typed, linking);
                rows::tree(d, level, keep.as_ref(), &collapsed)
            })
            .unwrap_or_default()
    })
}

fn scroll_to_highlight() {
    use wasm_bindgen::JsCast;
    let found = |selector: &str| {
        document()
            .query_selector(selector)
            .ok()
            .flatten()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    };
    let (Some(at), Some(body)) = (
        // a group's head, rather than the whole of a long group
        found(
            ".reqcol.centre .reqgroup.at > .grouphead, .reqcol.centre .reqrow.at, .reqcol.centre .at",
        ),
        found(".reqcol.centre .colbody"),
    ) else {
        return;
    };
    // only as far as brings it into view, as the nearest edge would
    let (a, b) = (
        at.get_bounding_client_rect(),
        body.get_bounding_client_rect(),
    );
    if a.top() < b.top() {
        body.set_scroll_top(body.scroll_top() - (b.top() - a.top() + 8.0) as i32);
    } else if a.bottom() > b.bottom() {
        body.set_scroll_top(body.scroll_top() + (a.bottom() - b.bottom() + 8.0) as i32);
    }
}
// }}}

// moving {{{
impl Cols {
    fn start_move(self) -> bool {
        self.move_items(self.targets())
    }

    fn move_items(self, items: Vec<Member>) -> bool {
        if items.is_empty() {
            return false;
        }
        let to = self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            let first = *items.first()?;
            let place = d.place_of(first)?;
            let members = d.members_of(place);
            let at = members.iter().position(|m| *m == first)?;
            // after whatever is before it that is not moving
            let before = members[..at]
                .iter()
                .rev()
                .find(|m| !items.contains(m))
                .copied();
            Some((place, before))
        });
        let Some(to) = to else {
            return false;
        };
        self.room.set(self.room_for(&items));
        self.moving.set(Some(Moving { items, to }));
        true
    }

    /// The outline for moving items: as tall as the first is drawn, and naming them
    fn room_for(self, items: &[Member]) -> (f64, String) {
        let selector = |m: &Member| match m {
            Member::Requirement(id) => format!(".reqcol.centre [data-req=\"{id}\"]"),
            Member::Group(id) => format!(".reqcol.centre [data-group=\"{id}\"]"),
        };
        let tall = items
            .first()
            .and_then(|m| document().query_selector(&selector(m)).ok().flatten())
            .map(|e| e.get_bounding_client_rect().height())
            .unwrap_or(28.0)
            .clamp(26.0, 140.0);
        let said = match items {
            [one] => self
                .data
                .with_untracked(|d| {
                    let d = d.as_ref()?;
                    match one {
                        Member::Requirement(id) => d
                            .requirements()
                            .get(id)
                            .map(|r| format!("{}  {}", r.key(), r.statement())),
                        Member::Group(id) => d.groups().get(id).map(|g| g.name().to_string()),
                    }
                })
                .unwrap_or_default(),
            many => format!("{} items", many.len()),
        };
        (tall, said)
    }

    /// Steps where the items would go along the middle column's slots
    fn move_step(self, delta: isize) -> bool {
        let Some(moving) = self.moving.get_untracked() else {
            return false;
        };
        let Some(level) = self.centre.get_untracked() else {
            return false;
        };
        let tree = centre_tree_now(self);
        let slots = rows::slots(&tree, Place { level, group: None }, &moving.items);
        let at = slots.iter().position(|s| *s == moving.to).unwrap_or(0) as isize;
        let to = (at + delta).clamp(0, slots.len() as isize - 1) as usize;
        self.moving.set(Some(Moving {
            to: slots[to],
            ..moving
        }));
        true
    }

    /// Takes the items a level up or down, to the end of it
    fn move_level(self, delta: isize) -> bool {
        let Some(moving) = self.moving.get_untracked() else {
            return false;
        };
        if !self.shift(delta) {
            return false;
        }
        let Some(level) = self.centre.get_untracked() else {
            return false;
        };
        let place = Place { level, group: None };
        let last = self.data.with_untracked(|d| {
            d.as_ref().and_then(|d| {
                d.members_of(place)
                    .iter()
                    .rev()
                    .find(|m| !moving.items.contains(m))
                    .copied()
            })
        });
        self.moving.set(Some(Moving {
            to: (place, last),
            ..moving
        }));
        true
    }

    /// Moves where the items would go to the place in the middle column nearest the pointer
    fn drag_to(self, y: f64) -> bool {
        let Some(moving) = self.moving.get_untracked() else {
            return false;
        };
        let Some(level) = self.centre.get_untracked() else {
            return false;
        };
        let doc = document();
        // over the outline, it stays where it is
        let over = doc
            .query_selector(".reqcol.centre .dropspot")
            .ok()
            .flatten()
            .map(|e| e.get_bounding_client_rect())
            .is_some_and(|r| y >= r.top() && y <= r.bottom());
        if over {
            return true;
        }
        let tree = centre_tree_now(self);
        let slots = rows::slots(&tree, Place { level, group: None }, &moving.items);
        let rect = |selector: String| {
            doc.query_selector(&selector)
                .ok()
                .flatten()
                .map(|e| e.get_bounding_client_rect())
        };
        // each place sits under what it comes after, or at the top of its group
        let nearest = slots
            .iter()
            .filter_map(|slot| {
                let at = match *slot {
                    (Place { group: None, .. }, None) => {
                        rect(".reqcol.centre .reqlist".to_string())?.top()
                    }
                    (Place { group: Some(g), .. }, None) => {
                        rect(format!(".reqcol.centre [data-group=\"{g}\"] > .grouphead"))?.bottom()
                    }
                    (_, Some(Member::Requirement(id))) => {
                        rect(format!(".reqcol.centre [data-req=\"{id}\"]"))?.bottom()
                    }
                    (_, Some(Member::Group(g))) => {
                        rect(format!(".reqcol.centre [data-group=\"{g}\"]"))?.bottom()
                    }
                };
                Some((*slot, (at - y).abs()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(slot, _)| slot);
        if let Some(to) = nearest
            && to != moving.to
        {
            self.moving.set(Some(Moving { to, ..moving }));
        }
        // near the column's top or bottom, it scrolls
        if let Some(body) = doc.query_selector(".reqcol.centre .colbody").ok().flatten() {
            let r = body.get_bounding_client_rect();
            if y < r.top() + 32.0 {
                body.set_scroll_top(body.scroll_top() - 14);
            } else if y > r.bottom() - 32.0 {
                body.set_scroll_top(body.scroll_top() + 14);
            }
        }
        true
    }

    fn finish_move(self) -> bool {
        let Some(moving) = self.moving.get_untracked() else {
            return false;
        };
        self.moving.set(None);
        let (to, after) = moving.to;
        let moved = self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            let unchanged = moving.items.len() == 1 && {
                let place = d.place_of(moving.items[0])?;
                let members = d.members_of(place);
                let at = members.iter().position(|m| *m == moving.items[0])?;
                place == to && (at.checked_sub(1).map(|i| members[i]) == after)
            };
            Some(!unchanged)
        });
        if moved == Some(true) {
            self.send(SpecUpdate::Move {
                items: moving.items,
                to,
                after,
            });
        }
        self.picked.set(BTreeSet::new());
        true
    }
}
// }}}

// linking {{{
impl Cols {
    fn start_linking(self, side: Side) -> bool {
        let delta = if side == Side::Up { -1 } else { 1 };
        if self.targets().is_empty() || self.level_at_untracked(delta).is_none() {
            return false;
        }
        self.filter.set(String::new());
        self.linking.set(Some(side));
        self.link_at.set(None);
        true
    }

    fn link_stops_now(self) -> Vec<Member> {
        let Some(side) = self.linking.get_untracked() else {
            return Vec::new();
        };
        let delta = if side == Side::Up { -1 } else { 1 };
        let Some(level) = self.level_at_untracked(delta) else {
            return Vec::new();
        };
        let collapsed = self.collapsed.get_untracked();
        let typed = self.filter.get_untracked();
        self.data.with_untracked(|d| {
            let Some(d) = d.as_ref() else {
                return Vec::new();
            };
            let keep = (!typed.trim().is_empty()).then(|| {
                let found: Vec<&plinko::requirements::spec::Requirement> = d
                    .requirements()
                    .values()
                    .filter(|r| r.place().level == level)
                    .collect();
                let mut ranked = crate::fuzzy::ranked(&typed, &found, |r| r.key());
                ranked.extend(crate::fuzzy::ranked(&typed, &found, |r| r.statement()));
                ranked
                    .into_iter()
                    .map(|r| (Member::Requirement(r.id()), Tie::Direct))
                    .collect::<BTreeMap<_, _>>()
            });
            link_stops(&rows::tree(d, level, keep.as_ref(), &collapsed), side)
        })
    }

    fn link_step(self, delta: isize) -> bool {
        let stops = self.link_stops_now();
        if stops.is_empty() {
            return false;
        }
        let at = self
            .link_at
            .get_untracked()
            .and_then(|m| stops.iter().position(|s| *s == m));
        let to = match at {
            None => 0,
            Some(i) => (i as isize + delta).clamp(0, stops.len() as isize - 1) as usize,
        };
        self.link_at.set(Some(stops[to]));
        true
    }

    /// Whether every item acted on is linked to `other`, in the column being linked
    pub fn linked(self, side: Side, other: Member) -> Option<bool> {
        let targets = self.targets_tracked();
        self.data.with(|d| {
            let d = d.as_ref()?;
            let each = targets.iter().map(|t| match side {
                Side::Down => match t {
                    Member::Requirement(id) => d
                        .requirements()
                        .get(id)
                        .is_some_and(|r| r.links().contains(&other)),
                    Member::Group(_) => false,
                },
                _ => match other {
                    Member::Requirement(p) => d
                        .requirements()
                        .get(&p)
                        .is_some_and(|r| r.links().contains(t)),
                    Member::Group(_) => false,
                },
            });
            let each: Vec<bool> = each.collect();
            match (each.iter().all(|b| *b), each.iter().any(|b| *b)) {
                (true, _) => Some(true),
                (false, true) => None,
                (false, false) => Some(false),
            }
        })
    }

    fn targets_tracked(self) -> Vec<Member> {
        let picked = self.picked.get();
        if !picked.is_empty() {
            return picked.into_iter().collect();
        }
        self.selected
            .get()
            .or_else(|| self.highlight.get().and_then(Stop::member))
            .into_iter()
            .collect()
    }

    /// Links what is acted on to `other`, or unlinks it if every one of them is linked already
    pub fn toggle_link(self, side: Side, other: Member) {
        let targets = self.targets();
        let Some(all) = self.data.with_untracked(|d| {
            let d = d.as_ref()?;
            Some(match side {
                Side::Down => targets.iter().all(|t| match t {
                    Member::Requirement(id) => d
                        .requirements()
                        .get(id)
                        .is_some_and(|r| r.links().contains(&other)),
                    Member::Group(_) => true,
                }),
                _ => match other {
                    Member::Requirement(p) => d
                        .requirements()
                        .get(&p)
                        .is_some_and(|r| targets.iter().all(|t| r.links().contains(t))),
                    Member::Group(_) => return None,
                },
            })
        }) else {
            return;
        };
        let patches: Vec<RequirementPatch> = self.data.with_untracked(|d| {
            let Some(d) = d.as_ref() else {
                return Vec::new();
            };
            let set = |id: Uuid, links: Vec<Member>| RequirementPatch {
                id,
                links: Some(links),
                ..Default::default()
            };
            match side {
                Side::Down => targets
                    .iter()
                    .filter_map(|t| match t {
                        Member::Requirement(id) => d.requirements().get(id),
                        Member::Group(_) => None,
                    })
                    .map(|r| {
                        let mut links = r.links().to_vec();
                        links.retain(|l| *l != other);
                        if !all {
                            links.push(other);
                        }
                        set(r.id(), links)
                    })
                    .collect(),
                _ => {
                    let Member::Requirement(p) = other else {
                        return Vec::new();
                    };
                    let Some(parent) = d.requirements().get(&p) else {
                        return Vec::new();
                    };
                    let mut links = parent.links().to_vec();
                    links.retain(|l| !targets.contains(l));
                    if !all {
                        links.extend(targets.iter().copied());
                    }
                    vec![set(p, links)]
                }
            }
        });
        for patch in patches {
            self.send(SpecUpdate::Requirement(Crud::Update(patch)));
        }
    }
}
// }}}

// keys {{{
pub static SPEC_KEYS: Table<Cols> = Table {
    name: "The requirements",
    rows: &[
        Binding {
            keys: &["j", "↓"],
            also: &[],
            about: "Highlight the next requirement, or empty space to add to",
            action: Action::Run(|c, _| c.step(1)),
            inherit: false,
        },
        Binding {
            keys: &["k", "↑"],
            also: &[],
            about: "Highlight the one before",
            action: Action::Run(|c, _| c.step(-1)),
            inherit: false,
        },
        Binding {
            keys: &["h", "←"],
            also: &[],
            about: "Move the middle up a level, keeping what is selected",
            action: Action::Run(|c, _| c.shift(-1)),
            inherit: false,
        },
        Binding {
            keys: &["l", "→"],
            also: &[],
            about: "Move the middle down a level",
            action: Action::Run(|c, _| c.shift(1)),
            inherit: false,
        },
        Binding {
            keys: &["enter"],
            also: &[],
            about: "Select what is highlighted, opening its details, or close them; on empty space, add a requirement there",
            action: Action::Run(|c, _| c.choose()),
            inherit: false,
        },
        Binding {
            keys: &["e"],
            also: &[],
            about: "Edit the selected or highlighted requirement, or group",
            action: Action::Run(|c, _| c.edit()),
            inherit: false,
        },
        Binding {
            keys: &["t"],
            also: &[],
            about: "Open the timeline over the page, or close it",
            action: Action::Run(|c, _| c.ui.toggle_timeline()),
            inherit: false,
        },
        Binding {
            keys: &["i"],
            also: &[],
            about: "The spec's history",
            action: Action::Run(|c, _| c.ui.toggle_tab(crate::nav::SpecTab::History)),
            inherit: false,
        },
        Binding {
            keys: &[","],
            also: &[],
            about: "The spec's settings",
            action: Action::Run(|c, _| c.ui.toggle_tab(crate::nav::SpecTab::Settings)),
            inherit: false,
        },
        Binding {
            keys: &["a"],
            also: &[],
            about: "Add: then r a requirement, g a group, in the group of what is highlighted",
            action: Action::Run(|c, _| {
                c.menu.set(Some(Menu::Add));
                true
            }),
            inherit: false,
        },
        Binding {
            keys: &["s"],
            also: &[],
            about: "State: then c complete, d drop, o reopen",
            action: Action::Run(|c, _| {
                let any = !c.targets().is_empty();
                if any {
                    c.menu.set(Some(Menu::State));
                }
                any
            }),
            inherit: false,
        },
        Binding {
            keys: &["m"],
            also: &[],
            about: "Move what is selected or picked: j k along the level, into and out of groups, h l to another level, enter to put it there",
            action: Action::Run(|c, _| c.start_move()),
            inherit: false,
        },
        Binding {
            keys: &["g"],
            also: &[],
            about: "Put what is selected or picked in a group, found by name, on any level",
            action: Action::Run(|c, _| {
                let any = !c.targets().is_empty();
                if any {
                    c.grouping.set(true);
                }
                any
            }),
            inherit: false,
        },
        Binding {
            keys: &["p"],
            also: &[],
            about: "Pick the parents of what is selected, in the column on the left",
            action: Action::Run(|c, _| c.start_linking(Side::Up)),
            inherit: false,
        },
        Binding {
            keys: &["c"],
            also: &[],
            about: "Pick the children of what is selected, in the column on the right",
            action: Action::Run(|c, _| c.start_linking(Side::Down)),
            inherit: false,
        },
        Binding {
            keys: &["v"],
            also: &[],
            about: "Pick a range: start it here, and j k stretch it",
            action: Action::Run(|c, _| c.start_range()),
            inherit: false,
        },
        Binding {
            keys: &[" "],
            also: &[],
            about: "Pick the highlighted item too, or leave it out",
            action: Action::Run(|c, _| c.toggle_pick()),
            inherit: false,
        },
        Binding {
            keys: &["o"],
            also: &[],
            about: "Highlight and select the group around what is highlighted",
            action: Action::Run(|c, _| c.outer()),
            inherit: false,
        },
        Binding {
            keys: &["z"],
            also: &[],
            about: "Collapse the group the highlight is in; with shift, every group",
            action: Action::Run(|c, _| c.collapse(false, true)),
            inherit: false,
        },
        Binding {
            keys: &["x"],
            also: &[],
            about: "Expand the group the highlight is on; with shift, every group",
            action: Action::Run(|c, _| c.collapse(false, false)),
            inherit: false,
        },
        Binding {
            keys: &["/"],
            also: &[],
            about: "Find requirements of the middle level by key or statement",
            action: Action::Run(|c, _| c.search.get_untracked().is_some_and(|s| s.focus().is_ok())),
            inherit: false,
        },
        Binding {
            keys: &["delete"],
            also: &["backspace"],
            about: "Delete what is selected or picked, asking first",
            action: Action::Run(|c, _| {
                let any = !c.targets().is_empty();
                if any {
                    c.deleting.set(true);
                }
                any
            }),
            inherit: false,
        },
        doc(
            &["escape"],
            "Leave what is being done, then let go of what is picked or selected",
        ),
    ],
    parent: None,
    leave: None,
};

pub static ADD_KEYS: Table<Cols> = Table {
    name: "Adding to the requirements",
    rows: &[
        Binding {
            keys: &["r"],
            also: &[],
            about: "A requirement; enter saves it and starts the next",
            action: Action::Run(|c, _| c.start_new(false)),
            inherit: false,
        },
        Binding {
            keys: &["g"],
            also: &[],
            about: "A group",
            action: Action::Run(|c, _| c.start_new(true)),
            inherit: false,
        },
        doc(&["escape"], "Add nothing"),
    ],
    parent: None,
    leave: None,
};

pub static STATE_KEYS: Table<Cols> = Table {
    name: "A requirement's state",
    rows: &[
        Binding {
            keys: &["c"],
            also: &[],
            about: "Complete it, adding what shows it done",
            action: Action::Run(|c, _| c.set_state(State::Completed)),
            inherit: false,
        },
        Binding {
            keys: &["d"],
            also: &[],
            about: "Drop it",
            action: Action::Run(|c, _| c.set_state(State::Dropped)),
            inherit: false,
        },
        Binding {
            keys: &["o"],
            also: &[],
            about: "Open it again",
            action: Action::Run(|c, _| c.set_state(State::Open)),
            inherit: false,
        },
        doc(&["escape"], "Leave it as it is"),
    ],
    parent: None,
    leave: None,
};

pub static MOVE_KEYS: Table<Cols> = Table {
    name: "Moving requirements",
    rows: &[
        Binding {
            keys: &["j", "↓"],
            also: &[],
            about: "Down a place, into and out of groups",
            action: Action::Run(|c, _| c.move_step(1)),
            inherit: false,
        },
        Binding {
            keys: &["k", "↑"],
            also: &[],
            about: "Up a place",
            action: Action::Run(|c, _| c.move_step(-1)),
            inherit: false,
        },
        Binding {
            keys: &["h", "←"],
            also: &[],
            about: "To the level above, which keeps only the links that still point down",
            action: Action::Run(|c, _| c.move_level(-1)),
            inherit: false,
        },
        Binding {
            keys: &["l", "→"],
            also: &[],
            about: "To the level below",
            action: Action::Run(|c, _| c.move_level(1)),
            inherit: false,
        },
        Binding {
            keys: &["enter"],
            also: &["m"],
            about: "Put it there",
            action: Action::Run(|c, _| c.finish_move()),
            inherit: false,
        },
        doc(&["escape"], "Leave it where it was"),
    ],
    parent: None,
    leave: None,
};

pub static LINK_KEYS: Table<Cols> = Table {
    name: "Picking links",
    rows: &[
        Binding {
            keys: &["j", "↓"],
            also: &[],
            about: "The next in the column",
            action: Action::Run(|c, _| c.link_step(1)),
            inherit: false,
        },
        Binding {
            keys: &["k", "↑"],
            also: &[],
            about: "The one before",
            action: Action::Run(|c, _| c.link_step(-1)),
            inherit: false,
        },
        Binding {
            keys: &[" "],
            also: &["enter"],
            about: "Link it, or unlink it",
            action: Action::Run(|c, _| {
                let (Some(side), Some(at)) = (c.linking.get_untracked(), c.link_at.get_untracked())
                else {
                    return false;
                };
                c.toggle_link(side, at);
                true
            }),
            inherit: false,
        },
        Binding {
            keys: &["/"],
            also: &[],
            about: "Find in the column by key or statement",
            action: Action::Run(|c, _| c.search.get_untracked().is_some_and(|s| s.focus().is_ok())),
            inherit: false,
        },
        doc(&["escape"], "Done picking"),
    ],
    parent: None,
    leave: None,
};

pub static PICK_KEYS: Table<Cols> = Table {
    name: "Picking what an event reviews",
    rows: &[
        Binding {
            keys: &["j", "↓"],
            also: &[],
            about: "Highlight the next requirement",
            action: Action::Run(|c, _| c.step(1)),
            inherit: false,
        },
        Binding {
            keys: &["k", "↑"],
            also: &[],
            about: "Highlight the one before",
            action: Action::Run(|c, _| c.step(-1)),
            inherit: false,
        },
        Binding {
            keys: &["h", "←"],
            also: &[],
            about: "Move the middle up a level",
            action: Action::Run(|c, _| c.shift(-1)),
            inherit: false,
        },
        Binding {
            keys: &["l", "→"],
            also: &[],
            about: "Move the middle down a level",
            action: Action::Run(|c, _| c.shift(1)),
            inherit: false,
        },
        Binding {
            keys: &["o"],
            also: &[],
            about: "Highlight the group around what is highlighted",
            action: Action::Run(|c, _| c.outer()),
            inherit: false,
        },
        Binding {
            keys: &["enter"],
            also: &[],
            about: "Pick what is highlighted: a requirement, or a group",
            action: Action::Run(|c, _| c.pick_highlighted()),
            inherit: false,
        },
        Binding {
            keys: &["w"],
            also: &[],
            about: "Pick the whole level in the middle",
            action: Action::Run(|c, _| c.pick_level()),
            inherit: false,
        },
        Binding {
            keys: &["/"],
            also: &[],
            about: "Find requirements of the middle level by key or statement",
            action: Action::Run(|c, _| c.search.get_untracked().is_some_and(|s| s.focus().is_ok())),
            inherit: false,
        },
        doc(&["escape"], "Back to the event, picking nothing"),
    ],
    parent: None,
    leave: None,
};

/// The table in use, by the mode the columns are in
fn table(c: &Cols) -> Option<&'static Table<Cols>> {
    if c.making.get_untracked().is_some()
        || c.deleting.get_untracked()
        || c.grouping.get_untracked()
    {
        return None;
    }
    if c.ui.picking.get_untracked().is_some() {
        return Some(&PICK_KEYS);
    }
    Some(
        match (
            c.menu.get_untracked(),
            c.moving.get_untracked(),
            c.linking.get_untracked(),
        ) {
            (Some(Menu::Add), _, _) => &ADD_KEYS,
            (Some(Menu::State), _, _) => &STATE_KEYS,
            (_, Some(_), _) => &MOVE_KEYS,
            (_, _, Some(_)) => &LINK_KEYS,
            _ => &SPEC_KEYS,
        },
    )
}
// }}}

// Columns {{{
#[component]
pub fn Columns(spec: ShortId, selected: Option<Uuid>) -> impl IntoView {
    let sync = use_sync();
    let c = Cols::new(spec, sync, selected);
    provide_context(c);
    // modes escape leaves, innermost first
    Scope::new(
        Kind::Mode,
        move || c.ui.picking.get().is_some(),
        Callback::new(move |()| c.ui.stop_picking()),
    );
    // letting go of the highlight too shows every level whole
    Scope::new(
        Kind::Mode,
        move || {
            c.ui.picking.get().is_none()
                && (c.picked.with(|p| !p.is_empty())
                    || c.selected.get().is_some()
                    || c.highlight.get().is_some())
        },
        Callback::new(move |()| {
            c.picked.set(BTreeSet::new());
            c.ranging.set(None);
            c.selected.set(None);
            c.highlight.set(None);
        }),
    );
    // as does a press off the items, their cards and editors, and what is over the page, while
    // nothing is being made, moved, linked or picked
    crate::ui::window_listener("pointerdown", move |ev: web_sys::PointerEvent| {
        use wasm_bindgen::JsCast;
        let busy = c.ui.picking.try_get_untracked().flatten().is_some()
            || c.making.try_get_untracked().flatten().is_some()
            || c.moving.try_get_untracked().flatten().is_some()
            || c.linking.try_get_untracked().flatten().is_some();
        if busy || ev.button() != 0 {
            return;
        }
        let on = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| {
                t.closest(
                    "[data-req], [data-group], .emptyslot, .reqcard, .reqeditor, .colhead, \
                     .popover, .picker-backdrop, .backdrop, .modal, .timelinepop, .specbar, \
                     .pickbanner, .modebar",
                )
                .ok()
                .flatten()
                .is_some()
            });
        if !on {
            c.picked.try_set(BTreeSet::new());
            c.ranging.try_set(None);
            c.selected.try_set(None);
            c.highlight.try_set(None);
        }
    });
    Scope::new(
        Kind::Mode,
        move || c.menu.get().is_some(),
        Callback::new(move |()| c.menu.set(None)),
    );
    Scope::new(
        Kind::Mode,
        move || c.moving.get().is_some(),
        Callback::new(move |()| c.moving.set(None)),
    );
    Scope::new(
        Kind::Mode,
        move || c.linking.get().is_some(),
        Callback::new(move |()| {
            c.linking.set(None);
            c.filter.set(String::new());
        }),
    );
    Scope::new(
        Kind::Mode,
        move || c.making.get().is_some(),
        Callback::new(move |()| c.leave()),
    );
    crate::keyscope::listen_page(c, table);
    // shift with z or x does every group, which the tables do not see
    crate::ui::window_capture("keydown", move |ev: web_sys::KeyboardEvent| {
        if !ev.shift_key()
            || ev.ctrl_key()
            || ev.meta_key()
            || ev.alt_key()
            || !crate::keyscope::page_keys()
        {
            return;
        }
        if !table(&c).is_some_and(|t| std::ptr::eq(t, &SPEC_KEYS)) {
            return;
        }
        let done = match ev.key().as_str() {
            "Z" => c.collapse(true, true),
            "X" => c.collapse(true, false),
            _ => false,
        };
        if done {
            ev.prevent_default();
        }
    });
    // the middle follows the levels as they come and go
    Effect::new(move |_| {
        let levels: Vec<Uuid> = c
            .data
            .with(|d| {
                d.as_ref()
                    .map(|d| d.levels().iter().map(|l| l.id()).collect())
            })
            .unwrap_or_default();
        let centre = c.centre.get_untracked();
        if centre.is_none_or(|l| !levels.contains(&l)) {
            c.centre.set(levels.first().copied());
        }
    });
    // what is selected shows in the address, so it can be linked to
    Effect::new(move |_| {
        let item = match c.selected.get() {
            Some(Member::Requirement(id)) => Some(id),
            _ => None,
        };
        let route = crate::nav::Route::Spec(spec, crate::nav::SpecTab::Requirements, item);
        let now = web_sys::window()
            .and_then(|w| w.location().hash().ok())
            .unwrap_or_default();
        if now != route.path() {
            crate::nav::replace(route);
        }
    });
    let centre = centre_tree(c);
    // a search lets go of a highlight it hides; a step down puts it on the first found
    Effect::new(move |_| {
        let stops = rows::stops(&centre.get());
        if c.filter.with_untracked(|f| f.trim().is_empty()) {
            return;
        }
        let shown = c
            .highlight
            .get_untracked()
            .is_some_and(|h| stops.contains(&h));
        if !shown {
            c.highlight.set(None);
        }
    });
    let focus = focus(c);
    let ties = ties(c, focus, centre);
    let levels = Memo::new(move |_| {
        c.data
            .with(|d| {
                d.as_ref()
                    .map(|d| d.levels().iter().map(|l| l.id()).collect::<Vec<_>>())
            })
            .unwrap_or_default()
    });
    let strip = NodeRef::<leptos::html::Div>::new();
    strip_follows(c, strip, levels);
    listen_drag(c);
    let empty = Memo::new(move |_| {
        c.data
            .with(|d| d.as_ref().is_none_or(|d| d.levels().is_empty()))
    });
    view! {
        <Show when=move || !empty.get() fallback=move || view! {
            <div class="empty">
                <p class="title">"No levels yet"</p>
                <p>"A spec's requirements are in levels, from the top down, as Customer > System > Subsystem. Add them in the settings."</p>
                <a href=crate::nav::Route::Spec(spec, crate::nav::SpecTab::Settings, None).path()>"Open the settings"</a>
            </div>
        }>
            <PickBanner />
            {move || {
                let (icon, said) = match c.making.get()? {
                    Making::Requirement(_) => (IconKind::Pencil, "Editing the requirement"),
                    Making::Group(_) => (IconKind::Pencil, "Editing the group"),
                    Making::NewRequirement { .. } => (IconKind::Plus, "Writing a requirement"),
                    Making::NewGroup { .. } => (IconKind::AddGroup, "Making a group"),
                };
                Some(view! {
                    <div class="modestack" aria-live="polite">
                        <div class="mode fadein" style="--i:0" title=said aria-label=said>
                            <Icon kind=icon size=40 />
                        </div>
                    </div>
                })
            }}

            <div
                class="reqcols"
                node_ref=strip
                class:dragging=move || c.dragging.get()
                class:picking=move || c.ui.picking.get().is_some()
                class:linkingup=move || c.linking.get() == Some(Side::Up)
                class:linkingdown=move || c.linking.get() == Some(Side::Down)
                on:scroll=move |_| strip_scrolled(c, strip, false)
                on:scrollend=move |_| strip_scrolled(c, strip, true)
            >
                // room either side, so the first and last levels can come to the middle
                <div class="reqpad"></div>
                <For each=move || levels.get() key=|id| *id let:level>
                    {
                        let side = Memo::new(move |_| {
                            let at = c.data.with(|d| {
                                let d = d.as_ref()?;
                                Some(d.depth(level)? as isize - d.depth(c.centre.get()?)? as isize)
                            });
                            Side::of(at.unwrap_or(isize::MAX / 2))
                        });
                        let own = side_tree(c, level, side, ties, focus);
                        let nodes = Memo::new(move |_| match side.get() {
                            Side::Centre => centre.get(),
                            _ => own.get(),
                        });
                        view! {
                            {move || {
                                let side = side.get();
                                view! { <Column side=side level=level nodes=nodes ties=ties /> }
                            }}
                        }
                    }
                </For>
                <div class="reqpad"></div>
            </div>
            <ModeBar />
            <Show when=move || c.deleting.get()>
                <DeleteWindow />
            </Show>
            <Show when=move || c.grouping.get()>
                <GroupWindow />
            </Show>
            {move || c.completing.get().map(|id| view! {
                <crate::spec::complete::CompleteWindow requirement=id on_close=Callback::new(move |()| c.completing.set(None)) />
            })}
        </Show>
    }
}
// }}}

// the strip {{{
thread_local! {
    /// A scroll the page started, to a level, which the strip lets settle without acting on
    static GOING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When the strip last scrolled, to tell when it has stopped
    static SCROLLED: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Where the strip's scroll puts `level`'s column in its middle, and how far apart columns stand
fn strip_home(el: &web_sys::HtmlElement, level: Uuid) -> Option<(f64, f64)> {
    use wasm_bindgen::JsCast;
    let col = el
        .query_selector(&format!(":scope > .reqcol[data-level=\"{level}\"]"))
        .ok()??
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    let home = f64::from(col.offset_left())
        - (f64::from(el.client_width()) - f64::from(col.offset_width())) / 2.0;
    let at = |selector: &str| {
        el.query_selector(selector)
            .ok()
            .flatten()?
            .dyn_into::<web_sys::HtmlElement>()
            .ok()
            .map(|e| f64::from(e.offset_left()))
    };
    // from the room at the start to the first column
    let gap = at(":scope > .reqpad + .reqcol")? - at(":scope > .reqpad")?;
    Some((home, gap))
}

/// Scrolls the strip, smoothly or at once, marking the scroll as the page's own
fn strip_to(el: &web_sys::HtmlElement, to: f64, smooth: bool) {
    if (to - f64::from(el.scroll_left())).abs() < 2.0 {
        return;
    }
    let behaviour = if smooth { "smooth" } else { "auto" };
    let _ = web_sys::HtmlElement::style(el).set_property("scroll-behavior", behaviour);
    GOING.with(|g| g.set(true));
    el.set_scroll_left(to.round() as i32);
}

/// Brings the middle level's column to the middle of the strip as the middle changes: at once
/// the first time, then smoothly
fn strip_follows(c: Cols, strip: NodeRef<leptos::html::Div>, levels: Memo<Vec<Uuid>>) {
    Effect::new(move |drawn: Option<bool>| {
        levels.track();
        let Some(centre) = c.centre.get() else {
            return drawn.unwrap_or(false);
        };
        let Some(el) = strip.get() else {
            return false;
        };
        let smooth = drawn.unwrap_or(false);
        // after the columns are laid out
        request_animation_frame(move || {
            if let Some((home, _)) = strip_home(&el, centre) {
                strip_to(&el, home, smooth);
            }
        });
        true
    });
}

/// Once the strip comes to rest after being scrolled, it goes on to the next level the way it
/// was going, once past a little way, or else back; and that level becomes the middle. A scroll
/// the page made itself is let be.
fn strip_scrolled(c: Cols, strip: NodeRef<leptos::html::Div>, ended: bool) {
    let now = js_sys::Date::now();
    SCROLLED.with(|s| s.set(now));
    let ends = web_sys::window().is_some_and(|w| {
        js_sys::Reflect::has(&w, &wasm_bindgen::JsValue::from_str("onscrollend")).unwrap_or(false)
    });
    if !ended {
        // a pause stands for the end of scrolling where the browser sends none, and, waiting
        // longer, where it sends none for some scrolls
        let wait = if ends { 600 } else { 220 };
        set_timeout(
            move || {
                if SCROLLED.with(|s| s.get()) == now {
                    strip_scrolled(c, strip, true);
                }
            },
            std::time::Duration::from_millis(wait),
        );
        return;
    }
    if GOING.with(|g| g.replace(false)) {
        return;
    }
    let Some(el) = strip.get_untracked() else {
        return;
    };
    let Some(centre) = c.centre.get_untracked() else {
        return;
    };
    let Some((home, gap)) = strip_home(&el, centre) else {
        return;
    };
    let gone = f64::from(el.scroll_left()) - home;
    let delta = match gap > 0.0 && gone.abs() > gap / 6.0 {
        true => (gone.signum() * (gone.abs() / gap + 0.5 - 1.0 / 6.0).round().max(1.0)) as isize,
        false => 0,
    };
    // no further than the last level that way
    let mut delta = delta;
    while delta != 0 && c.level_at_untracked(delta).is_none() {
        delta -= delta.signum();
    }
    let moved = delta != 0
        && match c.moving.get_untracked() {
            Some(_) => c.move_level(delta),
            None => c.shift(delta),
        };
    // past the end, or not far enough: back where it was
    if !moved {
        strip_to(&el, home, true);
    }
}
// }}}

// Column {{{
#[component]
fn Column(
    side: Side,
    level: Uuid,
    nodes: Memo<Vec<Node>>,
    ties: Memo<BTreeMap<Member, Tie>>,
) -> impl IntoView {
    let c = expect_context::<Cols>();
    let delta = side.delta();
    let id = level;
    let level = Memo::new(move |_| Some(id));
    let name = move || {
        let level = level.get()?;
        c.data
            .with(|d| d.as_ref()?.level(level).map(|l| l.name().to_string()))
    };
    let count = move || {
        let level = level.get()?;
        // only requirements count, not the empty space to add to
        let shown = rows::stops(&nodes.get())
            .into_iter()
            .filter(|s| matches!(s, Stop::Requirement(_)))
            .count();
        let all = c.data.with(|d| {
            d.as_ref().map(|d| {
                d.requirements()
                    .values()
                    .filter(|r| r.place().level == level)
                    .count()
            })
        })?;
        Some(format!("{shown} of {all}"))
    };
    let class = match side {
        Side::Up => "reqcol up",
        Side::Centre => "reqcol centre",
        Side::Down => "reqcol down",
        Side::Far(_) => "reqcol far",
    };
    let searching = move || match side {
        Side::Centre => c.linking.get().is_none(),
        other => c.linking.get() == Some(other),
    };
    let settings = RwSignal::new(None::<Uuid>);
    view! {
        <section class=class data-level=id.to_string() class:linking=move || side != Side::Centre && c.linking.get() == Some(side)>
            {move || settings.get().map(|id| view! {
                <crate::spec::settings::LevelWindow spec=c.spec id=id on_close=Callback::new(move |()| settings.set(None)) />
            })}
            <header
                class="colhead"
                on:click=move |_| {
                    if side != Side::Centre && c.moving.get_untracked().is_none() {
                        c.shift(delta);
                    }
                }
            >
                <Show when=move || level.get().is_some()>
                    <button
                        type="button"
                        class="plain cog"
                        title="The level's settings"
                        aria-label="The level's settings"
                        on:click=move |ev| {
                            ev.stop_propagation();
                            settings.set(level.get_untracked());
                        }
                    >
                        <Icon kind=IconKind::Settings size=15 />
                    </button>
                </Show>
                <strong>{move || name().unwrap_or_default()}</strong>
                <span class="small">{count}</span>
                {(side == Side::Up).then(|| view! { <KeyBadge key="h" of=&SPEC_KEYS /> })}
                {(side == Side::Down).then(|| view! { <KeyBadge key="l" of=&SPEC_KEYS /> })}
            </header>
            <Show when=searching>
                <div class="colsearch">
                    <KeyBadge key="/" of=&SPEC_KEYS />
                    <input
                        type="text"
                        class="search"
                        node_ref=c.search
                        placeholder=move || if c.linking.get().is_some() { "Find to link…" } else { "Find in this level…" }
                        prop:value=move || c.filter.get()
                        on:input=move |ev| c.filter.set(event_target_value(&ev))
                        on:keydown=move |ev| match ev.key().as_str() {
                            "ArrowDown" | "Enter" => {
                                ev.prevent_default();
                                crate::ui::let_go_of_focus();
                                match c.linking.get_untracked() {
                                    Some(_) => { c.link_step(1); }
                                    None => { c.step(1); }
                                }
                            }
                            _ => {}
                        }
                    />
                </div>
            </Show>
            <div class="colbody">
                {move || {
                    let nodes = nodes.get();
                    let depth = rows::depth(&nodes);
                    let gutters = std::rc::Rc::new(rows::gutters(depth));
                    let pad = gutters.first().copied().unwrap_or(0.0) + 6.0;
                    let Some(level) = level.get() else {
                        return ().into_any();
                    };
                    // the groups change only with the tree, so the hues are read without tracking
                    let hues = std::rc::Rc::new(
                        c.data.with_untracked(|d| d.as_ref().map(|d| rows::hues(d, level)).unwrap_or_default()),
                    );
                    if nodes.is_empty() && side != Side::Centre {
                        let hint = match side {
                            Side::Up => "Nothing here links down to it",
                            _ => "It links down to nothing here",
                        };
                        return view! { <p class="colhint">{hint}</p> }.into_any();
                    }
                    view! {
                        <div class="reqlist" style=format!("padding-left:{pad}px;padding-right:{pad}px")>
                            // the top of the level, before its first item
                            <MoveMarker place=Place { level, group: None } after=None side=side />
                            {view_nodes(nodes, Place { level, group: None }, side, 0, gutters, hues, ties)}
                            {(side == Side::Centre).then(|| view! { <Removed level=level /> })}
                        </div>
                    }
                    .into_any()
                }}
            </div>
        </section>
    }
}

/// What was removed from a level since what it is compared with, struck through
#[component]
fn Removed(level: Uuid) -> impl IntoView {
    let c = expect_context::<Cols>();
    let gone = Memo::new(move |_| {
        c.diff.with(|d| {
            d.removed
                .iter()
                .filter(|(l, ..)| *l == level)
                .map(|(_, key, text)| (key.clone(), text.clone()))
                .collect::<Vec<_>>()
        })
    });
    view! {
        <Show when=move || gone.with(|g| !g.is_empty())>
            <div class="removedlist">
                <p class="small">"Removed"</p>
                {move || gone.get().into_iter().map(|(key, text)| view! {
                    <div class="reqline removed"><span class="reqkey">{key}</span><span class="reqstatement">{text}</span></div>
                }).collect_view()}
            </div>
        </Show>
    }
}

/// The items of a place, groups drawn round theirs
fn view_nodes(
    nodes: Vec<Node>,
    place: Place,
    side: Side,
    depth: usize,
    gutters: std::rc::Rc<Vec<f64>>,
    hues: std::rc::Rc<std::collections::HashMap<Uuid, u32>>,
    ties: Memo<BTreeMap<Member, Tie>>,
) -> AnyView {
    let c = expect_context::<Cols>();
    nodes
        .into_iter()
        .map(|node| match node {
            Node::Requirement(id) => view! { <RequirementRow id=id side=side ties=ties /> }.into_any(),
            Node::Draft => view! { <Editor /> }.into_any(),
            Node::Empty(at) => {
                let here = Stop::Empty(at);
                view! {
                    <div
                        class="emptyslot"
                        class:at=move || side == Side::Centre && c.highlight.get() == Some(here)
                        on:click=move |_| {
                            if side == Side::Centre {
                                c.highlight.set(Some(here));
                            }
                        }
                        on:dblclick=move |_| {
                            if side == Side::Centre {
                                c.highlight.set(Some(here));
                                c.start_new(false);
                            }
                        }
                    >
                        {move || match side == Side::Centre && c.highlight.get() == Some(here) {
                            true => "Empty: enter or a, r to add a requirement here",
                            false => "Empty",
                        }}
                    </div>
                }
                .into_any()
            }
            Node::Group {
                id,
                collapsed,
                children,
            } => {
                let hue = hues.get(&id).copied().unwrap_or(210);
                let margin = gutters.get(depth).copied().unwrap_or(4.0);
                let inside = Place {
                    level: place.level,
                    group: Some(id),
                };
                let name = move || {
                    c.data
                        .with(|d| d.as_ref()?.groups().get(&id).map(|g| g.name().to_string()))
                        .unwrap_or_default()
                };
                let count = rows::stops(&children).len();
                let member = Member::Group(id);
                let tie = move || ties.with(|t| t.get(&member).copied());
                let shown = view_nodes(children, inside, side, depth + 1, gutters.clone(), hues.clone(), ties);
                view! {
                    <div
                        class="reqgroup"
                        data-group=id.to_string()
                        class:at=move || side == Side::Centre && c.highlight.get() == Some(Stop::Group(id))
                        class:selected=move || c.selected.get() == Some(member)
                        class:picked=move || c.picked.with(|p| p.contains(&member))
                        class:direct=move || side != Side::Centre && tie() == Some(Tie::Direct)
                        class:moving=move || c.moving.with(|m| m.as_ref().is_some_and(|m| m.items.contains(&member)))
                        class:added=move || c.diff.with(|d| d.of(member) == Some(&Mark::Added))
                        class:changed=move || c.diff.with(|d| matches!(d.of(member), Some(Mark::Changed(_))))
                        style=format!(
                            "--hue:{hue};margin-left:-{margin}px;margin-right:-{margin}px;padding-left:{p}px;padding-right:{p}px",
                            p = margin - 1.0,
                        )
                    >
                        <div
                            class="grouphead"
                            on:click=move |ev| {
                                ev.stop_propagation();
                                match side {
                                    Side::Centre if c.ui.picking.get_untracked().is_some() => {
                                        c.pick_member(member);
                                    }
                                    Side::Centre => {
                                        c.highlight.set(Some(Stop::Group(id)));
                                        c.selected.set(Some(member));
                                    }
                                    other => {
                                        if c.linking.get_untracked() == Some(other) {
                                            c.toggle_link(other, member);
                                        }
                                    }
                                }
                            }
                        >
                            <button
                                type="button"
                                class="plain fold"
                                title=if collapsed { "Expand" } else { "Collapse" }
                                on:click=move |ev| {
                                    ev.stop_propagation();
                                    c.collapsed.update(|s| {
                                        if !s.remove(&id) {
                                            s.insert(id);
                                        }
                                    });
                                }
                            >{if collapsed { "▸" } else { "▾" }}</button>
                            {(side == Side::Centre).then(|| view! { <Grab member=member /> })}
                            <span class="groupname">{name}</span>
                            {collapsed.then(|| view! { <span class="small">{format!("{count} inside")}</span> })}
                            {(side == Side::Down).then(|| view! { <LinkTick side=side other=member /> })}
                        </div>
                        <Show when=move || side == Side::Centre && c.selected.get() == Some(member) && c.ui.picking.get().is_none()>
                            <crate::spec::card::GroupCard id=id />
                        </Show>
                        {(!collapsed).then(|| view! { <MoveMarker place=inside after=None side=side /> })}
                        {(!collapsed).then_some(shown)}
                    </div>
                    <MoveMarker place=place after=Some(member) side=side />
                }
                .into_any()
            }
        })
        .collect_view()
        .into_any()
}

/// Where moving items would go, when it is here: an outline of the room they take, naming them
/// while they are moved by the keys
#[component]
fn MoveMarker(place: Place, after: Option<Member>, side: Side) -> impl IntoView {
    let c = expect_context::<Cols>();
    let here = move || {
        side == Side::Centre
            && c.moving
                .with(|m| m.as_ref().is_some_and(|m| m.to == (place, after)))
    };
    view! {
        <Show when=here>
            <div class="dropspot" style=move || format!("height:{}px", c.room.with(|r| r.0))>
                {move || (!c.dragging.get()).then(|| c.room.with(|r| r.1.clone()))}
            </div>
        </Show>
    }
}

/// A handle that moves its item, or what is picked with it, as it is dragged
#[component]
fn Grab(member: Member) -> impl IntoView {
    use wasm_bindgen::JsCast;
    let c = expect_context::<Cols>();
    let shown = move || {
        c.making.get().is_none() && c.ui.picking.get().is_none() && c.linking.get().is_none()
    };
    view! {
        <Show when=shown>
            <span
                class="grab"
                title="Drag to move it; or m, then j k and enter"
                on:click=|ev| ev.stop_propagation()
                on:pointerdown=move |ev: web_sys::PointerEvent| {
                    if ev.button() != 0 {
                        return;
                    }
                    ev.prevent_default();
                    ev.stop_propagation();
                    let items: Vec<Member> = match c.picked.with_untracked(|p| p.contains(&member)) {
                        true => c.picked.get_untracked().into_iter().collect(),
                        false => {
                            c.picked.set(BTreeSet::new());
                            vec![member]
                        }
                    };
                    let item = ev
                        .target()
                        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                        .and_then(|t| t.closest(".reqrow, .reqgroup").ok().flatten())
                        .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok());
                    c.highlight.set(Some(Stop::of(member)));
                    let n = items.len();
                    if c.move_items(items) {
                        c.dragging.set(true);
                        if let Some(item) = item {
                            ghost::lift(&item, f64::from(ev.client_x()), f64::from(ev.client_y()), n);
                        }
                    }
                }
            >"⠿"</span>
        </Show>
    }
}

/// What is dragged, drawn under the pointer as it goes
mod ghost {
    use std::cell::RefCell;
    use wasm_bindgen::JsCast;

    thread_local! {
        /// The copy, and where in it the pointer took hold
        static HELD: RefCell<Option<(web_sys::HtmlElement, f64, f64)>> = const { RefCell::new(None) };
    }

    /// A copy of `item`, held where the pointer took it, with how many go with it
    pub fn lift(item: &web_sys::HtmlElement, x: f64, y: f64, n: usize) {
        drop_it();
        let doc = leptos::prelude::document();
        let r = item.get_bounding_client_rect();
        let Some(copy) = item
            .clone_node_with_deep(true)
            .ok()
            .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            return;
        };
        // in a column of its own, so it is drawn as the middle column draws it
        let Ok(holder) = doc.create_element("div") else {
            return;
        };
        let Ok(holder) = holder.dyn_into::<web_sys::HtmlElement>() else {
            return;
        };
        holder.set_class_name("reqcol centre dragghost");
        let tall = r.height().min(160.0);
        let _ = holder.set_attribute(
            "style",
            &format!(
                "left:{}px;top:{}px;width:{}px;max-height:{tall}px",
                r.left(),
                r.top(),
                r.width()
            ),
        );
        if n > 1 {
            let _ = holder.set_attribute("data-count", &n.to_string());
        }
        let _ = holder.append_child(&copy);
        if let Some(body) = doc.body() {
            let _ = body.append_child(&holder);
        }
        HELD.with(|h| *h.borrow_mut() = Some((holder, x - r.left(), y - r.top())));
    }

    pub fn follow(x: f64, y: f64) {
        HELD.with(|h| {
            if let Some((holder, dx, dy)) = h.borrow().as_ref() {
                let style = holder.style();
                let _ = style.set_property("left", &format!("{}px", x - dx));
                let _ = style.set_property("top", &format!("{}px", y - dy));
            }
        });
    }

    pub fn drop_it() {
        HELD.with(|h| {
            if let Some((holder, ..)) = h.borrow_mut().take() {
                holder.remove();
            }
        });
    }
}

/// The pointer, while something is dragged: the copy follows it, the place follows the copy, and
/// letting go puts it there
fn listen_drag(c: Cols) {
    crate::ui::window_listener("pointermove", move |ev: web_sys::PointerEvent| {
        if c.dragging.get_untracked() {
            ghost::follow(f64::from(ev.client_x()), f64::from(ev.client_y()));
            c.drag_to(f64::from(ev.client_y()));
        }
    });
    crate::ui::window_listener("pointerup", move |_: web_sys::PointerEvent| {
        if c.dragging.get_untracked() {
            c.dragging.set(false);
            ghost::drop_it();
            c.finish_move();
        }
    });
    crate::ui::window_listener("pointercancel", move |_: web_sys::PointerEvent| {
        if c.dragging.get_untracked() {
            c.dragging.set(false);
            ghost::drop_it();
            c.moving.set(None);
        }
    });
    // escape lets go of the move, and the copy with it
    Effect::new(move |_| {
        if c.moving.get().is_none() && c.dragging.get_untracked() {
            c.dragging.set(false);
            ghost::drop_it();
        }
    });
    on_cleanup(ghost::drop_it);
}

// RequirementRow {{{
#[component]
fn RequirementRow(id: Uuid, side: Side, ties: Memo<BTreeMap<Member, Tie>>) -> impl IntoView {
    let c = expect_context::<Cols>();
    let member = Member::Requirement(id);
    let stop = Stop::Requirement(id);
    let read = move |f: &dyn Fn(&Spec, &plinko::requirements::spec::Requirement) -> String| {
        c.data
            .with(|d| {
                let d = d.as_ref()?;
                Some(f(d, d.requirements().get(&id)?))
            })
            .unwrap_or_default()
    };
    let key = move || read(&|_, r| r.key().to_string());
    let statement = move || read(&|_, r| r.statement().to_string());
    let state = Memo::new(move |_| {
        c.data
            .with(|d| d.as_ref()?.requirements().get(&id).map(|r| r.state()))
            .unwrap_or_default()
    });
    let counts = Memo::new(move |_| {
        c.data
            .with(|d| {
                let d = d.as_ref()?;
                let r = d.requirements().get(&id)?;
                Some((d.parents_of(member).len(), r.links().len()))
            })
            .unwrap_or_default()
    });
    let tie = move || ties.with(|t| t.get(&member).copied());
    let at = move || side == Side::Centre && c.highlight.get() == Some(stop);
    let selected = move || c.selected.get() == Some(member);
    let editing = move || c.making.get() == Some(Making::Requirement(id));
    let off_centre = move || {
        // in the middle, something selected on another level dims what is not connected to it
        side == Side::Centre
            && c.selected.get().is_some_and(|s| {
                s != member
                    && c.data.with(|d| d.as_ref().and_then(|d| d.level_of(s))) != c.centre.get()
            })
            && tie().is_none()
    };
    let link_at = move || side != Side::Centre && c.link_at.get() == Some(member);
    view! {
        <div
            class="reqrow"
            class:at=at
            class:selected=selected
            class:picked=move || c.picked.with(|p| p.contains(&member))
            class:dim=off_centre
            class:direct=move || side != Side::Centre && tie() == Some(Tie::Direct)
            class:through=move || side != Side::Centre && tie() == Some(Tie::Through)
            class:tied=move || side == Side::Centre && tie().is_some()
            class:linkat=link_at
            class:moving=move || c.moving.with(|m| m.as_ref().is_some_and(|m| m.items.contains(&member)))
            class:done=move || state.get() == State::Completed
            class:dropped=move || state.get() == State::Dropped
            class:added=move || c.diff.with(|d| d.of(member) == Some(&Mark::Added))
            class:changed=move || c.diff.with(|d| matches!(d.of(member), Some(Mark::Changed(_))))
            class:faint=move || c.diff.with(|d| d.of(member).is_none() && d.faint.contains(&member))
            data-req=id.to_string()
            on:click=move |ev| {
                if editing() {
                    return;
                }
                if side == Side::Centre && c.ui.picking.get_untracked().is_some() {
                    c.highlight.set(Some(stop));
                    c.pick_member(member);
                    return;
                }
                match side {
                    Side::Centre => {
                        if ev.shift_key() || ev.ctrl_key() || ev.meta_key() {
                            c.highlight.set(Some(stop));
                            c.toggle_pick();
                            return;
                        }
                        // a first click highlights it and a second opens its card, which is
                        // all a double click does: editing is the pencil's or e's
                        let again = c.highlight.get_untracked() == Some(stop);
                        c.highlight.set(Some(stop));
                        if again {
                            c.choose();
                        }
                    }
                    other => match c.linking.get_untracked() == Some(other) {
                        true => c.toggle_link(other, member),
                        // a click on one connected takes the middle to its level, it selected
                        false => {
                            c.shift(other.delta());
                            c.highlight.set(Some(stop));
                            c.selected.set(Some(member));
                        }
                    },
                }
            }
        >
            <Show when=move || !editing() fallback=move || view! { <Editor /> }>
                <div class="reqline">
                    {(side == Side::Centre).then(|| view! { <Grab member=member /> })}
                    {(side != Side::Centre).then(|| view! { <LinkTick side=side other=member /> })}
                    <span class="statedot" title=move || match state.get() {
                        State::Open => "Open",
                        State::Completed => "Completed",
                        State::Dropped => "Dropped",
                    }></span>
                    <span class="reqkey">{key}</span>
                    <span class="reqstatement" class:diffed=move || c.diff.with(|d| matches!(d.of(member), Some(Mark::Changed(f)) if f.contains(&"statement")))>{statement}</span>
                    <span class="reqcounts" title="Parents; and children satisfied, of all it links down to">
                        {move || {
                            let (up, _) = counts.get();
                            let (done, all) = c.satisfaction.with(|s| s.get(&id).map(|s| s.below)).unwrap_or_default();
                            format!("↑{up} ↓{done}/{all}")
                        }}
                    </span>
                    <span class="satisfied" class:on=move || c.satisfaction.with(|s| s.get(&id).is_some_and(|s| s.satisfied)) title="Satisfied by its rule">"✓"</span>
                    {move || {
                        // baselined: whether it differs from the baseline, and whether that is locked
                        let frozen = c.data.with(|d| {
                            let d = d.as_ref()?;
                            let base = d.baselined(id)?;
                            let now = d.requirements().get(&id)?;
                            let changed = base.statement() != now.statement() || base.document() != now.document();
                            Some((changed, d.locks_member(Member::Requirement(id))))
                        });
                        frozen.map(|(changed, locked)| view! {
                            <span class="frozen" class:changed=changed title=match (changed, locked) {
                                (false, true) => "Baselined, and locked: it changes through an event of the timeline",
                                (false, false) => "Baselined",
                                (true, _) => "Changed since its baseline",
                            }>"❄"</span>
                        })
                    }}
                </div>
            </Show>
            <Show when=move || side == Side::Centre && selected() && c.ui.picking.get().is_none()>
                <crate::spec::card::Details id=id />
            </Show>
        </div>
        <MoveMarker place=c.data.with_untracked(|d| d.as_ref().and_then(|d| d.place_of(member))).unwrap_or(Place { level: Uuid::nil(), group: None }) after=Some(member) side=side />
    }
}

/// Whether what is acted on links to this, while its column's links are being picked
#[component]
fn LinkTick(side: Side, other: Member) -> impl IntoView {
    let c = expect_context::<Cols>();
    view! {
        <Show when=move || c.linking.get() == Some(side)>
            {move || {
                let linked = c.linked(side, other);
                view! {
                    <span class="linktick" class:on=linked == Some(true) class:some=linked.is_none()>
                        {match linked {
                            Some(true) => "✓",
                            None => "–",
                            Some(false) => "",
                        }}
                    </span>
                }
            }}
        </Show>
    }
}
// }}}

// Editor {{{
/// Writing a requirement or a group: in place of what it changes, or where it will go
#[component]
fn Editor() -> impl IntoView {
    let c = expect_context::<Cols>();
    let group = move || {
        matches!(
            c.making.get(),
            Some(Making::Group(_) | Making::NewGroup { .. })
        )
    };
    let new = move || {
        matches!(
            c.making.get(),
            Some(Making::NewRequirement { .. } | Making::NewGroup { .. })
        )
    };
    // a requirement being changed has its card below, with its document, data and tick
    let carded = move || matches!(c.making.get(), Some(Making::Requirement(_)));
    // it has the keys from the moment it is drawn, so nothing typed goes to the page's keys
    let statement = NodeRef::<leptos::html::Textarea>::new();
    crate::ui::focus_when_drawn(statement);
    view! {
        <div class="reqeditor" on:click=|ev| ev.stop_propagation()>
            <textarea
                class="statement"
                node_ref=statement
                rows="2"
                placeholder=move || if group() { "The group's name" } else { "The requirement: the system shall…" }
                prop:value=move || c.text.with(|t| t.statement.clone())
                on:input=move |ev| {
                    let value = event_target_value(&ev);
                    c.text.update(|t| t.statement = value);
                }
                on:keydown=move |ev| {
                    if ev.key() == "Enter" && !ev.shift_key() {
                        ev.prevent_default();
                        c.save(new() && !group());
                    }
                }
            ></textarea>
            <Show when=move || !group() && !carded()>
                <crate::spec::markdown::DocumentEditor
                    value=Signal::derive(move || c.text.with(|t| t.document.clone()))
                    on_change=Callback::new(move |v: String| c.text.update(|t| t.document = v))
                />
            </Show>
            <Show when=move || c.asking.get()>
                <div class="asking">
                    "This has changed. "
                    <button type="button" class="primary" on:click=move |_| c.save(false)>"Save"</button>
                    <button type="button" class="danger" on:click=move |_| { c.asking.set(true); c.leave(); }>"Discard"</button>
                    <button type="button" on:click=move |_| c.asking.set(false)>"Keep Editing"</button>
                </div>
            </Show>
            <div class="editbar" class:hidden=carded>
                <span class="small">
                    {move || if new() && !group() {
                        "Enter saves and starts the next; shift+enter for a new line; escape leaves"
                    } else {
                        "Enter saves; escape leaves"
                    }}
                </span>
                <button type="button" on:click=move |_| { c.asking.set(true); c.leave(); }>"Cancel"</button>
                <button type="button" class="primary" on:click=move |_| c.save(false)>"Save"</button>
            </div>
        </div>
    }
}
// }}}

// PickBanner {{{
/// What the board is picking for an event's review set, and the ways out
#[component]
fn PickBanner() -> impl IntoView {
    let c = expect_context::<Cols>();
    let level = move || {
        let level = c.centre.get()?;
        c.data
            .with(|d| d.as_ref()?.level(level).map(|l| l.name().to_string()))
    };
    let event = move || {
        c.ui.draft.with(|d| {
            d.as_ref().map(|d| match d.name.trim() {
                "" => "the new event".to_string(),
                name => name.to_string(),
            })
        })
    };
    view! {
        {move || c.ui.picking.get().map(|kind| {
            let said = match kind {
                PickFor::Satisfied => "Pick what to check is satisfied: a requirement or a group, with a click or enter",
                PickFor::Baseline => "Pick what to baseline: a group, with a click or enter, or a requirement for its group",
            };
            view! {
                <div class="pickbanner">
                    <div class="picksaid">
                        <strong>{move || format!("For {}", event().unwrap_or_default())}</strong>
                        <span class="small">{said}</span>
                    </div>
                    <button type="button" on:click=move |_| { c.pick_level(); }>
                        {move || format!("The Whole of {}", level().unwrap_or_default())}
                        <KeyBadge key="w" of=&PICK_KEYS />
                    </button>
                    <button type="button" class="plain" on:click=move |_| c.ui.stop_picking()>
                        "Back"
                        <KeyBadge key="escape" of=&PICK_KEYS />
                    </button>
                </div>
            }
        })}
    }
}
// }}}

// ModeBar {{{
/// What the columns are in the middle of, and its keys
#[component]
fn ModeBar() -> impl IntoView {
    let c = expect_context::<Cols>();
    let said = move || -> Option<String> {
        if let Some(menu) = c.menu.get() {
            return Some(match menu {
                Menu::Add => "Add: r a requirement, g a group".to_string(),
                Menu::State => "State: c complete, d drop, o open again".to_string(),
            });
        }
        if c.moving.get().is_some() {
            return Some(
                "Moving: j k along the level, h l to another level, enter to put it there, escape to leave it"
                    .to_string(),
            );
        }
        if let Some(side) = c.linking.get() {
            let which = if side == Side::Up {
                "parents, on the left"
            } else {
                "children, on the right"
            };
            return Some(format!(
                "Picking {which}: j k to move, space or a click to link or unlink, / to find, escape when done"
            ));
        }
        let picked = c.picked.with(BTreeSet::len);
        if picked > 0 {
            return Some(format!(
                "{picked} picked: m moves them, g puts them in a group, c p link them, s sets their state, delete deletes them"
            ));
        }
        None
    };
    view! {
        <Show when=move || said().is_some()>
            <div class="modebar">{said}</div>
        </Show>
    }
}
// }}}

// DeleteWindow {{{
#[component]
fn DeleteWindow() -> impl IntoView {
    let c = expect_context::<Cols>();
    let targets = c.targets();
    let what = c.data.with_untracked(|d| {
        let d = d.as_ref()?;
        let links: usize = targets
            .iter()
            .map(|t| {
                let down = match t {
                    Member::Requirement(id) => {
                        d.requirements().get(id).map_or(0, |r| r.links().len())
                    }
                    Member::Group(_) => 0,
                };
                down + d.links_up(*t).len()
            })
            .sum();
        let names: Vec<String> = targets
            .iter()
            .filter_map(|t| match t {
                Member::Requirement(id) => d.requirements().get(id).map(|r| r.key().to_string()),
                Member::Group(id) => d.groups().get(id).map(|g| g.name().to_string()),
            })
            .collect();
        Some((names.join(", "), links))
    });
    let (names, links) = what.unwrap_or_default();
    let close = Callback::new(move |()| c.deleting.set(false));
    let delete = Callback::new(move |()| {
        c.deleting.set(false);
        for target in &targets {
            match target {
                Member::Requirement(id) => c.send(SpecUpdate::Requirement(Crud::Remove(*id))),
                Member::Group(id) => c.send(SpecUpdate::Group(Crud::Remove(*id))),
            }
        }
        c.picked.set(BTreeSet::new());
        c.selected.set(None);
    });
    let what = match links {
        0 => names,
        1 => format!("{names}, and the link to it"),
        n => format!("{names}, and the {n} links to them"),
    };
    view! {
        <crate::ui::ConfirmDelete what=what on_delete=delete on_keep=close />
    }
}
// }}}

// GroupWindow {{{
/// Puts what is acted on in a group found by name, on any level, or at the top of its level
#[component]
fn GroupWindow() -> impl IntoView {
    let c = expect_context::<Cols>();
    let targets = c.targets();
    let choices = c.data.with_untracked(|d| {
        let Some(d) = d.as_ref() else {
            return Vec::new();
        };
        let mut found: Vec<(usize, String, Place)> = d
            .groups()
            .values()
            .filter(|g| !targets.contains(&Member::Group(g.id())))
            .map(|g| {
                let level = d
                    .level(g.place().level)
                    .map(|l| l.name().to_string())
                    .unwrap_or_default();
                let depth = d.depth(g.place().level).unwrap_or(0);
                (
                    depth,
                    format!("{} ({level})", g.name()),
                    Place {
                        level: g.place().level,
                        group: Some(g.id()),
                    },
                )
            })
            .collect();
        found.extend(d.levels().iter().enumerate().map(|(i, l)| {
            (
                i,
                format!("No group, at the top of {}", l.name()),
                Place {
                    level: l.id(),
                    group: None,
                },
            )
        }));
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        found
            .into_iter()
            .map(|(_, label, place)| (label, place))
            .collect()
    });
    let found = crate::searchlist::SearchList::new(move |typed| {
        crate::fuzzy::ranked(typed, &choices, |c| &c.0)
    });
    let input = NodeRef::<leptos::html::Input>::new();
    crate::ui::focus_when_drawn(input);
    let close = Callback::new(move |()| c.grouping.set(false));
    let put = move |place: Place| {
        c.grouping.set(false);
        let last = c
            .data
            .with_untracked(|d| d.as_ref().and_then(|d| d.members_of(place).last().copied()));
        c.send(SpecUpdate::Move {
            items: targets_now(c),
            to: place,
            after: last,
        });
        c.picked.set(BTreeSet::new());
    };
    view! {
        <crate::ui::Modal title="Put in a group" on_close=close>
            <input
                type="text"
                class="search"
                node_ref=input
                placeholder="Groups on every level…"
                prop:value=move || found.typed.get()
                on:input=move |ev| found.input(&ev)
                on:keydown=move |ev| { found.key(&ev, |(_, place)| put(place)); }
            />
            <ul class="results" node_ref=found.list>
                <For each=move || found.shown.get().into_iter().enumerate() key=|(i, (label, _))| (*i, label.clone()) children=move |(i, (label, place))| view! {
                    <li>
                        <button type="button" class="plain" class:at=move || found.is_at(i) on:click=move |_| put(place) on:pointerenter=move |_| found.at.set(i)>
                            {label}
                        </button>
                    </li>
                } />
            </ul>
        </crate::ui::Modal>
    }
}

fn targets_now(c: Cols) -> Vec<Member> {
    c.targets()
}
// }}}
