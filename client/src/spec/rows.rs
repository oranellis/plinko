//! What a column of a spec shows: a level's items as a tree, where the highlight stops in it, and
//! what is connected to an item through the links up and down.

// modules {{{
use std::collections::{BTreeMap, HashMap, HashSet};

use plinko::requirements::spec::{Member, Place, Spec};
use uuid::Uuid;
// }}}

/// An item of a column as it is drawn
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    Requirement(Uuid),
    Group {
        id: Uuid,
        collapsed: bool,
        children: Vec<Node>,
    },
    /// Space in a group, or at the top of a level, with no requirement in it, so something can be
    /// made there
    Empty(Place),
    /// Something being made, where it will go
    Draft,
    /// The end of a level with something in it, to add after everything
    End(Place),
}

/// Where the highlight can be
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    Requirement(Uuid),
    /// A group's head, open or collapsed
    Group(Uuid),
    Empty(Place),
    /// After everything in a level
    End(Place),
}

// impl Stop {{{
impl Stop {
    pub fn member(self) -> Option<Member> {
        match self {
            Stop::Requirement(id) => Some(Member::Requirement(id)),
            Stop::Group(id) => Some(Member::Group(id)),
            Stop::Empty(_) | Stop::End(_) => None,
        }
    }

    pub fn of(member: Member) -> Self {
        match member {
            Member::Requirement(id) => Stop::Requirement(id),
            Member::Group(id) => Stop::Group(id),
        }
    }
}
// }}}

/// How an item is connected to the one looked at
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tie {
    /// Linked to it, or to a group it is in
    Direct,
    /// Through an item on another level
    Through,
}

// tree {{{
/// The items of a level, with only the requirements in `keep` (and the groups with any of them in)
/// when given, and the groups in `collapsed` shut
pub fn tree(
    spec: &Spec,
    level: Uuid,
    keep: Option<&BTreeMap<Member, Tie>>,
    collapsed: &HashSet<Uuid>,
) -> Vec<Node> {
    let place = Place { level, group: None };
    let mut nodes = branch(spec, place, keep, collapsed, 0);
    let any_requirement = spec
        .members_of(place)
        .iter()
        .any(|m| matches!(m, Member::Requirement(_)));
    if keep.is_none() && !any_requirement {
        nodes.push(Node::Empty(place));
    } else if keep.is_none() {
        nodes.push(Node::End(place));
    }
    nodes
}

fn branch(
    spec: &Spec,
    place: Place,
    keep: Option<&BTreeMap<Member, Tie>>,
    collapsed: &HashSet<Uuid>,
    depth: usize,
) -> Vec<Node> {
    // a group inside itself is a broken spec, which this does not loop over
    if depth > 64 {
        return Vec::new();
    }
    let mut nodes = Vec::new();
    for member in spec.members_of(place) {
        match *member {
            Member::Requirement(id) => {
                if keep.is_none_or(|k| k.contains_key(member)) {
                    nodes.push(Node::Requirement(id));
                }
            }
            Member::Group(id) => {
                let inside = Place {
                    level: place.level,
                    group: Some(id),
                };
                let mut children = branch(spec, inside, keep, collapsed, depth + 1);
                let has_requirement = spec
                    .members_of(inside)
                    .iter()
                    .any(|m| matches!(m, Member::Requirement(_)));
                if keep.is_none() && !has_requirement {
                    children.push(Node::Empty(inside));
                }
                let kept = keep.is_none_or(|k| k.contains_key(member)) || !children.is_empty();
                if kept {
                    nodes.push(Node::Group {
                        id,
                        collapsed: collapsed.contains(&id),
                        children,
                    });
                }
            }
        }
    }
    nodes
}

/// The tree with the draft of something new in `place`, after `after` or first; in place of the
/// empty space there, if any
pub fn with_draft(nodes: Vec<Node>, level: Uuid, place: Place, after: Option<Member>) -> Vec<Node> {
    insert_draft(nodes, Place { level, group: None }, place, after)
}

