//! A requirement's blocks of data: links to the web, a Markdown document, a list of people with
//! what each is to it, and work in plans. Its information has a list of them, and what shows it
//! complete has another.

// modules {{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::common::{
    error::{PlinkoError, PlinkoResult},
    short_id::ShortId,
};
// }}}

// constants {{{
pub const MAX_BLOCKS: usize = 50;
pub const MAX_ENTRIES: usize = 200;
pub const MAX_BLOCK_NAME: usize = 200;
pub const MAX_URL: usize = 2000;
pub const MAX_LABEL: usize = 400;
// }}}

/// A block of data, named
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Block {
    pub id: Uuid,
    pub name: String,
    pub kind: BlockKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlockKind {
    Links(Vec<WebLink>),
    /// Markdown
    Document(String),
    People(Vec<Person>),
    Work(Vec<Work>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WebLink {
    pub label: String,
    pub url: String,
}

/// Someone and what they are to the requirement, as its RACI letter
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Person {
    /// `None` is a placeholder, as someone who no longer sees the spec becomes
    pub who: Option<Uuid>,
    pub descriptor: String,
}

/// An item of a plan
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Work {
    pub plan: ShortId,
    pub node: Uuid,
}

// impl BlockKind {{{
impl BlockKind {
    /// What it is called where one is added
    pub fn name(&self) -> &'static str {
        match self {
            BlockKind::Links(_) => "Links",
            BlockKind::Document(_) => "Document",
            BlockKind::People(_) => "People",
            BlockKind::Work(_) => "Plan Work",
        }
    }

    fn len(&self) -> usize {
        match self {
            BlockKind::Links(l) => l.len(),
            BlockKind::Document(_) => 0,
            BlockKind::People(p) => p.len(),
            BlockKind::Work(w) => w.len(),
        }
    }
}
// }}}

// checks {{{
/// Whether a list of blocks is in bounds, and each block's id its own
pub fn check(blocks: &[Block], max_document: usize) -> PlinkoResult<()> {
    if blocks.len() > MAX_BLOCKS {
        return Err(PlinkoError::Generic(format!(
            "a requirement has at most {MAX_BLOCKS} blocks"
        )));
    }
    let mut ids = std::collections::HashSet::new();
    for block in blocks {
        if !ids.insert(block.id) {
            return Err(PlinkoError::ItemExists(block.id));
        }
        if block.name.chars().count() > MAX_BLOCK_NAME {
            return Err(PlinkoError::Generic(format!(
                "a block's name is at most {MAX_BLOCK_NAME} characters"
            )));
        }
        if block.kind.len() > MAX_ENTRIES {
            return Err(PlinkoError::Generic(format!(
                "a block has at most {MAX_ENTRIES} entries"
            )));
        }
        match &block.kind {
            BlockKind::Document(text) if text.chars().count() > max_document => {
                return Err(PlinkoError::Generic(format!(
                    "a document is at most {max_document} characters"
                )));
            }
            BlockKind::Links(links) => {
                for link in links {
                    let url = link.url.trim();
                    let web = url.starts_with("https://") || url.starts_with("http://");
                    if !web || url.chars().count() > MAX_URL {
                        return Err("a link is to a web address".into());
                    }
                    if link.label.chars().count() > MAX_LABEL {
                        return Err(PlinkoError::Generic(format!(
                            "a link's label is at most {MAX_LABEL} characters"
                        )));
                    }
                }
            }
            BlockKind::People(people) => {
                for person in people {
                    if person.descriptor.chars().count()
                        > crate::requirements::update::MAX_DESCRIPTOR
                    {
                        return Err("a descriptor is too long".into());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
// }}}

/// The people in blocks
pub fn people(blocks: &[Block]) -> impl Iterator<Item = Uuid> + '_ {
    blocks.iter().flat_map(|b| match &b.kind {
        BlockKind::People(people) => people.iter().filter_map(|p| p.who).collect(),
        _ => Vec::new(),
    })
}

/// The work in blocks
pub fn work(blocks: &[Block]) -> impl Iterator<Item = Work> + '_ {
    blocks.iter().flat_map(|b| match &b.kind {
        BlockKind::Work(work) => work.clone(),
        _ => Vec::new(),
    })
}
