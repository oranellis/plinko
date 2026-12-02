//! What dragging handles on the chart does to the plan.

// modules {{{
use chrono::{Duration, NaiveDate};
use leptos::prelude::*;
use plinko::{
    common::{
        crud::Crud,
        dates::{NodeConstraint, NodeEnd},
        short_id::ShortId,
    },
    planner::items::{
        dependency::PlanNode,
        parent::Parent,
        plan_buffer::PlanBufferPatch,
        plan_delay::PlanDelayPatch,
        task::{PersistentState, Status, TaskPatch},
    },
    planner::{plan::Plan, plan_update::PlanUpdate},
};

use crate::model::NodeKind;
use crate::{
    card,
    draft::{Draft, Pick},
    gantt::{
        links,
        shift::{Editing, Held, Pin},
    },
    guard::Guard,
    model,
    ui::use_sync,
};
// }}}

// helpers {{{
fn on(node: PlanNode) -> PlanNode {
    node
}

/// Actual (start, end), for a task whose end is recorded
fn ended(state: PersistentState) -> Option<(NaiveDate, NaiveDate)> {
    match (state.status, state.actual_start_date, state.actual_end_date) {
        (Status::Completed | Status::OnHold | Status::Dropped, Some(start), Some(end)) => {
            Some((start, end.max(start)))
        }
        _ => None,
    }
}

fn with_dependency(deps: Vec<PlanNode>, node: PlanNode) -> Vec<PlanNode> {
    let mut deps = deps;
    if !deps.iter().any(|d| *d == on(node)) {
        deps.push(on(node));
    }
    deps
}

fn without_dependency(deps: Vec<PlanNode>, node: PlanNode) -> Vec<PlanNode> {
    deps.into_iter().filter(|d| *d != on(node)).collect()
}

/// The length a resize changes; for an ended task it is from actual start to actual end
fn duration_of(plan: &Plan, node: PlanNode) -> Option<u32> {
    match node {
        PlanNode::Task(id) => {
            let task = plan.tasks().get(&id)?;
            match ended(task.persistent_state()) {
                Some((start, end)) => Some((end - start).num_days() as u32 + 1),
                None => Some(task.duration()),
            }
        }
        PlanNode::PlanBuffer(id) => plan.plan_buffers().get(&id).map(|b| *b.duration()),
        PlanNode::PlanDelay(id) => plan.plan_delays().get(&id).map(|d| *d.duration()),
        _ => None,
    }
}

/// Dropped on a group goes into it, else into the group the other item is in
fn parent_for(plan: &Plan, over: Option<PlanNode>) -> Parent {
    match over {
        None => Parent::Plan,
        Some(PlanNode::TaskGroup(id)) => Parent::Node(id),
        Some(other) => model::parent_of(plan, other),
    }
}

fn task_state(id: uuid::Uuid, state: PersistentState) -> PlanUpdate {
    PlanUpdate::Task(Crud::Update(TaskPatch {
        id,
        persistent_state: Some(state),
        ..Default::default()
    }))
}
// }}}

// move_all {{{
/// Moves the items into the group a drop on `over` puts them in, keeping the links between them.
/// Any that cannot move stay where they are, and one notice says so.
pub fn move_all(
    sync: crate::sync::Sync,
    plan: ShortId,
    nodes: &[PlanNode],
    over: Option<PlanNode>,
) {
    let (updates, failed) = sync
        .with_plan_untracked(plan, |p| {
            let nodes: Vec<PlanNode> = nodes.iter().copied().filter(|n| Some(*n) != over).collect();
            let (updates, failed) = p.moving_all(&nodes, parent_for(p, over));
            let failed = failed.len();
            Some((updates, failed))
        })
        .unwrap_or_default();
    for update in updates {
        sync.plan(plan, update);
    }
    if failed > 0 {
        sync.notice
            .set(Some("Some items could not be moved".to_string()));
    }
}
// }}}

/// The plan an item on the chart is in
pub type PlanOf = Callback<PlanNode, Option<ShortId>>;

/// Whether two items are in one plan, saying so when they are not, as only then can they link
pub fn one_plan(sync: crate::sync::Sync, plan_of: PlanOf, a: PlanNode, b: PlanNode) -> bool {
    let same = plan_of.run(a).is_some() && plan_of.run(a) == plan_of.run(b);
    if !same {
        sync.notice
            .set(Some("Links can only be made within a plan".to_string()));
    }
    same
}

