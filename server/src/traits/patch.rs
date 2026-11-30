// modules{{{
use crate::common::error::PlinkoResult;
// }}}

pub trait Patchable<P> {
    fn apply_patch(&mut self, patch: P) -> PlinkoResult<()>;
}

/// Each named field the patch has replaces the item's own, through `how` when given:
/// `take!(self, patch; name, parent, dependencies => PlanNode::merged)`
macro_rules! take {
    ($item:expr, $patch:expr; $($field:ident $(=> $how:expr)?),+ $(,)?) => {
        $(
            if let Some(value) = $patch.$field {
                $item.$field = $crate::traits::patch::take!(@how value $(, $how)?);
            }
        )+
    };
    (@how $value:ident) => {
        $value
    };
    (@how $value:ident, $how:expr) => {
        $how($value)
    };
}
pub(crate) use take;
