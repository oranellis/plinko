// modules{{{
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::{
    common::error::{PlinkoError, PlinkoResult},
    helpers::functions::check_id_match,
    traits::{entity::Entity, identified::Identified, patch::Patchable},
};
// }}}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DataBlocks {
    blocks: HashMap<Uuid, DataBlock>,
}

// impl DataBlocks {{{
impl DataBlocks {
    pub fn blocks(&self) -> &HashMap<Uuid, DataBlock> {
        &self.blocks
    }
}
// }}}

// DataBlocks supporting types {{{
/// Read through `NewDataBlock`, so rows saved without ids get theirs
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "NewDataBlock")]
pub struct DataBlock {
    id: Uuid,
    title: String,
    content: BlockContent,
}

// impl DataBlock {{{
impl DataBlock {
    pub fn id(&self) -> &Uuid {
        &self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn content(&self) -> &BlockContent {
        &self.content
    }

    fn apply_row_update(&mut self, update: RowUpdate) -> PlinkoResult<()> {
        match (&mut self.content, update) {
            (
                BlockContent::TodoList(items),
                RowUpdate::Add {
                    after,
                    row: Row::Todo(item),
                },
            ) => add(items, item, after),
            (
                BlockContent::Links(links),
                RowUpdate::Add {
                    after,
                    row: Row::Link(link),
                },
            ) => add(links, link, after),
            (BlockContent::TodoList(items), RowUpdate::Update(RowPatch::Todo(patch))) => {
                if let Some(item) = items.iter_mut().find(|i| i.id == patch.id) {
                    crate::traits::patch::take!(item, patch; text, done);
                }
                Ok(())
            }
            (BlockContent::Links(links), RowUpdate::Update(RowPatch::Link(patch))) => {
                if let Some(link) = links.iter_mut().find(|l| l.id == patch.id) {
                    crate::traits::patch::take!(link, patch; name, url);
                }
                Ok(())
            }
            (BlockContent::TodoList(items), RowUpdate::Remove(id)) => {
                items.retain(|i| i.id != id);
                Ok(())
            }
            (BlockContent::Links(links), RowUpdate::Remove(id)) => {
                links.retain(|l| l.id != id);
                Ok(())
            }
            (BlockContent::TodoList(items), RowUpdate::Move { id, after }) => {
                shift(items, id, after);
                Ok(())
            }
            (BlockContent::Links(links), RowUpdate::Move { id, after }) => {
                shift(links, id, after);
                Ok(())
            }
            _ => Err("the row is not of this kind of block".into()),
        }
    }
}

impl From<NewDataBlock> for DataBlock {
    fn from(new: NewDataBlock) -> Self {
        let mut content = new.content;
        content.name_rows(new.id);
        Self {
            id: new.id,
            title: new.title,
            content,
        }
    }
}

impl Patchable<DataBlockPatch> for DataBlock {
    fn apply_patch(&mut self, patch: DataBlockPatch) -> PlinkoResult<()> {
        check_id_match(self.id, patch.id)?;
        crate::traits::patch::take!(self, patch; title, content);
        self.content.name_rows(self.id);
        match patch.row {
            Some(update) => self.apply_row_update(update),
            None => Ok(()),
        }
    }
}

impl Entity<DataBlocks> for DataBlock {
    type New = NewDataBlock;
    type Patch = DataBlockPatch;

    fn entities(blocks: &DataBlocks) -> &HashMap<Uuid, Self> {
        &blocks.blocks
    }
    fn entities_mut(blocks: &mut DataBlocks) -> &mut HashMap<Uuid, Self> {
        &mut blocks.blocks
    }