// editing {{{
pub fn editing(plan_of: PlanOf) -> Editing {
    let sync = use_sync();
    // what to send to the plan of `node`
    let read = move |node: PlanNode, f: &dyn Fn(&Plan) -> Option<Vec<PlanUpdate>>| {
        plan_of.run(node).map(|plan| {
            (
                plan,
                sync.with_plan_untracked(plan, |p| f(p)).unwrap_or_default(),
            )
        })
    };
    let read_one = move |node: PlanNode, f: &dyn Fn(&Plan) -> Option<bool>| {
        sync.with_plan_untracked(plan_of.run(node)?, |p| f(p))
    };
    let send = move |updates: Option<(ShortId, Vec<PlanUpdate>)>| {
        for (plan, update) in updates
            .into_iter()
            .flat_map(|(p, u)| u.into_iter().map(move |u| (p, u)))
        {
            sync.plan(plan, update);
        }
    };
    let link = Callback::new(move |(node, other, right): (PlanNode, PlanNode, bool)| {
        if !one_plan(sync, plan_of, node, other) {
            return;
        }
        // the right edge: the other waits on this item, the left: this item waits on the other
        let (waiting, before) = if right { (other, node) } else { (node, other) };
        send(read(node, &|p| {
            let deps = with_dependency(model::dependencies(p, waiting), before);
            Some(vec![PlanUpdate::set_dependencies(waiting, deps)])
        }));
    });
    let unlink = Callback::new(move |(selected, other): (PlanNode, PlanNode)| {
        send(read(selected, &|p| {
            let (waiting, before) = if model::dependencies(p, selected)
                .iter()
                .any(|d| *d == on(other))
            {
                (selected, other)
            } else {
                (other, selected)
            };
            let deps = without_dependency(model::dependencies(p, waiting), before);
            Some(vec![PlanUpdate::set_dependencies(waiting, deps)])
        }));
    });
    let moved = Callback::new(move |(node, over): (PlanNode, Option<PlanNode>)| {
        let Some(plan) = plan_of.run(node) else {
            return;
        };
        if over.is_some_and(|over| !one_plan(sync, plan_of, node, over)) {
            return;
        }
        let result = sync.with_plan_untracked(plan, |p| Some(p.moving(node, parent_for(p, over))));
        match result {
            Some(Ok(updates)) => send(Some((plan, updates))),
            Some(Err(why)) => sync.notice.set(Some(why)),
            None => {}
        }
    });
    let dated = Callback::new(move |node: PlanNode| {
        let PlanNode::Task(id) = node else {
            return false;
        };
        read_one(node, &|p| {
            Some(p.tasks().get(&id)?.persistent_state().status != Status::NotStarted)
        })
        .unwrap_or(false)
    });
    let shift_dates = Callback::new(move |(node, days): (PlanNode, i32)| {
        send(read(node, &|p| {
            let PlanNode::Task(id) = node else {
                return None;
            };
            let state = p.tasks().get(&id)?.persistent_state();
            let by = |d: NaiveDate| d.checked_add_signed(Duration::days(i64::from(days)));
            Some(vec![task_state(
                id,
                PersistentState {
                    actual_start_date: state.actual_start_date.and_then(by),
                    actual_end_date: state.actual_end_date.and_then(by),
                    ..state
                },
            )])
        }));
    });
    let restart = Callback::new(move |(node, days): (PlanNode, i32)| {
        send(read(node, &|p| {
            let PlanNode::Task(id) = node else {
                return None;
            };
            let state = p.tasks().get(&id)?.persistent_state();
            let start = state
                .actual_start_date?
                .checked_add_signed(Duration::days(i64::from(days)))?;
            Some(vec![task_state(
                id,
                PersistentState {
                    actual_start_date: Some(state.actual_end_date.map_or(start, |e| start.min(e))),
                    ..state
                },
            )])
        }));
    });
    let resize = Callback::new(move |(node, days): (PlanNode, i32)| {
        send(read(node, &|p| {
            // an ended task moves its actual end; anything else changes its duration
            if let PlanNode::Task(id) = node {
                let state = p.tasks().get(&id)?.persistent_state();
                if let Some((start, end)) = ended(state) {
                    let end = end
                        .checked_add_signed(Duration::days(i64::from(days)))?
                        .max(start);
                    return Some(vec![task_state(
                        id,
                        PersistentState {
                            actual_end_date: Some(end),
                            ..state
                        },
                    )]);
                }
            }
            let now = i64::from(duration_of(p, node)?);
            let duration = u32::try_from((now + i64::from(days)).max(1)).ok()?;
            Some(vec![match node {
                PlanNode::Task(id) => PlanUpdate::Task(Crud::Update(TaskPatch {
                    id,
                    duration: Some(duration),
                    ..Default::default()
                })),
                PlanNode::PlanBuffer(id) => PlanUpdate::PlanBuffer(Crud::Update(PlanBufferPatch {
                    id,
                    duration: Some(duration),
                    ..Default::default()
                })),
                PlanNode::PlanDelay(id) => PlanUpdate::PlanDelay(Crud::Update(PlanDelayPatch {
                    id,
                    duration: Some(duration),
                    ..Default::default()
                })),
                _ => return None,
            }])
        }));
    });
    let duration = Callback::new(move |node: PlanNode| {
        plan_of
            .run(node)
            .and_then(|plan| sync.with_plan_untracked(plan, |p| duration_of(p, node)))
            .unwrap_or(1)
    });
    // the chain of links between two items, which only one plan has
    let chain = Callback::new(move |(a, b): (PlanNode, PlanNode)| {
        let plan = plan_of.run(a).filter(|plan| plan_of.run(b) == Some(*plan));
        plan.and_then(|plan| sync.with_plan_untracked(plan, |p| Some(links::chain(p, a, b))))
            .unwrap_or_default()
    });
    // tracked, so the pin follows the plan without holding or releasing redrawing the chart
    let pin = Callback::new(move |node: PlanNode| {
        sync.with_plan(plan_of.run(node)?, |p| {
            let held = match node {
                PlanNode::Task(id) => p.tasks().get(&id)?.time_constraint(),
                PlanNode::TaskGroup(id) => p.task_groups().get(&id)?.time_constraint(),
                // a milestone is a day, held by its end
                PlanNode::Milestone(id) => NodeConstraint {
                    constraint: p.milestones().get(&id)?.time_constraint(),
                    end: NodeEnd::End,
                },
                PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => return None,
            };
            Pin::of(held.constraint, held.end == NodeEnd::End)
        })
    });
    // an ended task drags its actual end; a buffer with a set start drags its days
    let ended_at = Callback::new(move |node: PlanNode| {
        read_one(node, &|p| match node {
            PlanNode::Task(id) => {
                let task = p.tasks().get(&id)?;
                Some(ended(task.persistent_state()).is_some())
            }
            PlanNode::PlanBuffer(id) => Some(p.plan_buffers().get(&id)?.set_start_day().is_some()),
            _ => None,
        })
        .unwrap_or(false)
    });
    Editing {
        pin,
        ended: ended_at,
        // only an item being edited has a day to drag and dots to click, see `staging`
        constrain: Callback::new(|_| ()),
        aim: Callback::new(|_| ()),
        hold: Callback::new(|_| ()),
        daying: Callback::new(|_| ()),
        pick: Callback::new(|_| ()),
        dated,
        shift_dates,
        restart,
        link,
        unlink,
        moved,
        resize,
        duration,
        chain,
    }
}
// }}}

