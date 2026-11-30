// modules{{{
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::Hash,
};

use chrono::NaiveDate;
use uuid::Uuid;

use crate::{
    availability::workload::Workload,
    common::{
        dates::{NodeEnd, TimeConstraint},
        short_id::ShortId,
    },
    planner::items::{
        dependency::PlanNode,
        milestone, plan_buffer, plan_delay,
        task::{self, Assignee},
        task_group,
    },
};
// }}}

/// Everything a scheduler run writes. Rebuilt by every run, never saved or part of an update.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TenantVolatileState {
    pub plans: HashMap<ShortId, PlanVolatileState>,
    pub users: HashMap<Uuid, UserSchedule>,
}

// impl TenantVolatileState{{{
impl TenantVolatileState {
    /// Work on hidden plans still takes people's hours, so it stays in their schedules with no
    /// plan or task named
    pub fn visible_to(&self, plans: &HashSet<ShortId>) -> Self {
        Self {
            plans: self
                .plans
                .iter()
                .filter(|(id, _)| plans.contains(id))
                .map(|(id, plan)| (*id, plan.clone()))
                .collect(),
            users: self
                .users
                .iter()
                .map(|(id, user)| (*id, user.visible_to(plans)))
                .collect(),
        }
    }

    /// What `earlier` needs to become this
    pub fn changes_since(&self, earlier: &Self) -> ScheduleChanges {
        let empty = PlanVolatileState::default();
        let plans = self.plans.iter().filter_map(|(id, plan)| {
            let before = earlier.plans.get(id);
            (before != Some(plan))
                .then(|| (*id, Some(plan.changes_since(before.unwrap_or(&empty)))))
        });
        let gone_plans = earlier
            .plans
            .keys()
            .filter(|id| !self.plans.contains_key(id));
        let nobody = UserSchedule::default();
        let users = self.users.iter().filter_map(|(id, user)| {
            let before = earlier.users.get(id);
            (before != Some(user))
                .then(|| (*id, Some(user.changes_since(before.unwrap_or(&nobody)))))
        });
        let gone_users = earlier
            .users
            .keys()
            .filter(|id| !self.users.contains_key(id));
        ScheduleChanges {
            plans: plans.chain(gone_plans.map(|id| (*id, None))).collect(),
            users: users.chain(gone_users.map(|id| (*id, None))).collect(),
        }
    }

    pub fn apply_changes(&mut self, changes: ScheduleChanges) {
        for (id, plan) in changes.plans {
            match plan {
                Some(plan) => plan.apply_to(self.plans.entry(id).or_default()),
                None => drop(self.plans.remove(&id)),
            }
        }
        for (id, user) in changes.users {
            match user {
                Some(user) => user.apply_to(self.users.entry(id).or_default()),
                None => drop(self.users.remove(&id)),
            }
        }
    }

    /// User schedules are derived from the task assignments so the two cannot disagree
    pub fn from_plans(plans: HashMap<ShortId, PlanVolatileState>) -> Self {
        let mut users: HashMap<Uuid, UserSchedule> = HashMap::new();
        for (plan, state) in &plans {
            for (task, task_state) in &state.tasks {
                for (assignee, days) in &task_state.assignments {
                    let Assignee::User(user) = assignee else {
                        continue;
                    };
                    let schedule = users.entry(*user).or_default();
                    for (day, hours) in days {
                        let assignment = UserAssignment {
                            plan: *plan,
                            task: *task,
                            hours: *hours,
                        };
                        schedule
                            .assignments
                            .entry(*day)
                            .or_default()
                            .push(assignment);
                    }
                }
            }
        }
        for assignments in users.values_mut().flat_map(|u| u.assignments.values_mut()) {
            assignments.sort_by_key(|a| (a.plan.to_string(), a.task));
        }
        Self { plans, users }
    }
}
// }}}

// changed {{{
/// By key, with `None` for what is gone
type Changes<K, V> = HashMap<K, Option<V>>;

fn changed<K: Copy + Eq + Hash, V: Clone + PartialEq>(
    earlier: &HashMap<K, V>,
    later: &HashMap<K, V>,
) -> Changes<K, V> {
    let gone = earlier.keys().filter(|k| !later.contains_key(k));
    let differ = later.iter().filter(|(k, v)| earlier.get(k) != Some(v));
    gone.map(|k| (*k, None))
        .chain(differ.map(|(k, v)| (*k, Some(v.clone()))))
        .collect()
}

fn merge<K: Eq + Hash, V>(into: &mut HashMap<K, V>, changes: Changes<K, V>) {
    for (key, value) in changes {
        match value {
            Some(value) => into.insert(key, value),
            None => into.remove(&key),
        };
    }
}
// }}}

