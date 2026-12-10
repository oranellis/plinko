//! The `help` tool: what the tools' descriptions leave out, fetched when needed rather than put in
//! every session's context. A topic for each kind of update `apply_update` takes, with its shape
//! and examples made from the types themselves, so they are always right, and topics on
//! scheduling and statuses.

// modules {{{
use chrono::NaiveDate;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    availability::{
        rule::{NewRule, RuleKind},
        rule_set::RuleSetUpdate,
    },
    common::{
        crud::Crud,
        dates::{NodeConstraint, NodeEnd, TimeConstraint},
        short_id::ShortId,
    },
    multitenancy::tenant_update::{PlanTenantUpdate, TenantUpdateType},
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{MilestonePatch, NewMilestone, Tie},
            parent::Parent,
            plan_buffer::{NewPlanBuffer, PlanBufferPatch},
            plan_delay::{NewPlanDelay, PlanDelayPatch},
            task::{Allocation, NewTask, PersistentState, Status, TaskPatch, Worker},
            task_group::{NewTaskGroup, TaskGroupPatch},
        },
        plan::PlanSchedulerDataPatch,
        plan_update::PlanUpdate,
        resources::{
            affinity::{AffinityPatch, NewAffinity},
            data_block::{BlockContent, NewDataBlock, TodoItem},
            target::{NewTarget, TargetPatch},
            user::NewPlanUser,
        },
    },
    requirements::{
        block::{Block, BlockKind},
        spec::{Access, Member, Place, State, Who},
        timeline::{EventPatch, EventUpdate, NewEvent},
        update::{
            GroupPatch, LevelPatch, NewGroup, NewLevel, NewRequirement, RequirementPatch, Scope,
            SpecTenantUpdate, SpecUpdate,
        },
    },
};
// }}}

/// One topic: its name, a line on it for the list, and what it says
struct Topic {
    name: String,
    about: String,
    text: String,
}

/// The list of topics without one, or the topic named, compared without case
pub fn help(topic: Option<&str>) -> Result<Value, String> {
    let topics = topics();
    let Some(asked) = topic.map(str::trim).filter(|t| !t.is_empty()) else {
        let listed: Vec<Value> = topics
            .iter()
            .map(|t| json!({ "topic": t.name, "about": t.about }))
            .collect();
        return Ok(json!({ "topics": listed }));
    };
    match topics.iter().find(|t| t.name.eq_ignore_ascii_case(asked)) {
        Some(t) => Ok(json!({ "topic": t.name, "text": t.text })),
        None => {
            let names: Vec<&str> = topics.iter().map(|t| t.name.as_str()).collect();
            Err(format!(
                "There is no topic {asked:?}. There are: {}",
                names.join(", ")
            ))
        }
    }
}

fn topics() -> Vec<Topic> {
    let mut all = vec![
        Topic {
            name: "updates".to_string(),
            about: "How apply_update takes an update, and every kind there is".to_string(),
            text: UPDATES.to_string(),
        },
        Topic {
            name: "scheduling".to_string(),
            about: "How the server schedules: working days, hours, levelling, priorities, \
                constraints, and reading settled dates"
                .to_string(),
            text: SCHEDULING.to_string(),
        },
        Topic {
            name: "statuses".to_string(),
            about: "What each status of a task, milestone and requirement means and sets"
                .to_string(),
            text: STATUSES.to_string(),
        },
    ];
    all.extend(plan_kinds());
    all.extend(spec_kinds());
    all
}

// texts {{{
const UPDATES: &str = "\
apply_update makes any update the web page can, checked the same way. Use the tools named for a \
task first: apply_update takes ids only, as read_plan and read_spec give them.

Give `update`, one update, or `updates`, a list made in order, all or none. With dry_run a list is \
tried together, so a dry run can show what a change leads to. Something one update adds can be \
named in a later one by the id given for it in the add, which the server replaces with the real \
one; any id will do for something new.