    fn validate(blocks: &DataBlocks, id: Uuid) -> PlinkoResult<()> {
        let Some(block) = blocks.blocks.get(&id) else {
            return Ok(());
        };
        let ids = block.content.row_ids();
        let distinct: HashSet<&Uuid> = ids.iter().collect();
        match distinct.len() == ids.len() {
            true => Ok(()),
            false => Err("two rows of a block have the same id".into()),
        }
    }
}
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BlockContent {
    TodoList(Vec<TodoItem>),
    Links(Vec<Link>),
    Budget(Budget),
}

// impl BlockContent {{{
impl BlockContent {
    fn row_ids(&self) -> Vec<Uuid> {
        match self {
            BlockContent::TodoList(items) => items.iter().map(|i| i.id).collect(),
            BlockContent::Links(links) => links.iter().map(|l| l.id).collect(),
            BlockContent::Budget(_) => Vec::new(),
        }
    }

    /// Rows saved before rows had ids, or sent whole without them, are named by their block and
    /// place, so every replay of a log names them alike
    fn name_rows(&mut self, block: Uuid) {
        let ids: Vec<&mut Uuid> = match self {
            BlockContent::TodoList(items) => items.iter_mut().map(|i| &mut i.id).collect(),
            BlockContent::Links(links) => links.iter_mut().map(|l| &mut l.id).collect(),
            BlockContent::Budget(_) => return,
        };
        for (at, id) in ids.into_iter().enumerate() {
            if id.is_nil() {
                *id = Uuid::new_v5(&block, &(at as u64).to_be_bytes());
            }
        }
    }
}
// }}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TodoItem {
    #[serde(default)]
    pub id: Uuid,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    #[serde(default)]
    pub id: Uuid,
    pub name: String,
    pub url: String,
}

/// Minor units (like cents) of a single currency
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    pub planned: i64,
    pub actual: i64,
    pub currency: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NewDataBlock {
    pub id: Uuid,
    pub title: String,
    pub content: BlockContent,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct DataBlockPatch {
    pub id: Uuid,
    pub title: Option<String>,
    /// Replaces every row, so lists are changed a row at a time with `row`
    pub content: Option<BlockContent>,
    #[serde(default)]
    pub row: Option<RowUpdate>,
}

// impl DataBlockPatch {{{
impl DataBlockPatch {
    /// Replaces whatever id a client sent with a row it adds
    pub fn assign_row_id(&mut self) {
        match &mut self.row {
            Some(RowUpdate::Add {
                row: Row::Todo(item),
                ..
            }) => item.set_id(Uuid::new_v4()),
            Some(RowUpdate::Add {
                row: Row::Link(link),
                ..
            }) => link.set_id(Uuid::new_v4()),
            _ => {}
        }
    }
}
// }}}

/// A row that is gone by the time one of these comes is left alone without an error
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RowUpdate {
    /// After the row `after`, first for none and last if it is gone
    Add {
        after: Option<Uuid>,
        row: Row,
    },
    Update(RowPatch),
    Remove(Uuid),
    /// As for `Add`
    Move {
        id: Uuid,
        after: Option<Uuid>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Row {
    Todo(TodoItem),
    Link(Link),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RowPatch {
    Todo(TodoPatch),
    Link(LinkPatch),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TodoPatch {
    pub id: Uuid,
    pub text: Option<String>,
    pub done: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkPatch {
    pub id: Uuid,
    pub name: Option<String>,
    pub url: Option<String>,
}
// }}}

// rows {{{
fn place<T: Identified>(rows: &mut Vec<T>, row: T, after: Option<Uuid>) {
    let at = match after {
        None => 0,
        Some(after) => rows
            .iter()
            .position(|r| r.id() == after)
            .map_or(rows.len(), |at| at + 1),
    };
    rows.insert(at, row);
}

fn add<T: Identified>(rows: &mut Vec<T>, row: T, after: Option<Uuid>) -> PlinkoResult<()> {
    if rows.iter().any(|r| r.id() == row.id()) {
        return Err(PlinkoError::ItemExists(row.id()));
    }
    place(rows, row, after);
    Ok(())
}

fn shift<T: Identified>(rows: &mut Vec<T>, id: Uuid, after: Option<Uuid>) {
    if after == Some(id) {
        return;
    }
    let Some(at) = rows.iter().position(|r| r.id() == id) else {
        return;
    };
    let row = rows.remove(at);
    place(rows, row, after);
}
// }}}
