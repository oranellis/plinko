// modules {{{
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::planner::items::{dependency::PlanNode, parent::Parent};
// }}}

/// What every item of a plan has: which it is, the group it is in, and what it waits for
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemCore {
    pub id: Uuid,
    pub parent: Parent,
    pub dependencies: Vec<PlanNode>,
}

impl ItemCore {
    /// One that waits for nothing yet
    pub fn new(id: Uuid, parent: Parent) -> Self {
        Self {
            id,
            parent,
            dependencies: Vec::new(),
        }
    }
}

/// An item's accessors for its core, in its own `impl`
macro_rules! core_accessors {
    () => {
        pub fn id(&self) -> &uuid::Uuid {
            &self.core.id
        }

        pub fn parent(&self) -> $crate::planner::items::parent::Parent {
            self.core.parent
        }

        pub fn dependencies(&self) -> &Vec<$crate::planner::items::dependency::PlanNode> {
            &self.core.dependencies
        }
    };
}
pub(crate) use core_accessors;