fn insert_draft(nodes: Vec<Node>, here: Place, place: Place, after: Option<Member>) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len() + 1);
    let mut placed = false;
    if here == place && after.is_none() {
        out.push(Node::Draft);
        placed = true;
    }
    for node in nodes {
        let node = match node {
            Node::Group {
                id,
                collapsed,
                children,
            } => {
                let inside = Place {
                    level: here.level,
                    group: Some(id),
                };
                Node::Group {
                    id,
                    collapsed: collapsed && place != inside,
                    children: insert_draft(children, inside, place, after),
                }
            }
            Node::Empty(at) if at == place => continue,
            other => other,
        };
        let member = match &node {
            Node::Requirement(id) => Some(Member::Requirement(*id)),
            Node::Group { id, .. } => Some(Member::Group(*id)),
            _ => None,
        };
        out.push(node);
        if here == place && !placed && member.is_some() && member == after {
            out.push(Node::Draft);
            placed = true;
        }
    }
    if here == place && !placed {
        out.push(Node::Draft);
    }
    out
}

/// Where something can be moved to in a level, in the order shown: in each place, before
/// everything and after each item, going into each open group. What is moving, and anything in
/// it, is left out.
pub fn slots(nodes: &[Node], here: Place, moving: &[Member]) -> Vec<(Place, Option<Member>)> {
    let mut found = vec![(here, None)];
    for node in nodes {
        let member = match node {
            Node::Requirement(id) => Member::Requirement(*id),
            Node::Group {
                id,
                collapsed,
                children,
            } => {
                let member = Member::Group(*id);
                if !*collapsed && !moving.contains(&member) {
                    let inside = Place {
                        level: here.level,
                        group: Some(*id),
                    };
                    found.extend(slots(children, inside, moving));
                }
                member
            }
            _ => continue,
        };
        if !moving.contains(&member) {
            found.push((here, Some(member)));
        }
    }
    found
}

/// Where the highlight stops, in order: each requirement, each empty space, each group's head
/// and then what is open in it, and the end of the level
pub fn stops(nodes: &[Node]) -> Vec<Stop> {
    let mut found = Vec::new();
    for node in nodes {
        match node {
            Node::Requirement(id) => found.push(Stop::Requirement(*id)),
            Node::Empty(place) => found.push(Stop::Empty(*place)),
            Node::End(place) => found.push(Stop::End(*place)),
            Node::Group {
                id,
                collapsed,
                children,
            } => {
                found.push(Stop::Group(*id));
                if !collapsed {
                    found.extend(stops(children));
                }
            }
            Node::Draft => {}
        }
    }
    found
}

/// How many groups deep the tree goes
pub fn depth(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            Node::Group { children, .. } => 1 + depth(children),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}
// }}}

// connections {{{
/// Everything connected to `focus` through the links: what it links down to, through every level
/// below, and what links down to it, through every level above. Linking to a group links to all
/// that is in it.
pub fn connected(spec: &Spec, focus: &[Member]) -> BTreeMap<Member, Tie> {
    let mut found: BTreeMap<Member, Tie> = BTreeMap::new();
    let note = |member: Member, tie: Tie, found: &mut BTreeMap<Member, Tie>| -> bool {
        match found.get(&member) {
            Some(had) if *had <= tie => false,
            _ => {
                found.insert(member, tie);
                true
            }
        }
    };
    let starts: Vec<Member> = focus
        .iter()
        .flat_map(|m| match m {
            Member::Group(g) => spec
                .requirements_in(*g)
                .into_iter()
                .map(Member::Requirement)
                .chain([*m])
                .collect::<Vec<_>>(),
            other => vec![*other],
        })
        .collect();
    // down
    let mut pending: Vec<(Member, Tie)> = starts.iter().map(|m| (*m, Tie::Direct)).collect();
    let mut seen = HashSet::new();
    while let Some((member, tie)) = pending.pop() {
        if !seen.insert((member, tie)) {
            continue;
        }
        let Member::Requirement(id) = member else {
            continue;
        };
        let links = spec.requirements().get(&id).map(|r| r.links().to_vec());
        let next = if starts.contains(&member) {
            tie
        } else {
            Tie::Through
        };
        for link in links.unwrap_or_default() {
            let reached = linked_items(spec, link);
            for item in reached {
                if note(item, next, &mut found) {
                    pending.push((item, next));
                }
            }
        }
    }
    // up
    let mut pending: Vec<(Member, Tie)> = starts.iter().map(|m| (*m, Tie::Direct)).collect();
    let mut seen = HashSet::new();
    while let Some((member, tie)) = pending.pop() {
        if !seen.insert((member, tie)) {
            continue;
        }
        let next = if starts.contains(&member) {
            tie
        } else {
            Tie::Through
        };
        for parent in spec.parents_of(member) {
            let parent = Member::Requirement(parent);
            if note(parent, next, &mut found) {
                pending.push((parent, next));
            }
        }
    }
    for start in &starts {
        found.remove(start);
    }
    found
}

