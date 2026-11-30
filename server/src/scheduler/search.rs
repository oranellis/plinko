// modules {{{
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::scheduler::{
    arc::ArcId,
    bound::hard_starts,
    justify::justify,
    network::VertexId,
    objective::{Late, Score, overdue, score},
    pass::{Context, Overrides, Pass, Rules},
    table::RowId,
};
// }}}

// constants {{{
/// Placements a search may make per contended arc
const BUDGET: usize = 30;

/// Stops a search whatever is left of its budget, which is the only way two runs over the same
/// tenant can differ
const TIME_LIMIT: Duration = Duration::from_secs(1);

/// Flips tried in parallel per round, the best of which is kept
const TRIED_TOGETHER: usize = 3;

/// Flips looked at from one schedule
const MOST_FLIPS: usize = 12;
// }}}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flip {
    /// `first` took hours `then` was waiting for, so it waits until `then` is placed
    After {
        first: ArcId,
        then: ArcId,
    },
    Person {
        arc: ArcId,
        slot: usize,
        row: RowId,
    },
}

// Flip supporting types {{{
pub struct Found {
    pub pass: Pass,
    pub score: Score,
    pub overrides: Overrides,
}

/// `best` is the better of `first` and its justified version
struct Trial {
    overrides: Overrides,
    first: Arc<Pass>,
    snapshots: Vec<(usize, Arc<Pass>)>,
    best: Arc<Pass>,
    score: Score,
    /// Placements it took
    cost: usize,
}
// }}}

// search {{{
/// Places everything, then in rounds tries contested choices the other way and missed hard
/// dates as more pressing, keeping the best of a round if it is better. With the last search's
/// overrides it searches from them as well as from nothing, so what it found before cannot keep
/// it from a better schedule, and keeps the better of the two, the one from nothing if they tie.
pub fn search(ctx: &Context, earliest: &Pass, hints: Overrides) -> Found {
    let begun = Instant::now();
    let contended = ctx.net.arc_ids().filter(|a| ctx.contended(*a)).count();
    let budget = BUDGET * contended;
    let plain = trial(ctx, earliest, Overrides::default(), None);
    let mut spent = plain.cost;
    let best = if hints == Overrides::default() {
        improve(ctx, earliest, plain, &mut spent, budget, begun + TIME_LIMIT)
    } else {
        let hinted = trial(ctx, earliest, hints, None);
        spent += hinted.cost;
        // each has half of what is left, and the second whatever the first did not use
        let half = spent + budget.saturating_sub(spent) / 2;
        let from_plain = improve(
            ctx,
            earliest,
            plain,
            &mut spent,
            half,
            begun + TIME_LIMIT / 2,
        );
        let from_hints = improve(
            ctx,
            earliest,
            hinted,
            &mut spent,
            budget,
            begun + TIME_LIMIT,
        );
        if from_hints.score.objective < from_plain.score.objective {
            from_hints
        } else {
            from_plain
        }
    };
    Found {
        pass: Arc::unwrap_or_clone(best.best),
        score: best.score,
        overrides: best.overrides,
    }
}

/// Rounds of moves from `base` until `spent` reaches `budget` or the time is up
fn improve(
    ctx: &Context,
    earliest: &Pass,
    mut base: Trial,
    spent: &mut usize,
    budget: usize,
    stop: Instant,
) -> Trial {
    let mut tried: HashSet<Flip> = HashSet::new();
    let mut tried_sooner: Option<Overrides> = None;
    while *spent < budget && Instant::now() < stop {
        // missed dates made more pressing is one thing to try, flips are the rest. The same
        // overrides would give the same schedule, so they are not tried again.
        let sooner = sooner(ctx, &base).filter(|o| tried_sooner.as_ref() != Some(o));
        if sooner.is_some() {
            tried_sooner.clone_from(&sooner);
        }
        let flips: Vec<Flip> = flips(ctx, &base)
            .into_iter()
            .filter(|flip| !tried.contains(flip))
            .take(TRIED_TOGETHER - usize::from(sooner.is_some()))
            .collect();
        tried.extend(flips.iter().copied());
        let base_ref = &base;
        let flipped = flips.into_iter().map(|flip| {
            let overrides = with(base_ref.overrides.clone(), flip);
            (overrides, Some((base_ref, flip)))
        });
        let moves: Vec<_> = sooner
            .map(|o| (o, None))
            .into_iter()
            .chain(flipped)
            .collect();
        if moves.is_empty() {
            break;
        }
        let trials: Vec<Trial> = std::thread::scope(|scope| {
            let running: Vec<_> = moves
                .into_iter()
                .map(|(overrides, from)| scope.spawn(move || trial(ctx, earliest, overrides, from)))
                .collect();
            let joined = running.into_iter();
            joined
                .map(|r| r.join().expect("a schedule does not panic"))
                .collect()
        });
        *spent += trials.iter().map(|t| t.cost).sum::<usize>();
        let better = trials.into_iter().min_by_key(|t| t.score.objective);
        if let Some(better) = better.filter(|t| t.score.objective < base.score.objective) {
            base = better;
        }
    }
    base
}
// }}}

