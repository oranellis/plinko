//! What a change moved in the schedule, in words: a line for each date that differs between the
//! schedule before it and after, plan ends, targets and milestones first, then what newly breaks
//! a constraint or could not be placed, then everything else.

// modules {{{
use std::collections::HashMap;

use chrono::NaiveDate;
use uuid::Uuid;

use super::tools::node_name;
use crate::{
    common::{
        dates::{NodeEnd, TimeConstraint},
        short_id::ShortId,
    },
    multitenancy::tenant::Tenant,
    planner::{items::dependency::PlanNode, plan::Plan},
    scheduler::state::{PlanVolatileState, TenantVolatileState, UnscheduledReason},
};
// }}}

/// The most lines it gives, the rest counted
const MOST_LINES: usize = 60;

/// Each line in the order an agent should read them
#[derive(Default)]
struct Lines {
    ends: Vec<String>,
    milestones: Vec<String>,
    problems: Vec<String>,
    rest: Vec<String>,
}

/// What moved from `old` to `new`, naming items from the tenant after the change, or before it
/// for what it removed. Both schedules hold only what the reader sees.
pub fn moved(
    before: &Tenant,
    after: &Tenant,
    old: &TenantVolatileState,
    new: &TenantVolatileState,
) -> Vec<String> {
    let mut lines = Lines::default();
    let empty = PlanVolatileState::default();
    let mut plans: Vec<(&ShortId, &PlanVolatileState)> = new.plans.iter().collect();
    plans.sort_by_key(|(id, _)| plan_of(after, before, **id).map(Plan::name));
    for (id, now) in plans {
        let Some(plan) = plan_of(after, before, *id) else {
            continue;
        };
        let was = old.plans.get(id).unwrap_or(&empty);
        if was != now {
            plan_moved(plan, was, now, &mut lines);
        }
    }
    let mut all: Vec<String> = [lines.ends, lines.milestones, lines.problems, lines.rest]
        .into_iter()
        .flatten()
        .collect();
    if all.len() > MOST_LINES {
        let more = all.len() - MOST_LINES;
        all.truncate(MOST_LINES);
        all.push(format!("... and {more} more"));
    }
    all
}

fn plan_of<'a>(after: &'a Tenant, before: &'a Tenant, id: ShortId) -> Option<&'a Plan> {
    after.plans().get(&id).or_else(|| before.plans().get(&id))
}