/// What a link reaches: the requirement, or the group and everything in it
fn linked_items(spec: &Spec, link: Member) -> Vec<Member> {
    match link {
        Member::Requirement(_) => vec![link],
        Member::Group(group) => {
            let mut items = vec![link];
            items.extend(
                spec.requirements_in(group)
                    .into_iter()
                    .map(Member::Requirement),
            );
            items
        }
    }
}
// }}}

// colours {{{
/// How far apart two hues are, round the wheel
fn apart(a: u32, b: u32) -> u32 {
    let d = a.abs_diff(b);
    d.min(360 - d)
}

/// The hue of each group of a level, kept apart from the hues of the groups before it
pub fn hues(spec: &Spec, level: Uuid) -> HashMap<Uuid, u32> {
    fn walk(spec: &Spec, place: Place, found: &mut Vec<Uuid>, depth: usize) {
        if depth > 64 {
            return;
        }
        for member in spec.members_of(place) {
            if let Member::Group(id) = *member {
                found.push(id);
                let inside = Place {
                    level: place.level,
                    group: Some(id),
                };
                walk(spec, inside, found, depth + 1);
            }
        }
    }
    let mut ids = Vec::new();
    walk(spec, Place { level, group: None }, &mut ids, 0);
    let hues = spread(&ids);
    ids.into_iter().zip(hues).collect()
}

/// Hues for groups in order. Each starts from its id, and is turned by the golden angle until it
/// stands well apart from those before it, or, with too many groups for that, goes where it
/// stands furthest from them.
fn spread(ids: &[Uuid]) -> Vec<u32> {
    let mut used: Vec<u32> = Vec::with_capacity(ids.len());
    for id in ids {
        let start = (id.as_u128() % 360) as u32;
        let nearest = |hue: u32| used.iter().map(|u| apart(hue, *u)).min().unwrap_or(180);
        let tries = (0..9).map(|n| (start + n * 137) % 360);
        let hue = tries
            .clone()
            .find(|h| nearest(*h) >= 45)
            .or_else(|| tries.max_by_key(|h| nearest(*h)))
            .unwrap_or(start);
        used.push(hue);
    }
    used
}

/// How far each border of nested groups stands out from the items, from the outermost in: the
/// innermost is furthest from the next, and each further out a little nearer
pub fn gutters(depth: usize) -> Vec<f64> {
    let gap = |from_inside: usize| (10.0 - 2.0 * from_inside as f64).max(3.0);
    (0..depth)
        .map(|d| (d..depth).map(|k| gap(depth - 1 - k)).sum())
        .collect()
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_border_further_out_stands_out_further_by_a_narrower_gap() {
        let g = gutters(3);
        assert_eq!(g.len(), 3);
        assert!(g[0] > g[1] && g[1] > g[2] && g[2] > 0.0);
        assert!(g[0] - g[1] < g[1] - g[2]);
        assert!(gutters(0).is_empty());
    }

    #[test]
    fn a_few_groups_take_hues_well_apart_even_when_their_ids_agree() {
        for n in 0..200u128 {
            // ids that all start at the same hue
            let ids: Vec<Uuid> = (0..5)
                .map(|k| Uuid::from_u128(n * 360 * 7 + k * 360 + 11))
                .collect();
            let hues = spread(&ids);
            for (i, a) in hues.iter().enumerate() {
                for b in &hues[..i] {
                    assert!(apart(*a, *b) >= 45, "{n}: {hues:?}");
                }
            }
        }
        assert_eq!(spread(&[Uuid::from_u128(400)]), vec![40]);
    }
}
// }}}