An update is an object with one key, its kind. A plan's are sent as \
{\"Plan\": {\"Update\": [plan id, {kind: ...}]}}, a spec's as \
{\"Spec\": {\"Update\": [spec id, {kind: ...}]}}. Most kinds are a Crud: {\"Add\": {...}}, \
{\"Update\": {...}} naming only the fields that change beside the id, or {\"Remove\": id}.

The kinds of a plan, each a topic of its own: Plan.Task, Plan.TaskGroup, Plan.Milestone, \
Plan.PlanBuffer, Plan.PlanDelay, Plan.User, Plan.Group, Plan.Target, Plan.Affinity, \
Plan.AffinityRules, Plan.Data, Plan.Describe, Plan.Availability, Plan.SchedulerData, Plan.Public, \
Plan.OwnHours, Plan.ResetHours.

The kinds of a spec: Spec.Rename, Spec.Describe, Spec.Access, Spec.Bin, Spec.Level, Spec.Group, \
Spec.Requirement, Spec.Move, Spec.Evidence, Spec.State, Spec.Pin, Spec.Event.

The tenant's own kinds, which take the same shape as the web page sends: User, UserGroup, \
Availability, DefaultSchedule, Favourite, Plan (Add, Remove), Tag, Rename, SetTimeZone, Spec \
(Add, Remove), SpecFavourite and Descriptor.

A refused update says what was wrong and where, and changes nothing.";

const SCHEDULING: &str = "\
The server schedules every plan together, as people work across plans, shortly after each change. \
Every write's result says what it moved in `dates`, or, if the schedule had not taken it in within \
a few seconds, says so and gives the write's seq. read_plan with after_seq waits until the dates \
take in that write.

Dates: durations are working days. A task's end, as read_plan and dates give it, is the day after \
its last day. A milestone is on the last day of what it depends on, never before today. Work that \
has not started can start today.

Working days and hours: each person has their own availability, made of rules (a weekly pattern, \
days overridden, holidays). A plan works on the tenant's default hours, or its own (Plan.OwnHours). \
A task counts a day only when every worker has their hours on it and its affinities allow it; \
days nobody can work it, as weekends, may fall inside a task, days other work holds its people \
may not, so a task is worked in one run.

Workers: each of a task's workers takes their hours, 1 to 8 a day, on every day of it. A worker is \
a person; tags, meaning anyone in the plan, or in a group, who has all the tags; or the \
placeholder, always free on the plan's default hours. A task nobody works takes its days alone.

Levelling: nobody is booked past their hours, so tasks that share people queue. The search puts \
first what makes goals least late: work in progress, then targets and the plan's end, counting \
priorities. A target (Plan.Target) is an item brought as early as it can be; its priority, plus \
the plan's own (Plan.SchedulerData), counts as days late, so a higher one goes first.

Constraints: a task or group may not start before (Earliest), finish after (Latest), or is held to \
(Fixed) a date, for its first or its last day; a milestone's is for its one day. Nothing is left \
out to keep a constraint: an item that cannot keep one is placed as near as it can, and listed as \
breaking it, with how many days of that could have been avoided.

Milestones tied to a spec's event are reached only once the event is completed, and keep the \
order of the events across plans.

What cannot be placed is listed with why: nobody can work it, its workers have no hours, it needs \
more people than there are, or what it depends on cannot be placed. Dropped tasks are not placed, \
and what depends on them starts where it would have.";

const STATUSES: &str = "\
A task's status, set with edit_task's status:
- NotStarted: not begun. Clears its actual start and end; it is scheduled from today on.
- InProgress: started. Sets its actual start to today unless it has one, and clears its end. It \
starts on its actual start whatever it depends on, holds its people's hours every day up to today \
(so it can run past its duration), then the days it has left. It is placed before work not started.
- OnHold: paused. Ends it today unless it has an end. Like a completed task it stays on the days \
it was worked and holds no more hours, until it is started again.
- Completed: done. Sets its actual start, if it had none, and its end to today. It stays on the \
days it was worked and holds no more hours.
- Dropped: not to be done. It is not scheduled, and what depends on it starts where it would have. \
It is hidden from the plan page unless asked for.
Putting a task back to NotStarted clears both dates; starting it again begins it today.

A milestone's status follows what it depends on: Completed once all of that is done, InProgress \
once any of it has started, else NotStarted. A milestone tied to an event is reached only once the \
event is completed.

A requirement's state (Spec.State): Open, Completed or Dropped.";
// }}}

// kinds {{{
/// Ids that read as what they stand for
fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap_or_default()
}

