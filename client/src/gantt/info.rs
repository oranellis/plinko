//! The note shown by an item that misses the date it is held to.

// modules {{{
use plinko::{
    common::dates::NodeEnd, planner::items::dependency::PlanNode,
    scheduler::state::PlanVolatileState,
};

use crate::{format, forms, gantt::arrange::Mark};
// }}}

// violation {{{
pub fn violation(state: Option<&PlanVolatileState>, mark: Mark) -> Vec<String> {
    let Some(v) = state.and_then(|s| s.constraint_violations.get(&mark)) else {
        return Vec::new();
    };
    let (kind, date) = forms::constraint_parts(v.constraint);
    let day = match (mark, v.end) {
        (PlanNode::Milestone(_), _) => "date",
        (_, NodeEnd::Start) => "start date",
        (_, NodeEnd::End) => "end date",
    };
    let title = match kind {
        "fixed" => format!("Fixed {day} violated"),
        "latest" => format!("Latest {day} exceeded"),
        _ => format!("Earliest {day} not met"),
    };
    let required = date.map(format::iso).unwrap_or_default();
    let mut lines = vec![
        title,
        format!("Required: {required}"),
        format!("Scheduled: {}", format::iso(v.scheduled)),
    ];
    if let Some(earliest) = v.earliest.filter(|_| v.avoidable() == 0) {
        let earliest = format::iso(earliest);
        lines.push(format!("Cannot be met: the work before it ends {earliest}"));
    }
    lines
}
// }}}