// trial {{{
/// A trial that differs from `from` by one flip resumes from the last snapshot of it that the
/// flip cannot have changed
fn trial(
    ctx: &Context,
    earliest: &Pass,
    overrides: Overrides,
    from: Option<(&Trial, Flip)>,
) -> Trial {
    let pressing = !overrides.sooner.is_empty();
    let hard = pressing.then(|| hard_starts(ctx, earliest, &overrides.sooner));
    let rules = Rules {
        overrides: Some(&overrides),
        hard: hard.as_deref(),
        ..Rules::default()
    };
    let resumed = from.and_then(|(base, flip)| {
        let moved = match flip {
            Flip::After { first, .. } => first,
            Flip::Person { arc, .. } => arc,
        };
        let step = base.first.steps.iter().position(|a| *a == moved)?;
        let kept = base.snapshots.iter().take_while(|(at, _)| *at <= step);
        let kept: Vec<(usize, Arc<Pass>)> = kept.cloned().collect();
        Some((Pass::clone(&kept.last()?.1), kept))
    });
    let (mut first, mut snapshots) = match resumed {
        Some(resumed) => resumed,
        None => (Pass::new(ctx, &rules), Vec::new()),
    };
    let before = first.steps.len();
    first.run(ctx, &rules, Some(&mut snapshots));
    let justified = justify(ctx, &first);
    let cost = first.steps.len() - before + 2 * justified.steps.len();
    let (plain, pushed) = (
        score(ctx, earliest, &first),
        score(ctx, earliest, &justified),
    );
    let first = Arc::new(first);
    let (best, score) = match pushed.objective < plain.objective {
        true => (Arc::new(justified), pushed),
        false => (Arc::clone(&first), plain),
    };
    Trial {
        overrides,
        first,
        snapshots,
        best,
        score,
        cost,
    }
}

/// Every missed hard date counted sooner by the days it is missed by, on top of what it already
/// is, so the work that leads to it goes earlier
fn sooner(ctx: &Context, trial: &Trial) -> Option<Overrides> {
    (trial.score.objective.missed > 0).then_some(())?;
    let mut overrides = trial.overrides.clone();
    for late in &trial.score.late {
        *overrides.sooner.entry(*late).or_insert(0) += overdue(ctx, &trial.best, *late);
    }
    Some(overrides)
}

fn with(mut overrides: Overrides, flip: Flip) -> Overrides {
    match flip {
        Flip::After { first, then } => overrides.after.entry(first).or_default().push(then),
        Flip::Person { arc, slot, row } => drop(overrides.people.insert((arc, slot), row)),
    }
    overrides
}
// }}}

// flips {{{
/// Most promising first. Found by walking back from what is late over whatever decided each
/// start: the vertex an arc waited for, or the arc that held the hours it wanted.
fn flips(ctx: &Context, trial: &Trial) -> Vec<Flip> {
    let (net, pass) = (ctx.net, &trial.best);
    let mut found: Vec<(i64, Flip)> = Vec::new();
    let mut seen: HashSet<Late> = HashSet::new();
    let mut stack: Vec<Late> = trial.score.late.clone();
    let day = |d: crate::scheduler::day::Day| i64::from(d.0);
    while let Some(late) = stack.pop() {
        if !seen.insert(late) || found.len() >= MOST_FLIPS {
            continue;
        }
        match late {
            Late::Vertex(v) => {
                let vertex = net.vertex(v);
                let at = pass.time[v.0 as usize];
                let held = |u: &&VertexId| pass.time[u.0 as usize] == at;
                stack.extend(vertex.before().filter(|u| held(&u)).map(Late::Vertex));
                let ends = |a: &&ArcId| pass.placed[a.0 as usize].as_ref().map(|p| p.end) == at;
                stack.extend(vertex.incoming.iter().filter(ends).map(|a| Late::Arc(*a)));
            }
            Late::Arc(id) => {
                let (arc, Some(placed)) = (net.arc(id), &pass.placed[id.0 as usize]) else {
                    continue;
                };
                if arc.work().is_some_and(|w| !w.is_open()) {
                    continue;
                }
                let waited = day(placed.start) - day(placed.ready);
                if let Some((_, first)) = placed.blocker.filter(|(_, first)| *first != id) {
                    let reversed =
                        |o: &Overrides| o.after.get(&id).is_some_and(|a| a.contains(&first));
                    let holder = pass.placed[first.0 as usize].as_ref();
                    if let Some(holder) = holder.filter(|_| !reversed(&trial.overrides)) {
                        // what the one in the way has to spare, against what it would lose
                        let latest = ctx.latest[first.0 as usize].iter().min();
                        let spare = latest.map_or(0, |l| l.saturating_sub(day(holder.start)));
                        let lost = (day(placed.end) - day(placed.start) - spare.max(0)).max(0);
                        found.push((waited - lost, Flip::After { first, then: id }));
                    }
                    stack.push(Late::Arc(first));
                }
                if let Some((slot, row)) = placed.other {
                    found.push((waited, Flip::Person { arc: id, slot, row }));
                }
                if pass.time[arc.start.0 as usize] == Some(placed.ready) {
                    stack.push(Late::Vertex(arc.start));
                }
            }
        }
    }
    found.sort_by_key(|(gain, flip)| (std::cmp::Reverse(*gain), flip_key(flip)));
    found.dedup_by_key(|(_, flip)| *flip);
    found.into_iter().map(|(_, flip)| flip).collect()
}

/// Tie-break for flips that promise the same
fn flip_key(flip: &Flip) -> (u8, u32, u32, u32) {
    match flip {
        Flip::After { first, then } => (0, first.0, then.0, 0),
        Flip::Person { arc, slot, row } => (1, arc.0, *slot as u32, row.0),
    }
}
// }}}