/// A topic for a kind: `about`, then each example as JSON
fn kind(name: &str, about: &str, examples: Vec<(&str, TenantUpdateType)>) -> Topic {
    let mut text = format!("{name}: {about}\n\nExamples:\n");
    for (what, update) in examples {
        let update = serde_json::to_string(&update).unwrap_or_default();
        text.push_str(&format!("- {what}:\n  {update}\n"));
    }
    Topic {
        name: name.to_string(),
        about: about.lines().next().unwrap_or_default().to_string(),
        text,
    }
}

/// The fields an update of a kind takes, from its patch as JSON
fn fields(patch: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(patch).unwrap_or_default();
    let names: Vec<&str> = value
        .as_object()
        .map(|o| o.keys().map(String::as_str).collect())
        .unwrap_or_default();
    names.join(", ")
}

fn plan_kinds() -> Vec<Topic> {
    let plan = ShortId::try_from("PLANid01".to_string()).unwrap_or_default();
    let spec = ShortId::try_from("SPECid01".to_string()).unwrap_or_default();
    let p = |u: PlanUpdate| TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(u)));
    let held = NodeConstraint {
        constraint: TimeConstraint::Latest(day("2027-03-31")),
        end: NodeEnd::End,
    };
    vec![
        kind(
            "Plan.Task",
            &format!(
                "a task of a plan. An update takes {}; status and its actual dates are in \
                 persistent_state, see the statuses topic.",
                fields(&TaskPatch::default())
            ),
            vec![
                (
                    "Add a task at the top of a plan",
                    p(PlanUpdate::Task(Crud::Add(NewTask {
                        id: Uuid::nil(),
                        name: "Write the report".to_string(),
                        parent: Parent::Plan,
                    }))),
                ),
                (
                    "Give it 5 working days after another task, worked by a person 6 hours a day, \
                     finishing by a date",
                    p(PlanUpdate::Task(Crud::Update(TaskPatch {
                        id: id(1),
                        duration: Some(5),
                        dependencies: Some(vec![PlanNode::Task(id(2))]),
                        allocations: Some(vec![Allocation::new(Worker::User(id(3)), 6)]),
                        time_constraint: Some(held),
                        ..Default::default()
                    }))),
                ),
                (
                    "Start it",
                    p(PlanUpdate::Task(Crud::Update(TaskPatch {
                        id: id(1),
                        persistent_state: Some(PersistentState {
                            status: Status::InProgress,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }))),
                ),
                ("Remove it", p(PlanUpdate::Task(Crud::Remove(id(1))))),
            ],
        ),
        kind(
            "Plan.TaskGroup",
            &format!(
                "a task group, which holds tasks, milestones and groups and spans them. An update \
                 takes {}.",
                fields(&TaskGroupPatch::default())
            ),
            vec![
                (
                    "Add a group inside another",
                    p(PlanUpdate::TaskGroup(Crud::Add(NewTaskGroup {
                        id: Uuid::nil(),
                        name: "Chassis".to_string(),
                        parent: Parent::Node(id(4)),
                    }))),
                ),
                (
                    "Make everything in it wait for a milestone",
                    p(PlanUpdate::TaskGroup(Crud::Update(TaskGroupPatch {
                        id: id(4),
                        dependencies: Some(vec![PlanNode::Milestone(id(5))]),
                        ..Default::default()
                    }))),
                ),
            ],
        ),
        kind(
            "Plan.Milestone",
            &format!(
                "a milestone, one day reached once what it depends on is done. An update takes \
                 {}, and tie, an event of a spec it waits for, or null to untie it.",
                fields(&MilestonePatch::default())
            ),
            vec![
                (
                    "Add a milestone",
                    p(PlanUpdate::Milestone(Crud::Add(NewMilestone {
                        id: Uuid::nil(),
                        name: "Rolled out".to_string(),
                        parent: Parent::Plan,
                        shared_from: None,
                    }))),
                ),
                (
                    "Reach it after a group, by a date",
                    p(PlanUpdate::Milestone(Crud::Update(MilestonePatch {
                        id: id(5),
                        dependencies: Some(vec![PlanNode::TaskGroup(id(4))]),
                        time_constraint: Some(TimeConstraint::Latest(day("2027-03-31"))),
                        ..Default::default()
                    }))),
                ),
                (
                    "Tie it to an event of a spec's timeline",
                    p(PlanUpdate::Milestone(Crud::Update(MilestonePatch {
                        id: id(5),
                        tie: Some(Some(Tie {
                            spec,
                            event: id(6),
                            name: String::new(),
                        })),
                        ..Default::default()
                    }))),
                ),
            ],
        ),
        kind(
            "Plan.PlanBuffer",
            &format!(
                "a buffer: days kept free before what depends on it, to absorb slips. An update \
                 takes {}, and set_start_day to pin its start.",
                fields(&PlanBufferPatch::default())
            ),
            vec![(
                "Add a buffer of 5 days",
                p(PlanUpdate::PlanBuffer(Crud::Add(NewPlanBuffer {
                    id: Uuid::nil(),
                    name: Some("Contingency".to_string()),
                    parent: Parent::Plan,
                    duration: 5,
                }))),
            )],
        ),
        kind(
            "Plan.PlanDelay",
            &format!(
                "a delay: days that pass with no work, as for paint to dry. An update takes {}.",
                fields(&PlanDelayPatch::default())
            ),
            vec![(
                "Add a delay of 3 days",
                p(PlanUpdate::PlanDelay(Crud::Add(NewPlanDelay {
                    id: Uuid::nil(),
                    name: Some("Curing".to_string()),
                    parent: Parent::Plan,
                    duration: 3,
                }))),
            )],
        ),
        kind(
            "Plan.User",
            "a person of the plan, who can then work its tasks. Remove takes the person's id.",
            vec![
                (
                    "Add a person to the plan",
                    p(PlanUpdate::User(Crud::Add(NewPlanUser { id: id(3) }))),
                ),
                ("Take them out", p(PlanUpdate::User(Crud::Remove(id(3))))),
            ],
        ),
        kind(
            "Plan.Group",
            "takes in one of the tenant's groups of people, and those of the groups below it, or \
             stops: [group id, true or false].",
            vec![("Take in a group", p(PlanUpdate::Group(id(7), true)))],
        ),
        kind(
            "Plan.Target",
            "an item the scheduler brings as early as it can, with a priority that counts as days \
             late: a higher one goes first. See the scheduling topic.",
            vec![
                (
                    "Make a milestone a target",
                    p(PlanUpdate::Target(Crud::Add(NewTarget {
                        id: Uuid::nil(),
                        node: PlanNode::Milestone(id(5)),
                        priority: 0,
                    }))),
                ),
                (
                    "Raise its priority",
                    p(PlanUpdate::Target(Crud::Update(TargetPatch {
                        id: id(8),
                        priority: Some(10),
                        ..Default::default()
                    }))),
                ),
            ],
        ),
        kind(
            "Plan.Affinity",
            "a named set of days some tasks are worked on, its days set by Plan.AffinityRules.",
            vec![
                (
                    "Add an affinity",
                    p(PlanUpdate::Affinity(Crud::Add(NewAffinity {
                        id: Uuid::nil(),
                        name: "Lab days".to_string(),
                    }))),
                ),
                (
                    "Rename it",
                    p(PlanUpdate::Affinity(Crud::Update(AffinityPatch {
                        id: id(9),
                        name: Some("Test lab days".to_string()),
                    }))),
                ),
            ],
        ),
        kind(
            "Plan.AffinityRules",
            "the days of an affinity, as rules: [affinity id, {\"Rule\": crud of a rule}]. A \
             rule's kind is Weekly, Override, Holiday or ResetWeekly.",
            vec![(
                "Take a week out of an affinity",
                p(PlanUpdate::AffinityRules(
                    id(9),
                    RuleSetUpdate::Rule(Crud::Add(NewRule {
                        id: Uuid::nil(),
                        start_day: day("2027-01-04"),
                        stop_day: Some(day("2027-01-08")),
                        kind: RuleKind::Holiday,
                        name: "Lab closed".to_string(),
                    })),
                )),
            )],
        ),
        kind(
            "Plan.Data",
            "data blocks on a task, milestone or task group, as to-do lists, links or a budget: \
             [item, crud of a block].",
            vec![(
                "Add a to-do list to a task",
                p(PlanUpdate::Data(
                    PlanNode::Task(id(1)),
                    Crud::Add(NewDataBlock {
                        id: Uuid::nil(),
                        title: "Checks".to_string(),
                        content: BlockContent::TodoList(vec![TodoItem {
                            id: Uuid::nil(),
                            text: "Torque the wheels".to_string(),
                            done: false,
                        }]),
                    }),
                )),
            )],
        ),
        kind(
            "Plan.Describe",
            "the description of a task, milestone or task group, in markdown, or null to clear \
             it. add_task, edit_task and the milestone and group tools take description too.",
            vec![(
                "Describe a task",
                p(PlanUpdate::Describe(
                    PlanNode::Task(id(1)),
                    Some("What the report covers, and **who** reads it.".to_string()),
                )),
            )],
        ),
        kind(
            "Plan.Availability",
            "the plan's own hours, as rules, used when it has its own (Plan.OwnHours). A rule's \
             kind is Weekly, Override, Holiday or ResetWeekly.",
            vec![(
                "Close the plan for a week",
                p(PlanUpdate::Availability(RuleSetUpdate::Rule(Crud::Add(
                    NewRule {
                        id: Uuid::nil(),
                        start_day: day("2026-12-28"),
                        stop_day: Some(day("2027-01-01")),
                        kind: RuleKind::Holiday,
                        name: "Shutdown".to_string(),
                    },
                )))),
            )],
        ),
        kind(
            "Plan.SchedulerData",
            &format!(
                "the plan's priority, added to each target's, and what new tasks get by default. \
                 Takes {}.",
                fields(&PlanSchedulerDataPatch {
                    default_dependencies: Some(vec![]),
                    default_dependents: Some(vec![]),
                    default_group: Some(None),
                    default_worker: Some(Default::default()),
                    ..Default::default()
                })
            ),
            vec![(
                "Put the plan ahead of others",
                p(PlanUpdate::SchedulerData(PlanSchedulerDataPatch {
                    priority: Some(5),
                    ..Default::default()
                })),
            )],
        ),
        kind(
            "Plan.Public",
            "shows the plan to everyone in the tenant (true), or only to its people (false).",
            vec![("Show it to everyone", p(PlanUpdate::Public(true)))],
        ),
        kind(
            "Plan.OwnHours",
            "uses the plan's own hours (true), or the tenant's (false), keeping its own for later.",
            vec![("Use its own hours", p(PlanUpdate::OwnHours(true)))],
        ),
        kind(
            "Plan.ResetHours",
            "replaces the plan's own hours with a copy of the tenant's.",
            vec![("Reset them", p(PlanUpdate::ResetHours))],
        ),
    ]
}

fn spec_kinds() -> Vec<Topic> {
    let spec = ShortId::try_from("SPECid01".to_string()).unwrap_or_default();
    let s = |u: SpecUpdate| TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(u)));
    let level = Place {
        level: id(20),
        group: None,
    };
    vec![
        kind(
            "Spec.Rename",
            "renames the spec.",
            vec![("Rename it", s(SpecUpdate::Rename("Rover".to_string())))],
        ),
        kind(
            "Spec.Describe",
            "the spec's description, in markdown.",
            vec![(
                "Describe it",
                s(SpecUpdate::Describe("What the rover must do.".to_string())),
            )],
        ),
        kind(
            "Spec.Access",
            "who in the tenant sees the spec: Private (its people), ReadOnly or Public.",
            vec![(
                "Let everyone read it",
                s(SpecUpdate::Access(Access::ReadOnly)),
            )],
        ),
        kind(
            "Spec.Bin",
            "puts a person or group among the editors of the spec, a level or a group, or among \
             the viewers of the spec as a whole, or takes them out.",
            vec![(
                "Make a person an editor of the spec",
                s(SpecUpdate::Bin {
                    scope: Scope::Spec,
                    editors: true,
                    who: Who::User(id(3)),
                    present: true,
                }),
            )],
        ),
        kind(
            "Spec.Level",
            &format!(
                "a level of requirements, as stakeholder or system needs, whose prefix starts its \
                 keys. An update takes {}.",
                fields(&LevelPatch {
                    after: Some(None),
                    ..Default::default()
                })
            ),
            vec![(
                "Add a level below another",
                s(SpecUpdate::Level(Crud::Add(NewLevel {
                    id: Uuid::nil(),
                    name: "System".to_string(),
                    prefix: "SYS".to_string(),
                    after: Some(id(21)),
                }))),
            )],
        ),
        kind(
            "Spec.Group",
            &format!(
                "a group of requirements on a level, which nests. An update takes {}.",
                fields(&GroupPatch::default())
            ),
            vec![(
                "Add a group at the top of a level",
                s(SpecUpdate::Group(Crud::Add(NewGroup {
                    id: Uuid::nil(),
                    name: "Power".to_string(),
                    place: level,
                    after: None,
                }))),
            )],
        ),
        kind(
            "Spec.Requirement",
            &format!(
                "a requirement. An update takes {}, and owner, a person or null; links replaces \
                 the requirements and groups below that it links down to.",
                fields(&RequirementPatch::default())
            ),
            vec![
                (
                    "Add a requirement at the top of a level",
                    s(SpecUpdate::Requirement(Crud::Add(NewRequirement {
                        id: Uuid::nil(),
                        statement: "The rover shall cross the crater".to_string(),
                        document: String::new(),
                        place: level,
                        after: None,
                    }))),
                ),
                (
                    "Change its statement, and link it down to a requirement below",
                    s(SpecUpdate::Requirement(Crud::Update(RequirementPatch {
                        id: id(22),
                        statement: Some("The rover shall cross every crater".to_string()),
                        links: Some(vec![Member::Requirement(id(23))]),
                        ..Default::default()
                    }))),
                ),
            ],
        ),
        kind(
            "Spec.Move",
            "moves items, in the order given, to a place after an item there, first for none.",
            vec![(
                "Move a requirement to the top of a group",
                s(SpecUpdate::Move {
                    items: vec![Member::Requirement(id(22))],
                    to: Place {
                        level: id(20),
                        group: Some(id(24)),
                    },
                    after: None,
                }),
            )],
        ),
        kind(
            "Spec.Evidence",
            "what shows a requirement complete, replacing what it had: [requirement id, blocks].",
            vec![(
                "Record a test report",
                s(SpecUpdate::Evidence(
                    id(22),
                    vec![Block {
                        id: Uuid::nil(),
                        name: "Test report".to_string(),
                        kind: BlockKind::Document("Crossed on 2026-11-02.".to_string()),
                    }],
                )),
            )],
        ),
        kind(
            "Spec.State",
            "completes, drops or reopens a requirement: [requirement id, Open, Completed or \
             Dropped].",
            vec![(
                "Complete it",
                s(SpecUpdate::State(id(22), State::Completed)),
            )],
        ),
        kind(
            "Spec.Pin",
            "pins a descriptor of people for the whole spec, or unpins it: [descriptor, true or \
             false].",
            vec![("Pin one", s(SpecUpdate::Pin("Owner".to_string(), true)))],
        ),
        kind(
            "Spec.Event",
            "an event of the spec's timeline, as a review or baseline: Add, Update, Remove, Sign, \
             Unsign, Complete, Item (a review item), and Stage and Unstage, which keep an update \
             to be made when the event is completed. add_event, edit_event, sign_off_event and \
             complete_event cover most of it.",
            vec![
                (
                    "Add an event after another",
                    s(SpecUpdate::Event(EventUpdate::Add(NewEvent {
                        id: Uuid::nil(),
                        name: "PDR".to_string(),
                        icon: String::new(),
                        after: Some(id(25)),
                        amends: None,
                    }))),
                ),
                (
                    "Give it a target date",
                    s(SpecUpdate::Event(EventUpdate::Update(EventPatch {
                        id: id(26),
                        target: Some(Some(day("2027-02-15"))),
                        ..Default::default()
                    }))),
                ),
                (
                    "Sign it off",
                    s(SpecUpdate::Event(EventUpdate::Sign(id(26)))),
                ),
            ],
        ),
    ]
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    /// Every example is an update the server reads back as itself
    #[test]
    fn every_example_is_an_update_the_server_takes() {
        for topic in topics() {
            for line in topic.text.lines().filter(|l| l.starts_with("  {")) {
                let parsed = serde_json::from_str::<TenantUpdateType>(line.trim());
                assert!(parsed.is_ok(), "{}: {line}: {:?}", topic.name, parsed.err());
            }
        }
    }

    #[test]
    fn topics_have_one_name_each() {
        let mut names: Vec<String> = topics()
            .into_iter()
            .map(|t| t.name.to_lowercase())
            .collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
// }}}