// TenantVolatileState supporting types {{{
/// From one schedule to another, item by item and day by day, as a scheduling run moves only
/// what an edit pushes along. `None` is a plan or person that is gone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScheduleChanges {
    pub plans: HashMap<ShortId, Option<PlanChanges>>,
    pub users: HashMap<Uuid, Option<UserChanges>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanChanges {
    pub tasks: Changes<Uuid, task::VolatileState>,
    pub task_groups: Changes<Uuid, task_group::VolatileState>,
    pub milestones: Changes<Uuid, milestone::VolatileState>,
    pub plan_buffers: Changes<Uuid, plan_buffer::VolatileState>,
    pub plan_delays: Changes<Uuid, plan_delay::VolatileState>,
    pub unscheduled: Changes<PlanNode, UnscheduledReason>,
    pub targets: Changes<Uuid, TargetForecast>,
    pub plan_end: Option<TargetForecast>,
    pub constraint_violations: Changes<PlanNode, ConstraintViolation>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UserChanges {
    pub assignments: BTreeMap<NaiveDate, Option<Vec<UserAssignment>>>,
    pub bottleneck: f32,
}

/// Items that could not be scheduled are in `unscheduled` instead of the map for their kind
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanVolatileState {
    pub tasks: HashMap<Uuid, task::VolatileState>,
    pub task_groups: HashMap<Uuid, task_group::VolatileState>,
    pub milestones: HashMap<Uuid, milestone::VolatileState>,
    pub plan_buffers: HashMap<Uuid, plan_buffer::VolatileState>,
    pub plan_delays: HashMap<Uuid, plan_delay::VolatileState>,
    pub unscheduled: HashMap<PlanNode, UnscheduledReason>,
    pub targets: HashMap<Uuid, TargetForecast>,
    /// The target of a plan that has none of its own
    pub plan_end: Option<TargetForecast>,
    pub constraint_violations: HashMap<PlanNode, ConstraintViolation>,
}

/// `baseline` is the earliest it could land if nobody ever ran out of hours
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetForecast {
    pub forecast: NaiveDate,
    pub baseline: NaiveDate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnscheduledReason {
    Dropped,
    /// The workers resolve to nobody, like a tag no one has or an empty group
    NoEligibleWorkers,
    /// No dependency could be scheduled, so there is nothing to start it from
    DependsOnUnscheduled,
    NoScheduledMembers,
    /// The workers exist but lack availability or allowed days within the horizon
    NoCapacity,
    /// Its workers need more different people than they can be filled by, as nobody works one
    /// task twice
    NotEnoughPeople,
}

/// The item was pushed to the closest date it could take
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConstraintViolation {
    pub constraint: TimeConstraint,
    /// Whether the constraint and `scheduled` are about the first or the last day of the item
    pub end: NodeEnd,
    pub scheduled: NaiveDate,
    /// The earliest that day could be however free people are. Lateness up to this was not
    /// avoidable by scheduling.
    pub earliest: Option<NaiveDate>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UserSchedule {
    pub assignments: BTreeMap<NaiveDate, Vec<UserAssignment>>,
    /// Booked hours as a share of available hours from their first to last assigned day. Near 1
    /// or above marks a bottleneck.
    pub bottleneck: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserAssignment {
    pub plan: ShortId,
    pub task: Uuid,
    pub hours: Workload,
}
// }}}

// impl PlanVolatileState {{{
impl PlanVolatileState {
    /// The day after the last scheduled day
    pub fn end(&self) -> Option<NaiveDate> {
        let tasks = self.tasks.values().map(|t| t.date_range.end());
        let groups = self.task_groups.values().map(|g| g.date_range.end());
        let buffers = self.plan_buffers.values().map(|b| b.date_range.end());
        let milestones = self.milestones.values().map(|m| m.end());
        let delays = self.plan_delays.values().map(|d| d.date_range.end());
        tasks
            .chain(groups)
            .chain(buffers)
            .chain(delays)
            .chain(milestones)
            .max()
    }

    fn changes_since(&self, earlier: &Self) -> PlanChanges {
        PlanChanges {
            tasks: changed(&earlier.tasks, &self.tasks),
            task_groups: changed(&earlier.task_groups, &self.task_groups),
            milestones: changed(&earlier.milestones, &self.milestones),
            plan_buffers: changed(&earlier.plan_buffers, &self.plan_buffers),
            plan_delays: changed(&earlier.plan_delays, &self.plan_delays),
            unscheduled: changed(&earlier.unscheduled, &self.unscheduled),
            targets: changed(&earlier.targets, &self.targets),
            plan_end: self.plan_end,
            constraint_violations: changed(
                &earlier.constraint_violations,
                &self.constraint_violations,
            ),
        }
    }
}
// }}}

// impl PlanChanges {{{
impl PlanChanges {
    fn apply_to(self, plan: &mut PlanVolatileState) {
        merge(&mut plan.tasks, self.tasks);
        merge(&mut plan.task_groups, self.task_groups);
        merge(&mut plan.milestones, self.milestones);
        merge(&mut plan.plan_buffers, self.plan_buffers);
        merge(&mut plan.plan_delays, self.plan_delays);
        merge(&mut plan.unscheduled, self.unscheduled);
        merge(&mut plan.targets, self.targets);
        plan.plan_end = self.plan_end;
        merge(&mut plan.constraint_violations, self.constraint_violations);
    }
}
// }}}

// impl UserChanges {{{
impl UserChanges {
    fn apply_to(self, user: &mut UserSchedule) {
        for (day, assignments) in self.assignments {
            match assignments {
                Some(assignments) => drop(user.assignments.insert(day, assignments)),
                None => drop(user.assignments.remove(&day)),
            }
        }
        user.bottleneck = self.bottleneck;
    }

    fn visible_to(&self, plans: &HashSet<ShortId>) -> Self {
        let mut changes = self.clone();
        for assignment in changes.assignments.values_mut().flatten().flatten() {
            assignment.hide_unless(plans);
        }
        changes
    }
}
// }}}

// impl TargetForecast {{{
impl TargetForecast {
    pub fn delay(&self) -> i64 {
        (self.forecast - self.baseline).num_days().max(0)
    }
}
// }}}

// impl ConstraintViolation {{{
impl ConstraintViolation {
    /// Days later than both the date and than it had to be
    pub fn avoidable(&self) -> i64 {
        let (TimeConstraint::Fixed(date) | TimeConstraint::Latest(date)) = self.constraint else {
            return 0;
        };
        let reachable = self.earliest.map_or(date, |e| e.max(date));
        (self.scheduled - reachable).num_days().max(0)
    }
}
// }}}

// impl ScheduleChanges {{{
impl ScheduleChanges {
    /// As `TenantVolatileState::visible_to`, so changes to a slice made with the same plans give
    /// the slice of the changed schedule
    pub fn visible_to(&self, plans: &HashSet<ShortId>) -> Self {
        Self {
            plans: self
                .plans
                .iter()
                .filter(|(id, _)| plans.contains(id))
                .map(|(id, plan)| (*id, plan.clone()))
                .collect(),
            users: self
                .users
                .iter()
                .map(|(id, user)| (*id, user.as_ref().map(|u| u.visible_to(plans))))
                .collect(),
        }
    }
}
// }}}

// impl UserSchedule {{{
impl UserSchedule {
    fn visible_to(&self, plans: &HashSet<ShortId>) -> Self {
        let mut schedule = self.clone();
        for assignment in schedule.assignments.values_mut().flatten() {
            assignment.hide_unless(plans);
        }
        schedule
    }

    pub fn booked_on(&self, day: NaiveDate) -> u32 {
        let assignments = self.assignments.get(&day).into_iter().flatten();
        assignments.map(|a| u32::from(a.hours.get())).sum()
    }

    fn changes_since(&self, earlier: &Self) -> UserChanges {
        let gone = earlier.assignments.keys();
        let gone = gone.filter(|day| !self.assignments.contains_key(day));
        let differ = self.assignments.iter();
        let differ = differ.filter(|(day, a)| earlier.assignments.get(day) != Some(a));
        UserChanges {
            assignments: gone
                .map(|day| (*day, None))
                .chain(differ.map(|(day, a)| (*day, Some(a.clone()))))
                .collect(),
            bottleneck: self.bottleneck,
        }
    }
}
// }}}

// impl UserAssignment {{{
impl UserAssignment {
    fn hide_unless(&mut self, plans: &HashSet<ShortId>) {
        if !plans.contains(&self.plan) {
            self.plan = ShortId::default();
            self.task = Uuid::nil();
        }
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_is_days_after_the_baseline_and_never_negative() {
        let d = |day| NaiveDate::from_ymd_opt(2024, 1, day).unwrap();
        let late = TargetForecast {
            forecast: d(9),
            baseline: d(5),
        };
        assert_eq!(late.delay(), 4);
        let early = TargetForecast {
            forecast: d(3),
            baseline: d(5),
        };
        assert_eq!(early.delay(), 0);
    }
}
// }}}
