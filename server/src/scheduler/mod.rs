//! A tenant is lowered to one network: vertices are day boundaries ("these things are done") and
//! arcs take days between them. Arcs are placed as early as they fit, most urgent first, then
//! contested choices are tried the other way and the best schedule kept. See `docs/scheduler.md`.

// modules {{{
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    common::short_id::ShortId,
    multitenancy::tenant::Tenant,
    planner::items::{
        dependency::PlanNode,
        task::{Status, Task, Worker},
    },
    scheduler::{
        arc::ArcId,
        network::Network,
        objective::Late,
        pass::{Context, Overrides, Pass, Rules},
        solution::Solution,
        state::TenantVolatileState,
        table::{RowKey, Table},
    },
};
// }}}

pub mod arc;
pub mod bits;
pub mod bound;
pub mod day;
pub mod justify;
pub mod ledger;
pub mod lower;
pub mod network;
pub mod objective;
pub mod pass;
pub mod search;
pub mod solution;
pub mod state;
pub mod status;
pub mod table;
pub mod write;

// constants {{{
/// Days past today the table covers, as a multiple of all the tenant's work end to end
const HORIZON_FACTOR: u32 = 4;

/// The fewest and the most days past today a table covers
const HORIZON: (u32, u32) = (120, 3650);
// }}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solved {
    pub state: TenantVolatileState,
    pub solution: Solution,
}

// Solved supporting types {{{
/// What a search found better done differently, keyed by ids so it outlives the run
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hints {
    /// The first waits until the second is placed
    pub after: Vec<(Item, Item)>,
    pub people: Vec<(Item, Worker, Uuid)>,
    /// The node's hard date counts this many days sooner when deciding what goes first
    pub sooner: Vec<(Item, i64)>,
}

pub type Item = (ShortId, PlanNode);
// }}}

// schedule {{{
pub fn schedule(tenant: &mut Tenant) -> Solution {
    let hints = tenant.hints().clone();
    let solved = solve(tenant, &hints);
    tenant.store_schedule(solved.state);
    tenant.store_hints(solved.solution.hints.clone());
    solved.solution
}

/// Without searching
pub fn restore(tenant: &mut Tenant, solution: &Solution) {
    let solved = expand(tenant, solution);
    tenant.store_schedule(solved.state);
    tenant.store_hints(solved.solution.hints);
}
// }}}

// solve {{{
pub fn solve(tenant: &mut Tenant, hints: &Hints) -> Solved {
    over(tenant, |ctx, earliest| {
        let found = search::search(ctx, earliest, overrides(ctx.net, ctx.table, hints));
        let hints = self::hints(ctx.net, ctx.table, &found.overrides);
        (found.pass, hints)
    })
}

/// Every task goes where the solution has it and the rest follows, so nothing is searched and the
/// result is the same every time
pub fn expand(tenant: &mut Tenant, solution: &Solution) -> Solved {
    over(tenant, |ctx, _| {
        let overrides = solution.overrides(ctx.net, ctx.table);
        let rules = Rules {
            overrides: Some(&overrides),
            ..Rules::default()
        };
        let mut pass = Pass::new(ctx, &rules);
        pass.run(ctx, &rules, None);
        (pass, solution.hints.clone())
    })
}

/// Builds the context, runs `place` and writes its schedule, widening the horizon while work runs
/// past it
fn over(tenant: &mut Tenant, place: impl Fn(&Context, &Pass) -> (Pass, Hints)) -> Solved {
    let today = tenant.today();
    let tasks = || tenant.plans().values().flat_map(|p| p.tasks().values());
    let history = tasks().filter_map(|t| t.persistent_state().actual_start_date);
    // a hard date before the first day reads as that day, which has to be before today for it
    // to be missed, and is the day itself for recent ones
    let soonest = today.checked_sub_days(Days::new(u64::from(HORIZON.0)));
    let hard = hard_dates(tenant).map(|d| d.max(soonest.unwrap_or(today)));
    // a pinned buffer counts its days from its pin
    let pins = tenant.plans().values().flat_map(|p| {
        let pins = p.plan_buffers().values().filter_map(|b| *b.set_start_day());
        pins.map(|d| d.max(soonest.unwrap_or(today)))
    });
    let origin = history
        .chain(hard)
        .chain(pins)
        .chain([today])
        .min()
        .unwrap_or(today);
    let waits = tenant.plans().values().flat_map(|p| {
        let delays = p.plan_delays().values().map(|d| *d.duration());
        delays.chain(p.plan_buffers().values().map(|b| *b.duration()))
    });
    // finished work is behind today and takes none of the days ahead
    let open = |t: &&Task| {
        let status = t.persistent_state().status;
        matches!(status, Status::NotStarted | Status::InProgress)
    };
    let work: u64 = tasks()
        .filter(open)
        .map(|t| t.duration())
        .chain(waits)
        .map(u64::from)
        .sum();
    let ahead = work.saturating_mul(u64::from(HORIZON_FACTOR));
    let mut ahead = ahead.clamp(u64::from(HORIZON.0), u64::from(HORIZON.1)) as u32;
    loop {
        let until = today.checked_add_days(Days::new(u64::from(ahead)));
        let until = until.unwrap_or(NaiveDate::MAX);
        tenant.refresh_calendars(origin, until);
        let days = (until - origin).num_days() as usize + 1;
        let mut table = Table::from_tenant(tenant, origin, days);
        let net = lower::lower(tenant, &mut table);
        let mut ctx = Context::new(&net, &table);
        let earliest = bound::earliest(&ctx);
        // work that runs past the table even at its earliest needs a longer one before searching
        if earliest.overflow && ahead < HORIZON.1 {
            ahead = (ahead * 2).min(HORIZON.1);
            continue;
        }
        bound::prioritise(&mut ctx, &earliest);
        ctx.finished = Some(Pass::finished(&ctx));
        let (pass, hints) = place(&ctx, &earliest);
        if pass.overflow && ahead < HORIZON.1 {
            ahead = (ahead * 2).min(HORIZON.1);
            continue;
        }
        return Solved {
            state: write::write(&ctx, tenant, &earliest, &pass),
            solution: Solution::of(&ctx, &pass, hints),
        };
    }
}