// staging {{{
/// Like `live`, but changes to the item being edited go into its draft instead of the plan
pub fn staging(
    live: Editing,
    plan_of: PlanOf,
    draft: RwSignal<Option<Draft>>,
    guard: Guard,
) -> Editing {
    let sync = use_sync();
    let ours =
        move |node: PlanNode| draft.with_untracked(|d| d.as_ref().is_some_and(|d| d.node == node));
    // the plan of the item being edited
    let plan = move || plan_of.run(draft.with_untracked(|d| d.as_ref().map(|d| d.node))?);
    let stage = move |f: &dyn Fn(&Plan, &mut Draft) -> Result<(), String>| {
        let Some(plan) = plan() else {
            return;
        };
        let mut refusal = None;
        sync.with_plan_untracked(plan, |p| {
            draft.update(|d| refusal = d.as_mut().and_then(|d| f(p, d).err()));
            Some(())
        });
        guard.dirtied();
        if refusal.is_some() {
            sync.notice.set(refusal);
        }
    };
    let link = Callback::new(move |(node, other, right): (PlanNode, PlanNode, bool)| {
        // the right edge: the other waits on this item, the left: this item waits on the other
        let side = |after: bool| if after { Pick::After } else { Pick::Before };
        if (ours(node) || ours(other)) && !one_plan(sync, plan_of, node, other) {
            return;
        }
        if ours(node) {
            stage(&|p, d| d.link(p, side(right), other));
        } else if ours(other) {
            stage(&|p, d| d.link(p, side(!right), node));
        } else {
            live.link.run((node, other, right));
        }
    });
    let unlink = Callback::new(move |(selected, other): (PlanNode, PlanNode)| {
        let them = match (ours(selected), ours(other)) {
            (true, _) => other,
            (_, true) => selected,
            _ => return live.unlink.run((selected, other)),
        };
        stage(&|p, d| match d.dependencies.contains(&them) {
            true => d.toggle(p, Pick::Before, them),
            false if d.dependents.contains(&them) => d.toggle(p, Pick::After, them),
            false => Ok(()),
        });
    });
    let moved = Callback::new(
        move |(node, over): (PlanNode, Option<PlanNode>)| match ours(node) {
            true => stage(&|p, d| d.place(p, over)),
            false => live.moved.run((node, over)),
        },
    );
    // an ended task's right grip moves its actual end
    let finished = |p: &Plan, node: PlanNode| match node {
        PlanNode::Task(id) => p
            .tasks()
            .get(&id)
            .is_some_and(|t| ended(t.persistent_state()).is_some()),
        _ => false,
    };
    let shift_dates = Callback::new(move |(node, days): (PlanNode, i32)| match ours(node) {
        true => stage(&|_, d| {
            d.moved = (d.moved.0 + days, d.moved.1 + days);
            Ok(())
        }),
        false => live.shift_dates.run((node, days)),
    });
    let restart = Callback::new(move |(node, days): (PlanNode, i32)| match ours(node) {
        true => stage(&|_, d| {
            d.moved.0 += days;
            Ok(())
        }),
        false => live.restart.run((node, days)),
    });
    let resize = Callback::new(move |(node, days): (PlanNode, i32)| match ours(node) {
        true => stage(&|p, d| {
            if finished(p, d.node) {
                d.moved.1 += days;
                return Ok(());
            }
            let least = d.node.least_days();
            let grown = |now: u32| (i64::from(now) + i64::from(days)).clamp(least, card::MOST_DAYS);
            d.duration = d.duration.map(|now| grown(now) as u32);
            Ok(())
        }),
        false => live.resize.run((node, days)),
    });
    let duration = Callback::new(move |node: PlanNode| {
        let saved = live.duration.run(node);
        let Some(d) = draft.get_untracked().filter(|_| ours(node)) else {
            return saved;
        };
        let ended = plan()
            .and_then(|plan| sync.with_plan_untracked(plan, |p| Some(finished(p, node))))
            .unwrap_or(false);
        match ended {
            true => (i64::from(saved) + i64::from(d.moved.1 - d.moved.0)).max(1) as u32,
            false => d.duration.unwrap_or(saved),
        }
    });
    // toggles picking: while on, clicks on other items link and unlink them
    let pick = Callback::new(move |(node, right): (PlanNode, bool)| {
        if ours(node) {
            let side = if right { Pick::After } else { Pick::Before };
            draft.update(|d| {
                if let Some(d) = d {
                    d.pick = Some(side).filter(|s| d.pick != Some(*s));
                }
            });
        }
    });
    let constrain = Callback::new(move |(node, end, day): (PlanNode, bool, NaiveDate)| {
        if ours(node) {
            stage(&|_, d| {
                let held = d
                    .pin()
                    .map_or(if end { Held::Latest } else { Held::Earliest }, |p| p.held);
                d.hold(Some(Pin { day, held, end }));
                d.chosen = d.pin();
                d.pick = d.pick.filter(|p| *p != Pick::Day);
                d.aim = None;
                Ok(())
            });
        }
    });
    let hold = Callback::new(move |(node, held): (PlanNode, Held)| {
        if ours(node) {
            stage(&|_, d| {
                d.hold_as(held);
                Ok(())
            });
        }
    });
    let daying = Callback::new(move |node: PlanNode| {
        if ours(node) {
            draft.update(|d| {
                if let Some(d) = d.as_mut().filter(|d| d.pin().is_some()) {
                    d.pick(Pick::Day);
                }
            });
        }
    });
    // previews where the day would go while it is being picked
    let aim = Callback::new(move |(node, day): (PlanNode, NaiveDate)| {
        let moved = draft.with_untracked(|d| {
            d.as_ref()
                .is_some_and(|d| d.node == node && d.aim != Some(day))
        });
        if moved {
            draft.update(|d| {
                if let Some(d) = d {
                    d.aim = Some(day);
                }
            });
        }
    });
    Editing {
        constrain,
        aim,
        hold,
        daying,
        pick,
        link,
        unlink,
        moved,
        shift_dates,
        restart,
        resize,
        duration,
        ..live
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn dependencies_are_added_once_and_cutting_the_last_leaves_none() {
        let a = PlanNode::Task(Uuid::from_u128(1));
        let deps = with_dependency(Vec::new(), a);
        assert_eq!(deps.len(), 1);
        assert_eq!(with_dependency(deps.clone(), a), deps);
        assert!(without_dependency(without_dependency(deps, a), a).is_empty());
    }
}
// }}}