fn plan_moved(plan: &Plan, was: &PlanVolatileState, now: &PlanVolatileState, lines: &mut Lines) {
    let name = plan.name();
    if let Some(line) = change(&format!("plan {name} ends"), was.end(), now.end()) {
        lines.ends.push(line);
    }
    let mut targets: Vec<_> = now.targets.iter().collect();
    targets.sort_by_key(|(id, _)| **id);
    for (id, forecast) in targets {
        let before = was.targets.get(id).map(|t| t.forecast);
        let target = plan.targets().get(id).map(|t| node_name(plan, t.node()));
        let target = target.unwrap_or_else(|| id.to_string());
        let what = format!("{name}: target {target} forecast");
        if let Some(line) = change(&what, before, Some(forecast.forecast)) {
            lines.ends.push(line);
        }
    }
    let item = |node: PlanNode| format!("{name}: {} {}", kind(node), node_name(plan, node));
    for (id, now_at) in sorted(plan, &now.milestones, PlanNode::Milestone) {
        let at = |s: Option<&crate::planner::items::milestone::VolatileState>| s.map(|s| s.date);
        let was_at = at(was.milestones.get(id));
        let what = item(PlanNode::Milestone(*id));
        if let Some(line) = change(&what, was_at, at(Some(now_at))) {
            lines.milestones.push(line);
        }
    }
    let mut problems: Vec<_> = now.constraint_violations.iter().collect();
    problems.sort_by_key(|(node, _)| node_name(plan, **node));
    for (node, broken) in problems {
        if was.constraint_violations.get(node) == Some(broken) {
            continue;
        }
        let (kind, date) = match broken.constraint {
            TimeConstraint::Earliest(d) => ("Earliest", d),
            TimeConstraint::Latest(d) => ("Latest", d),
            TimeConstraint::Fixed(d) => ("Fixed", d),
            TimeConstraint::None => continue,
        };
        let end = match broken.end {
            NodeEnd::Start => "start",
            NodeEnd::End => "last day",
        };
        let avoidable = match broken.avoidable() {
            0 => String::new(),
            days => format!(", {days} days of it avoidable"),
        };
        lines.problems.push(format!(
            "{} breaks its {kind} {date}: its {end} is {}{avoidable}",
            item(*node),
            broken.scheduled,
        ));
    }
    for node in was.constraint_violations.keys() {
        if !now.constraint_violations.contains_key(node) {
            lines
                .problems
                .push(format!("{} no longer breaks its constraint", item(*node)));
        }
    }
    let mut unplaced: Vec<_> = now.unscheduled.iter().collect();
    unplaced.sort_by_key(|(node, _)| node_name(plan, **node));
    for (node, why) in unplaced {
        if was.unscheduled.get(node) != Some(why) && *why != UnscheduledReason::Dropped {
            lines.problems.push(format!(
                "{} cannot be scheduled: {}",
                item(*node),
                reason(*why)
            ));
        }
    }
    let ranges = sorted(plan, &now.tasks, PlanNode::Task)
        .into_iter()
        .map(|(id, s)| {
            let before = was
                .tasks
                .get(id)
                .map(|w| (w.date_range.start(), w.date_range.end()));
            (
                PlanNode::Task(*id),
                before,
                (s.date_range.start(), s.date_range.end()),
            )
        })
        .chain(
            sorted(plan, &now.task_groups, PlanNode::TaskGroup)
                .into_iter()
                .map(|(id, s)| {
                    let before = was.task_groups.get(id);
                    let before = before.map(|w| (w.date_range.start(), w.date_range.end()));
                    (
                        PlanNode::TaskGroup(*id),
                        before,
                        (s.date_range.start(), s.date_range.end()),
                    )
                }),
        );
    for (node, before, (start, end)) in ranges {
        let what = item(node);
        let line = match before {
            None => Some(format!(
                "{what} (newly scheduled): start {start}, end {end}"
            )),
            Some((was_start, was_end)) => {
                let moved: Vec<String> = [("start", was_start, start), ("end", was_end, end)]
                    .into_iter()
                    .filter(|(_, a, b)| a != b)
                    .map(|(field, a, b)| format!("{field} {a} → {b}"))
                    .collect();
                (!moved.is_empty()).then(|| format!("{what}: {}", moved.join(", ")))
            }
        };
        lines.rest.extend(line);
    }
}

/// `what` and how its date changed, if it did
fn change(what: &str, was: Option<NaiveDate>, now: Option<NaiveDate>) -> Option<String> {
    match (was, now) {
        (Some(a), Some(b)) if a != b => Some(format!("{what}: {a} → {b}")),
        (None, Some(b)) => Some(format!("{what}: {b} (newly scheduled)")),
        _ => None,
    }
}

/// By name, as `node` makes the item of an id
fn sorted<'a, V>(
    plan: &Plan,
    items: &'a HashMap<Uuid, V>,
    node: fn(Uuid) -> PlanNode,
) -> Vec<(&'a Uuid, &'a V)> {
    let mut items: Vec<_> = items.iter().collect();
    items.sort_by_cached_key(|(id, _)| (node_name(plan, node(**id)), **id));
    items
}

fn kind(node: PlanNode) -> &'static str {
    match node {
        PlanNode::Task(_) => "task",
        PlanNode::Milestone(_) => "milestone",
        PlanNode::TaskGroup(_) => "task group",
        PlanNode::PlanBuffer(_) => "buffer",
        PlanNode::PlanDelay(_) => "delay",
    }
}

fn reason(why: UnscheduledReason) -> &'static str {
    match why {
        UnscheduledReason::Dropped => "it is dropped",
        UnscheduledReason::NoEligibleWorkers => "nobody can work it",
        UnscheduledReason::DependsOnUnscheduled => "what it depends on cannot be scheduled",
        UnscheduledReason::NoScheduledMembers => "nothing in it can be scheduled",
        UnscheduledReason::NoCapacity => "its workers have no hours for it",
        UnscheduledReason::NotEnoughPeople => "it needs more different people than there are",
    }
}