fn hard_dates(tenant: &Tenant) -> impl Iterator<Item = NaiveDate> + '_ {
    tenant.plans().values().flat_map(|p| {
        let tasks = p.tasks().values().map(|t| t.time_constraint().constraint);
        let groups = p
            .task_groups()
            .values()
            .map(|g| g.time_constraint().constraint);
        let milestones = p.milestones().values().map(|m| m.time_constraint());
        tasks
            .chain(groups)
            .chain(milestones)
            .filter_map(|c| c.bounds().1)
    })
}
// }}}

// hints {{{
fn arc_of(net: &Network, item: &Item) -> Option<ArcId> {
    let plan = net.plans.iter().position(|p| p.id == item.0)?;
    net.lowered.get(&(plan as u32, item.1))?.arc
}

fn item_of(net: &Network, arc: ArcId) -> Item {
    let arc = net.arc(arc);
    (net.plans[arc.plan as usize].id, arc.node)
}

/// Hints that no longer match anything in this network are dropped
fn overrides(net: &Network, table: &Table, hints: &Hints) -> Overrides {
    let mut overrides = Overrides::default();
    for (first, then) in &hints.after {
        if let (Some(first), Some(then)) = (arc_of(net, first), arc_of(net, then)) {
            overrides.after.entry(first).or_default().push(then);
        }
    }
    for (item, worker, user) in &hints.people {
        let arc = arc_of(net, item);
        let work = arc.and_then(|a| net.arc(a).work());
        let slot = work.and_then(|w| w.slots.iter().position(|s| s.worker == *worker));
        if let (Some(arc), Some(slot), Some(row)) = (arc, slot, table.row(&RowKey::User(*user))) {
            overrides.people.insert((arc, slot), row);
        }
    }
    for (item, days) in &hints.sooner {
        let plan = net.plans.iter().position(|p| p.id == item.0);
        let lowered = plan.and_then(|p| net.lowered.get(&(p as u32, item.1)));
        // the date of work is on its arc, any other is on the vertex the node ends at
        let late = lowered.map(|l| l.arc.map_or(Late::Vertex(l.end), Late::Arc));
        overrides.sooner.extend(late.map(|late| (late, *days)));
    }
    overrides
}

fn hints(net: &Network, table: &Table, overrides: &Overrides) -> Hints {
    let mut hints = Hints::default();
    for (first, others) in &overrides.after {
        let pairs = others
            .iter()
            .map(|then| (item_of(net, *first), item_of(net, *then)));
        hints.after.extend(pairs);
    }
    for ((arc, slot), row) in &overrides.people {
        let worker = net.arc(*arc).work().map(|w| w.slots[*slot].worker.clone());
        if let (Some(worker), RowKey::User(user)) = (worker, table.key(*row)) {
            hints.people.push((item_of(net, *arc), worker, user));
        }
    }
    for (late, days) in &overrides.sooner {
        let item = match late {
            Late::Arc(arc) => Some(item_of(net, *arc)),
            // the first node in id order, whatever the order of the map
            Late::Vertex(v) => net
                .lowered
                .iter()
                .filter(|(_, l)| l.end == *v && l.arc.is_none())
                .map(|((plan, node), _)| (net.plans[*plan as usize].id, *node))
                .min_by_key(|(plan, node)| (*plan, node.id())),
        };
        hints.sooner.extend(item.map(|item| (item, *days)));
    }
    hints
        .sooner
        .sort_by_key(|(item, days)| (item.0, item.1.id(), *days));
    hints
        .after
        .sort_by_key(|(a, b)| (a.0, a.1.id(), b.0, b.1.id()));
    hints
        .people
        .sort_by_key(|(item, _, user)| (item.0, item.1.id(), *user));
    hints
}
// }}}
