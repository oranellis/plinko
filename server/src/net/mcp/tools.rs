//! Tools the size of a task: each takes names as well as ids, finds what they name in what the
//! token's user sees, and makes the updates the web page would, in order, all or none. Also the
//! outlines `read_plan` and `read_spec` give, which name everything these take.

// modules {{{
use chrono::NaiveDate;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    common::{
        crud::Crud,
        dates::{NodeConstraint, NodeEnd, TimeConstraint},
        short_id::ShortId,
    },
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdateType},
    },
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{MilestonePatch, NewMilestone, Tie},
            parent::Parent,
            task::{Allocation, Assignee, NewTask, TaskPatch, Worker},
            task_group::{NewTaskGroup, TaskGroupPatch},
        },
        plan::{NewPlan, Plan},
        plan_update::PlanUpdate,
    },
    requirements::{
        spec::{Access, Member, Place, Spec, State},
        timeline::{EventPatch, EventUpdate, NewEvent},
        update::{
            LevelPatch, NewGroup, NewLevel, NewRequirement, NewSpec, RequirementPatch,
            SpecTenantUpdate, SpecUpdate,
        },
    },
    scheduler::state::TenantVolatileState,
};
// }}}

type Built = Result<Vec<TenantUpdateType>, String>;

/// A tool that changes something
pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// The properties of its input, `dry_run` added to them
    properties: fn() -> Value,
    required: &'static [&'static str],
    pub destructive: bool,
    build: fn(&Tenant, &Value) -> Built,
}

// impl Tool {{{
impl Tool {
    pub fn listed(&self) -> Value {
        let mut properties = (self.properties)();
        properties["dry_run"] = json!({
            "type": "boolean",
            "description": "Check it and say what it would change, changing nothing",
            "default": false,
        });
        properties["with_dates"] = json!({
            "type": "boolean",
            "description": super::WITH_DATES,
        });
        properties["details"] = json!({
            "type": "boolean",
            "description": "Also list every field of the tenant that changes, by path",
        });
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": self.required,
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": self.destructive,
            },
        })
    }

    /// The updates it makes of `input`, naming things in `tenant`
    pub fn build(&self, tenant: &Tenant, input: &Value) -> Built {
        for field in self.required {
            if input.get(*field).is_none_or(Value::is_null) {
                return Err(format!("{} needs {field}", self.name));
            }
        }
        (self.build)(tenant, input)
    }
}

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}
// }}}

// inputs {{{
fn text(input: &Value, field: &str) -> Result<String, String> {
    match input.get(field) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(other) => Err(format!("{field} is text, not {other}")),
        None => Err(format!("{field} is needed")),
    }
}

fn maybe_text(input: &Value, field: &str) -> Result<Option<String>, String> {
    match input.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => text(input, field).map(Some),
    }
}

fn texts(input: &Value, field: &str) -> Result<Option<Vec<String>>, String> {
    match input.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{field} is a list of names or ids, not {v}"))
            })
            .collect::<Result<_, _>>()
            .map(Some),
        Some(Value::String(one)) => Ok(Some(vec![one.clone()])),
        Some(other) => Err(format!("{field} is a list of names or ids, not {other}")),
    }
}

fn number(input: &Value, field: &str) -> Result<Option<u64>, String> {
    match input.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{field} is a whole number, not {v}")),
    }
}

fn flag(input: &Value, field: &str) -> bool {
    input.get(field).and_then(Value::as_bool).unwrap_or(false)
}

fn date(text: &str, field: &str) -> Result<NaiveDate, String> {
    text.parse()
        .map_err(|_| format!("{field} is a date as 2026-03-31, not {text:?}"))
}

/// One of an enum's variants, by its name
fn variant<T: DeserializeOwned>(
    input: &Value,
    field: &str,
    names: &[&str],
) -> Result<Option<T>, String> {
    match input.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|_| format!("{field} is one of {}, not {v}", names.join(", "))),
    }
}

/// `constraint`: a kind, a date for all but None, and for a task or group the end it holds
fn constraint(input: &Value) -> Result<Option<NodeConstraint>, String> {
    let Some(asked) = input.get("constraint").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let kind = asked.get("kind").and_then(Value::as_str).unwrap_or("None");
    let day = || {
        let said = asked
            .get("date")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("constraint {kind} needs a date"))?;
        date(said, "constraint.date")
    };
    let constraint = match kind {
        "None" => TimeConstraint::None,
        "Earliest" => TimeConstraint::Earliest(day()?),
        "Latest" => TimeConstraint::Latest(day()?),
        "Fixed" => TimeConstraint::Fixed(day()?),
        other => {
            return Err(format!(
                "constraint.kind is None, Earliest, Latest or Fixed, not {other:?}"
            ));
        }
    };
    let end = match asked.get("of").and_then(Value::as_str) {
        None | Some("Start") => NodeEnd::Start,
        Some("End") => NodeEnd::End,
        Some(other) => return Err(format!("constraint.of is Start or End, not {other:?}")),
    };
    Ok(Some(NodeConstraint { constraint, end }))
}

fn constraint_schema(with_end: bool) -> Value {
    let mut properties = json!({
        "kind": {
            "enum": ["None", "Earliest", "Latest", "Fixed"],
            "description": "Earliest: not before the date. Latest: not after it. Fixed: on it. \
                None: no constraint, taking off any it had, and needs no date.",
        },
        "date": { "type": "string", "format": "date" },
    });
    if with_end {
        properties["of"] = json!({
            "enum": ["Start", "End"],
            "description": "Which day the date holds: Start, its first day (the default), or \
                End, its last day",
        });
    }
    json!({
        "type": "object",
        "description": "A date it may not start before (Earliest), finish after (Latest), or \
            is held to (Fixed); None takes it off",
        "properties": properties,
    })
}
// }}}

// finding {{{
/// The one thing `asked` names, by id or name, names compared without case, among `all`, each
/// with its id and the names it goes by
fn pick<K: Copy>(kind: &str, all: Vec<(K, String, Vec<String>)>, asked: &str) -> Result<K, String> {
    let asked = asked.trim();
    if let Some((key, ..)) = all.iter().find(|(_, id, _)| id == asked) {
        return Ok(*key);
    }
    let named: Vec<&(K, String, Vec<String>)> = all
        .iter()
        .filter(|(_, _, names)| names.iter().any(|n| n.eq_ignore_ascii_case(asked)))
        .collect();
    match named.as_slice() {
        [(key, ..)] => Ok(*key),
        [] => {
            let mut there: Vec<&str> = all
                .iter()
                .filter_map(|(_, _, names)| names.first().map(String::as_str))
                .collect();
            there.sort_unstable();
            let listed = match there.len() {
                0 => "There are none".to_string(),
                n if n > 40 => format!("There are {n}, among them {}", there[..40].join(", ")),
                _ => format!("There are: {}", there.join(", ")),
            };
            Err(format!("There is no {kind} {asked:?}. {listed}"))
        }
        many => {
            let ids: Vec<&str> = many.iter().map(|(_, id, _)| id.as_str()).collect();
            Err(format!(
                "{} {kind}s go by {asked:?}; name one by id: {}",
                many.len(),
                ids.join(", ")
            ))
        }
    }
}

fn plan<'a>(t: &'a Tenant, asked: &str) -> Result<(ShortId, &'a Plan), String> {
    let all = t
        .plans()
        .iter()
        .map(|(id, p)| (*id, id.to_string(), vec![p.name().to_string()]))
        .collect();
    let id = pick("plan", all, asked)?;
    Ok((id, &t.plans()[&id]))
}

fn spec<'a>(t: &'a Tenant, asked: &str) -> Result<(ShortId, &'a Spec), String> {
    let all = t
        .specs()
        .iter()
        .map(|(id, s)| (*id, id.to_string(), vec![s.name().to_string()]))
        .collect();
    let id = pick("spec", all, asked)?;
    Ok((id, &t.specs()[&id]))
}

fn person(t: &Tenant, asked: &str) -> Result<Uuid, String> {
    let all = t
        .users()
        .iter()
        .map(|(id, u)| {
            (
                *id,
                id.to_string(),
                vec![u.name().to_string(), u.email().to_string()],
            )
        })
        .collect();
    pick("person", all, asked)
}

/// Any item of a plan, of the kinds `kinds` lists, or all of them for none
fn node(plan: &Plan, asked: &str, kinds: &[&str]) -> Result<PlanNode, String> {
    let wants = |k: &str| kinds.is_empty() || kinds.contains(&k);
    let mut all = Vec::new();
    let entry =
        |node: PlanNode, id: &Uuid, name: &str| (node, id.to_string(), vec![name.to_string()]);
    if wants("task") {
        all.extend(
            plan.tasks()
                .iter()
                .map(|(id, i)| entry(PlanNode::Task(*id), id, i.name())),
        );
    }
    if wants("milestone") {
        all.extend(
            plan.milestones()
                .iter()
                .map(|(id, i)| entry(PlanNode::Milestone(*id), id, i.name())),
        );
    }
    if wants("task group") {
        all.extend(
            plan.task_groups()
                .iter()
                .map(|(id, i)| entry(PlanNode::TaskGroup(*id), id, i.name())),
        );
    }
    if kinds.is_empty() {
        all.extend(
            plan.plan_buffers()
                .keys()
                .map(|id| (PlanNode::PlanBuffer(*id), id.to_string(), vec![])),
        );
        all.extend(
            plan.plan_delays()
                .keys()
                .map(|id| (PlanNode::PlanDelay(*id), id.to_string(), vec![])),
        );
    }
    let kind = match kinds {
        [one] => *one,
        _ => "item",
    };
    pick(&format!("{kind} in {}", plan.name()), all, asked)
}

fn node_id(node: PlanNode) -> Uuid {
    match node {
        PlanNode::Task(id)
        | PlanNode::Milestone(id)
        | PlanNode::PlanBuffer(id)
        | PlanNode::PlanDelay(id)
        | PlanNode::TaskGroup(id) => id,
    }
}

fn nodes(plan: &Plan, asked: &[String]) -> Result<Vec<PlanNode>, String> {
    asked.iter().map(|a| node(plan, a, &[])).collect()
}

/// Where in the plan: in a task group, or at its top
fn parent(plan: &Plan, input: &Value) -> Result<Option<Parent>, String> {
    match input.get("group") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.is_empty() => Ok(Some(Parent::Plan)),
        Some(_) => {
            let asked = text(input, "group")?;
            Ok(Some(Parent::Node(node_id(node(
                plan,
                &asked,
                &["task group"],
            )?))))
        }
    }
}

fn level(spec: &Spec, asked: &str) -> Result<Uuid, String> {
    let all = spec
        .levels()
        .iter()
        .map(|l| {
            (
                l.id(),
                l.id().to_string(),
                vec![l.name().to_string(), l.prefix().to_string()],
            )
        })
        .collect();
    pick(&format!("level in {}", spec.name()), all, asked)
}

fn requirement(spec: &Spec, asked: &str) -> Result<Uuid, String> {
    let all = spec
        .requirements()
        .values()
        .map(|r| {
            (
                r.id(),
                r.id().to_string(),
                vec![r.key().to_string(), r.statement().to_string()],
            )
        })
        .collect();
    pick(&format!("requirement in {}", spec.name()), all, asked)
}

/// A requirement, by id, key or statement, or a group, by id or name
fn member(spec: &Spec, asked: &str) -> Result<Member, String> {
    let requirements = spec.requirements().values().map(|r| {
        let names = vec![r.key().to_string(), r.statement().to_string()];
        (Member::Requirement(r.id()), r.id().to_string(), names)
    });
    let groups = spec.groups().values().map(|g| {
        (
            Member::Group(g.id()),
            g.id().to_string(),
            vec![g.name().to_string()],
        )
    });
    let all = requirements.chain(groups).collect();
    pick(
        &format!("requirement or group in {}", spec.name()),
        all,
        asked,
    )
}

fn spec_group(spec: &Spec, asked: &str) -> Result<Uuid, String> {
    let all = spec
        .groups()
        .values()
        .map(|g| (g.id(), g.id().to_string(), vec![g.name().to_string()]))
        .collect();
    pick(&format!("group in {}", spec.name()), all, asked)
}

fn event(spec: &Spec, asked: &str) -> Result<Uuid, String> {
    let all = spec
        .events()
        .iter()
        .map(|e| (e.id(), e.id().to_string(), vec![e.name().to_string()]))
        .collect();
    pick(&format!("event of {}", spec.name()), all, asked)
}

/// Where a new requirement or group goes: in `group`, or else at the top of `level`
fn place(spec: &Spec, input: &Value) -> Result<Place, String> {
    if let Some(group) = maybe_text(input, "group")? {
        let id = spec_group(spec, &group)?;
        return Ok(Place {
            level: spec.groups()[&id].place().level,
            group: Some(id),
        });
    }
    let Some(asked) = maybe_text(input, "level")? else {
        return Err("Say which level it goes in, or which group".to_string());
    };
    Ok(Place {
        level: level(spec, &asked)?,
        group: None,
    })
}
// }}}

// making updates {{{
/// The update that describes `node` as the input's `description` says, if it says
fn describe(
    plan: ShortId,
    node: PlanNode,
    input: &Value,
) -> Result<Option<TenantUpdateType>, String> {
    let text = maybe_text(input, "description")?;
    Ok(text.map(|text| to_plan(plan, PlanUpdate::Describe(node, Some(text)))))
}

fn to_plan(plan: ShortId, update: PlanUpdate) -> TenantUpdateType {
    TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)))
}

/// A spec update, kept on an event until it is completed if the input names one in `on_event`
fn to_spec(spec: &Spec, input: &Value, update: SpecUpdate) -> Result<TenantUpdateType, String> {
    let update = match maybe_text(input, "on_event")? {
        Some(asked) => SpecUpdate::Event(EventUpdate::Stage {
            event: event(spec, &asked)?,
            id: Uuid::new_v4(),
            update: Box::new(update),
        }),
        None => update,
    };
    Ok(TenantUpdateType::Spec(SpecTenantUpdate::Update(
        *spec.id(),
        Box::new(update),
    )))
}

fn workers(t: &Tenant, input: &Value) -> Result<Option<Vec<Allocation>>, String> {
    let Some(asked) = input.get("workers").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(asked) = asked.as_array() else {
        return Err("workers is a list, as [{\"who\": \"Ada\", \"hours\": 8}]".to_string());
    };
    asked
        .iter()
        .map(|w| {
            let who = w
                .get("who")
                .and_then(Value::as_str)
                .ok_or("Each of workers says who: a person or \"placeholder\"")?;
            let hours = w.get("hours").and_then(Value::as_u64).unwrap_or(8).min(8) as u8;
            let worker = match who.to_ascii_lowercase().as_str() {
                "placeholder" => Worker::Placeholder,
                _ => Worker::User(person(t, who)?),
            };
            Ok(Allocation::new(worker, hours))
        })
        .collect::<Result<_, String>>()
        .map(Some)
}
// }}}

// schemas {{{
fn s(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn list(description: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": description })
}

fn on_event() -> Value {
    s(
        "Keep this edit on an open event of the spec, by name or id, to be made when it is \
       completed, instead of making it now",
    )
}

fn description_schema() -> Value {
    s("Its description, in markdown, replacing what it had; \"\" clears it")
}

fn workers_schema() -> Value {
    json!({
        "type": "array",
        "description": "Who works it, replacing who did: each a person (name, email or id) or \
            \"placeholder\", and hours a day, 8 by default",
        "items": {
            "type": "object",
            "properties": {
                "who": { "type": "string" },
                "hours": { "type": "integer", "minimum": 1, "maximum": 8 },
            },
            "required": ["who"],
        },
    })
}
// }}}

// plan tools {{{
fn create_plan(_: &Tenant, input: &Value) -> Built {
    Ok(vec![TenantUpdateType::Plan(PlanTenantUpdate::Add(
        NewPlan {
            id: ShortId::new(),
            name: text(input, "name")?,
            public: flag(input, "public"),
        },
    ))])
}

/// The patch of a task from the fields the input has
fn task_patch(
    t: &Tenant,
    plan: &Plan,
    id: Uuid,
    input: &Value,
    renaming: bool,
) -> Result<TaskPatch, String> {
    let depends = texts(input, "depends_on")?;
    Ok(TaskPatch {
        id,
        name: if renaming {
            maybe_text(input, "name")?
        } else {
            None
        },
        parent: if renaming { parent(plan, input)? } else { None },
        duration: number(input, "duration")?.map(|d| d as u32),
        time_constraint: constraint(input)?,
        dependencies: depends.map(|d| nodes(plan, &d)).transpose()?,
        allocations: workers(t, input)?,
        ..Default::default()
    })
}

fn add_task(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = Uuid::new_v4();
    let new = NewTask {
        id,
        name: text(input, "name")?,
        parent: parent(plan, input)?.unwrap_or_default(),
    };
    let mut updates = vec![to_plan(plan_id, PlanUpdate::Task(Crud::Add(new)))];
    let patch = task_patch(t, plan, id, input, false)?;
    let has_status = input.get("status").is_some_and(|v| !v.is_null());
    if patch.duration.is_some()
        || patch.time_constraint.is_some()
        || patch.dependencies.is_some()
        || patch.allocations.is_some()
        || has_status
    {
        updates.push(to_plan(plan_id, PlanUpdate::Task(Crud::Update(patch))));
    }
    updates.extend(describe(plan_id, PlanNode::Task(id), input)?);
    Ok(updates)
}

fn edit_task(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = node_id(node(plan, &text(input, "task")?, &["task"])?);
    let mut patch = task_patch(t, plan, id, input, true)?;
    let status = variant(
        input,
        "status",
        &["NotStarted", "InProgress", "OnHold", "Completed", "Dropped"],
    )?;
    if let Some(status) = status {
        let was = plan.tasks()[&id].persistent_state();
        patch.persistent_state =
            Some(crate::planner::items::task::PersistentState { status, ..was });
    }
    let mut updates = vec![to_plan(plan_id, PlanUpdate::Task(Crud::Update(patch)))];
    updates.extend(describe(plan_id, PlanNode::Task(id), input)?);
    Ok(updates)
}

fn milestone_patch(
    plan: &Plan,
    id: Uuid,
    input: &Value,
    renaming: bool,
) -> Result<MilestonePatch, String> {
    let depends = texts(input, "depends_on")?;
    Ok(MilestonePatch {
        id,
        name: if renaming {
            maybe_text(input, "name")?
        } else {
            None
        },
        parent: if renaming { parent(plan, input)? } else { None },
        time_constraint: constraint(input)?.map(|c| c.constraint),
        dependencies: depends.map(|d| nodes(plan, &d)).transpose()?,
        ..Default::default()
    })
}

fn add_milestone(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = Uuid::new_v4();
    let new = NewMilestone {
        id,
        name: text(input, "name")?,
        parent: parent(plan, input)?.unwrap_or_default(),
        shared_from: None,
    };
    let mut updates = vec![to_plan(plan_id, PlanUpdate::Milestone(Crud::Add(new)))];
    let patch = milestone_patch(plan, id, input, false)?;
    if patch.time_constraint.is_some() || patch.dependencies.is_some() {
        updates.push(to_plan(plan_id, PlanUpdate::Milestone(Crud::Update(patch))));
    }
    updates.extend(describe(plan_id, PlanNode::Milestone(id), input)?);
    Ok(updates)
}

fn edit_milestone(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = node_id(node(plan, &text(input, "milestone")?, &["milestone"])?);
    let patch = milestone_patch(plan, id, input, true)?;
    let mut updates = vec![to_plan(plan_id, PlanUpdate::Milestone(Crud::Update(patch)))];
    updates.extend(describe(plan_id, PlanNode::Milestone(id), input)?);
    Ok(updates)
}

fn add_task_group(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = Uuid::new_v4();
    let new = NewTaskGroup {
        id,
        name: text(input, "name")?,
        parent: parent(plan, input)?.unwrap_or_default(),
    };
    let mut updates = vec![to_plan(plan_id, PlanUpdate::TaskGroup(Crud::Add(new)))];
    let depends = texts(input, "depends_on")?;
    if depends.is_some() || input.get("constraint").is_some() {
        updates.push(to_plan(
            plan_id,
            PlanUpdate::TaskGroup(Crud::Update(TaskGroupPatch {
                id,
                dependencies: depends.map(|d| nodes(plan, &d)).transpose()?,
                time_constraint: constraint(input)?,
                ..Default::default()
            })),
        ));
    }
    updates.extend(describe(plan_id, PlanNode::TaskGroup(id), input)?);
    Ok(updates)
}

fn edit_task_group(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = node_id(node(plan, &text(input, "task_group")?, &["task group"])?);
    let depends = texts(input, "depends_on")?;
    let mut updates = vec![to_plan(
        plan_id,
        PlanUpdate::TaskGroup(Crud::Update(TaskGroupPatch {
            id,
            name: maybe_text(input, "name")?,
            parent: parent(plan, input)?,
            dependencies: depends.map(|d| nodes(plan, &d)).transpose()?,
            time_constraint: constraint(input)?,
        })),
    )];
    updates.extend(describe(plan_id, PlanNode::TaskGroup(id), input)?);
    Ok(updates)
}

fn remove_plan_item(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let update = match node(plan, &text(input, "item")?, &[])? {
        PlanNode::Task(id) => PlanUpdate::Task(Crud::Remove(id)),
        PlanNode::Milestone(id) => PlanUpdate::Milestone(Crud::Remove(id)),
        PlanNode::TaskGroup(id) => PlanUpdate::TaskGroup(Crud::Remove(id)),
        PlanNode::PlanBuffer(id) => PlanUpdate::PlanBuffer(Crud::Remove(id)),
        PlanNode::PlanDelay(id) => PlanUpdate::PlanDelay(Crud::Remove(id)),
    };
    Ok(vec![to_plan(plan_id, update)])
}

fn tie_milestone(t: &Tenant, input: &Value) -> Built {
    let (plan_id, plan) = plan(t, &text(input, "plan")?)?;
    let id = node_id(node(plan, &text(input, "milestone")?, &["milestone"])?);
    let tie = match maybe_text(input, "event")? {
        None => None,
        Some(asked) => {
            let (spec_id, spec) = spec(t, &text(input, "spec")?)?;
            Some(Tie {
                spec: spec_id,
                event: event(spec, &asked)?,
                name: String::new(),
            })
        }
    };
    Ok(vec![to_plan(
        plan_id,
        PlanUpdate::Milestone(Crud::Update(MilestonePatch {
            id,
            tie: Some(tie),
            ..Default::default()
        })),
    )])
}
// }}}

// spec tools {{{
fn create_spec(_: &Tenant, input: &Value) -> Built {
    let access = variant(input, "access", &["Private", "ReadOnly", "Public"])?;
    Ok(vec![TenantUpdateType::Spec(SpecTenantUpdate::Add(
        NewSpec {
            id: ShortId::new(),
            name: text(input, "name")?,
            access: access.unwrap_or(Access::Private),
        },
    ))])
}

fn add_level(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let after = match maybe_text(input, "below")? {
        Some(asked) if asked.is_empty() => None,
        Some(asked) => Some(level(spec, &asked)?),
        None => spec.levels().last().map(|l| l.id()),
    };
    let new = NewLevel {
        id: Uuid::new_v4(),
        name: text(input, "name")?,
        prefix: text(input, "prefix")?,
        after,
    };
    Ok(vec![to_spec(
        spec,
        input,
        SpecUpdate::Level(Crud::Add(new)),
    )?])
}

fn edit_level(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let id = level(spec, &text(input, "level")?)?;
    let after = match maybe_text(input, "below")? {
        None => None,
        Some(asked) if asked.is_empty() => Some(None),
        Some(asked) => Some(Some(level(spec, &asked)?)),
    };
    let patch = LevelPatch {
        id,
        name: maybe_text(input, "name")?,
        prefix: maybe_text(input, "prefix")?,
        rules: None,
        after,
    };
    if patch.name.is_none() && patch.prefix.is_none() && patch.after.is_none() {
        return Err("Say what to change: name, prefix or below".to_string());
    }
    Ok(vec![to_spec(
        spec,
        input,
        SpecUpdate::Level(Crud::Update(patch)),
    )?])
}

/// After what in `place` something new goes: `after`, if named, else at the end
fn after_in(spec: &Spec, place: Place, input: &Value) -> Result<Option<Member>, String> {
    match maybe_text(input, "after")? {
        Some(asked) if asked.is_empty() => Ok(None),
        Some(asked) => member(spec, &asked).map(Some),
        None => Ok(spec.members_of(place).last().copied()),
    }
}

fn add_spec_group(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let place = place(spec, input)?;
    let new = NewGroup {
        id: Uuid::new_v4(),
        name: text(input, "name")?,
        place,
        after: after_in(spec, place, input)?,
    };
    Ok(vec![to_spec(
        spec,
        input,
        SpecUpdate::Group(Crud::Add(new)),
    )?])
}

fn add_requirement(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let place = place(spec, input)?;
    let id = Uuid::new_v4();
    let new = NewRequirement {
        id,
        statement: text(input, "statement")?,
        document: maybe_text(input, "document")?.unwrap_or_default(),
        place,
        after: after_in(spec, place, input)?,
    };
    let mut updates = vec![to_spec(
        spec,
        input,
        SpecUpdate::Requirement(Crud::Add(new)),
    )?];
    let links = texts(input, "links_to")?;
    let owner = maybe_text(input, "owner")?;
    if links.is_some() || owner.is_some() {
        let patch = RequirementPatch {
            id,
            links: links
                .map(|l| l.iter().map(|a| member(spec, a)).collect())
                .transpose()?,
            owner: owner.map(|o| person(t, &o)).transpose()?.map(Some),
            ..Default::default()
        };
        updates.push(to_spec(
            spec,
            input,
            SpecUpdate::Requirement(Crud::Update(patch)),
        )?);
    }
    Ok(updates)
}

fn edit_requirement(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let id = requirement(spec, &text(input, "requirement")?)?;
    let owner = match input.get("owner") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) if s.is_empty() => Some(None),
        Some(_) => Some(Some(person(t, &text(input, "owner")?)?)),
    };
    let mut updates = Vec::new();
    let patch = RequirementPatch {
        id,
        statement: maybe_text(input, "statement")?,
        document: maybe_text(input, "document")?,
        owner,
        ..Default::default()
    };
    if patch.statement.is_some() || patch.document.is_some() || patch.owner.is_some() {
        updates.push(to_spec(
            spec,
            input,
            SpecUpdate::Requirement(Crud::Update(patch)),
        )?);
    }
    if let Some(state) = variant::<State>(input, "state", &["Open", "Completed", "Dropped"])? {
        updates.push(to_spec(spec, input, SpecUpdate::State(id, state))?);
    }
    if updates.is_empty() {
        return Err("Say what to change: statement, document, owner or state".to_string());
    }
    Ok(updates)
}

fn link_requirements(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let id = requirement(spec, &text(input, "from")?)?;
    let asked = texts(input, "to")?.unwrap_or_default();
    let named = asked
        .iter()
        .map(|a| member(spec, a))
        .collect::<Result<Vec<_>, _>>()?;
    let mut links = spec.requirements()[&id].links().to_vec();
    if flag(input, "unlink") {
        links.retain(|l| !named.contains(l));
    } else {
        links.extend(
            named
                .into_iter()
                .filter(|n| !links.contains(n))
                .collect::<Vec<_>>(),
        );
    }
    let patch = RequirementPatch {
        id,
        links: Some(links),
        ..Default::default()
    };
    Ok(vec![to_spec(
        spec,
        input,
        SpecUpdate::Requirement(Crud::Update(patch)),
    )?])
}

fn move_spec_items(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let items = texts(input, "items")?
        .unwrap_or_default()
        .iter()
        .map(|a| member(spec, a))
        .collect::<Result<Vec<_>, _>>()?;
    let to = place(spec, input)?;
    let after = after_in(spec, to, input)?.filter(|a| !items.contains(a));
    Ok(vec![to_spec(
        spec,
        input,
        SpecUpdate::Move { items, to, after },
    )?])
}

fn remove_spec_item(t: &Tenant, input: &Value) -> Built {
    let (_, spec) = spec(t, &text(input, "spec")?)?;
    let update = match member(spec, &text(input, "item")?)? {
        Member::Requirement(id) => SpecUpdate::Requirement(Crud::Remove(id)),
        Member::Group(id) => SpecUpdate::Group(Crud::Remove(id)),
    };
    Ok(vec![to_spec(spec, input, update)?])
}

fn add_event(t: &Tenant, input: &Value) -> Built {
    let (spec_id, spec) = spec(t, &text(input, "spec")?)?;
    let id = Uuid::new_v4();
    let after = match maybe_text(input, "after")? {
        Some(asked) if asked.is_empty() => None,
        Some(asked) => Some(event(spec, &asked)?),
        None => spec
            .events()
            .iter()
            .rev()
            .find(|e| e.completed().is_none())
            .map(|e| e.id()),
    };
    let new = NewEvent {
        id,
        name: text(input, "name")?,
        icon: String::new(),
        after,
        amends: None,
    };
    let spec_update = |u| {
        TenantUpdateType::Spec(SpecTenantUpdate::Update(
            spec_id,
            Box::new(SpecUpdate::Event(u)),
        ))
    };
    let mut updates = vec![spec_update(EventUpdate::Add(new))];
    let target = maybe_text(input, "target")?
        .map(|d| date(&d, "target"))
        .transpose()?;
    let notes = maybe_text(input, "notes")?;
    if target.is_some() || notes.is_some() {
        updates.push(spec_update(EventUpdate::Update(EventPatch {
            id,
            target: target.map(Some),
            notes,
            ..Default::default()
        })));
    }
    Ok(updates)
}

fn edit_event(t: &Tenant, input: &Value) -> Built {
    let (spec_id, spec) = spec(t, &text(input, "spec")?)?;
    let id = event(spec, &text(input, "event")?)?;
    let target = match input.get("target") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(_) => Some(Some(date(&text(input, "target")?, "target")?)),
    };
    let patch = EventPatch {
        id,
        name: maybe_text(input, "name")?,
        target,
        notes: maybe_text(input, "notes")?,
        ..Default::default()
    };
    Ok(vec![TenantUpdateType::Spec(SpecTenantUpdate::Update(
        spec_id,
        Box::new(SpecUpdate::Event(EventUpdate::Update(patch))),
    ))])
}

fn sign_off_event(t: &Tenant, input: &Value) -> Built {
    let (spec_id, spec) = spec(t, &text(input, "spec")?)?;
    let id = event(spec, &text(input, "event")?)?;
    let update = match flag(input, "withdraw") {
        true => EventUpdate::Unsign(id),
        false => EventUpdate::Sign(id),
    };
    Ok(vec![TenantUpdateType::Spec(SpecTenantUpdate::Update(
        spec_id,
        Box::new(SpecUpdate::Event(update)),
    ))])
}

fn complete_event(t: &Tenant, input: &Value) -> Built {
    let (spec_id, spec) = spec(t, &text(input, "spec")?)?;
    let id = event(spec, &text(input, "event")?)?;
    Ok(vec![TenantUpdateType::Spec(SpecTenantUpdate::Update(
        spec_id,
        Box::new(SpecUpdate::Event(EventUpdate::Complete {
            id,
            head: Vec::new(),
        })),
    ))])
}
// }}}

// the tools {{{
pub static TOOLS: &[Tool] = &[
    Tool {
        name: "create_plan",
        title: "Create a plan",
        description: "Creates an empty plan. Its creator can edit it; public lets everyone see it.",
        properties: || json!({ "name": s("Its name"), "public": { "type": "boolean" } }),
        required: &["name"],
        destructive: false,
        build: create_plan,
    },
    Tool {
        name: "add_task",
        title: "Add a task",
        description: "Adds a task to a plan, at its top or in a task group, and optionally sets \
            its duration, what it waits for, who works it and a date constraint, all at once. \
            The server schedules it; read_plan shows its dates.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "name": s("The task's name"),
                "group": s("A task group to put it in, by name or id"),
                "duration": { "type": "integer", "minimum": 0, "description": "Working days" },
                "depends_on": list("Items it starts after, by name or id"),
                "workers": workers_schema(),
                "constraint": constraint_schema(true),
                "description": description_schema(),
            })
        },
        required: &["plan", "name"],
        destructive: false,
        build: add_task,
    },
    Tool {
        name: "edit_task",
        title: "Edit a task",
        description: "Changes a task: only the fields given. depends_on and workers replace the \
            whole list (read_plan shows the current ones). status records progress: InProgress \
            starts it today, Completed finishes it today.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "task": s("The task, by name or id"),
                "name": s("A new name"),
                "group": s("Move it into this task group, or \"\" for the plan's top"),
                "duration": { "type": "integer", "minimum": 0, "description": "Working days" },
                "depends_on": list("Items it starts after, replacing what it waited for"),
                "workers": workers_schema(),
                "constraint": constraint_schema(true),
                "status": {
                    "enum": ["NotStarted", "InProgress", "OnHold", "Completed", "Dropped"],
                    "description": "NotStarted clears its actual start and end. InProgress \
                        sets its actual start to today unless it has one, and clears its end. \
                        OnHold and Completed end it today, starting it today too if it had not \
                        started; it then holds no hours. Dropped takes it out of the schedule, \
                        and what depends on it goes on without it. help's statuses topic says \
                        more.",
                },
                "description": description_schema(),
            })
        },
        required: &["plan", "task"],
        destructive: false,
        build: edit_task,
    },
    Tool {
        name: "add_milestone",
        title: "Add a milestone",
        description: "Adds a milestone, a single day reached once what it depends on is done.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "name": s("The milestone's name"),
                "group": s("A task group to put it in"),
                "depends_on": list("Items it is reached after, by name or id"),
                "constraint": constraint_schema(false),
                "description": description_schema(),
            })
        },
        required: &["plan", "name"],
        destructive: false,
        build: add_milestone,
    },
    Tool {
        name: "edit_milestone",
        title: "Edit a milestone",
        description: "Changes a milestone: only the fields given; depends_on replaces the list.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "milestone": s("The milestone, by name or id"),
                "name": s("A new name"),
                "group": s("Move it into this task group, or \"\" for the plan's top"),
                "depends_on": list("Items it is reached after, replacing the list"),
                "constraint": constraint_schema(false),
                "description": description_schema(),
            })
        },
        required: &["plan", "milestone"],
        destructive: false,
        build: edit_milestone,
    },
    Tool {
        name: "add_task_group",
        title: "Add a task group",
        description: "Adds a task group, which holds tasks, milestones and other groups, and \
            spans them.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "name": s("The group's name"),
                "group": s("A task group to put it in"),
                "depends_on": list("Items everything in it starts after"),
                "constraint": constraint_schema(true),
                "description": description_schema(),
            })
        },
        required: &["plan", "name"],
        destructive: false,
        build: add_task_group,
    },
    Tool {
        name: "edit_task_group",
        title: "Edit a task group",
        description: "Changes a task group: only the fields given.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "task_group": s("The group, by name or id"),
                "name": s("A new name"),
                "group": s("Move it into this task group, or \"\" for the plan's top"),
                "depends_on": list("Items everything in it starts after, replacing the list"),
                "constraint": constraint_schema(true),
                "description": description_schema(),
            })
        },
        required: &["plan", "task_group"],
        destructive: false,
        build: edit_task_group,
    },
    Tool {
        name: "remove_plan_item",
        title: "Remove a plan item",
        description: "Removes a task, milestone, task group, buffer or delay from a plan.",
        properties: || {
            json!({
                "plan": s("The plan, by name or id"),
                "item": s("The item, by name or id"),
            })
        },
        required: &["plan", "item"],
        destructive: true,
        build: remove_plan_item,
    },
    Tool {
        name: "tie_milestone",
        title: "Tie a milestone to an event",
        description: "Ties a milestone to an event of a spec's timeline, so it is reached only \
            once the event is completed; without event, unties it.",
        properties: || {
            json!({
                "plan": s("The milestone's plan, by name or id"),
                "milestone": s("The milestone, by name or id"),
                "spec": s("The event's spec, by name or id"),
                "event": s("The event, by name or id; leave out to untie"),
            })
        },
        required: &["plan", "milestone"],
        destructive: false,
        build: tie_milestone,
    },
    Tool {
        name: "create_spec",
        title: "Create a spec",
        description: "Creates an empty spec. Add levels to it before requirements.",
        properties: || {
            json!({
                "name": s("Its name"),
                "access": {
                    "enum": ["Private", "ReadOnly", "Public"],
                    "description": "Who else sees it: only those given access (Private, the \
                        default), everyone (ReadOnly), or everyone, who can also edit it (Public)",
                },
            })
        },
        required: &["name"],
        destructive: false,
        build: create_spec,
    },
    Tool {
        name: "add_level",
        title: "Add a level to a spec",
        description: "Adds a level of requirements, such as Mission, System or Subsystem. Its \
            prefix starts each requirement's key, as MIS in MIS-1.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "name": s("The level's name"),
                "prefix": s("Its key prefix, as MIS"),
                "below": s("The level it goes below, by name, prefix or id; \"\" for the top. The \
                    bottom by default."),
                "on_event": on_event(),
            })
        },
        required: &["spec", "name", "prefix"],
        destructive: false,
        build: add_level,
    },
    Tool {
        name: "edit_level",
        title: "Edit a level of a spec",
        description: "Renames a level, changes its prefix, or moves it. A new prefix is for \
            requirements made after: those already there keep their keys, and numbering carries \
            on, so with prefix SYS the next might be SYS-7.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "level": s("The level, by name, prefix or id"),
                "name": s("A new name"),
                "prefix": s("A new key prefix"),
                "below": s("Move it below this level; \"\" for the top"),
                "on_event": on_event(),
            })
        },
        required: &["spec", "level"],
        destructive: false,
        build: edit_level,
    },
    Tool {
        name: "add_spec_group",
        title: "Add a group to a spec",
        description: "Adds a group of requirements to a level, or inside another group.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "name": s("The group's name"),
                "level": s("The level, by name, prefix or id"),
                "group": s("A group to put it in instead, by name or id"),
                "after": s("The requirement or group it goes after; \"\" for first. Last by default."),
                "on_event": on_event(),
            })
        },
        required: &["spec", "name"],
        destructive: false,
        build: add_spec_group,
    },
    Tool {
        name: "add_requirement",
        title: "Add a requirement",
        description: "Adds a requirement to a level or group of a spec, and optionally links it \
            down to requirements or groups on lower levels and gives it an owner. It gets a key, \
            as SYS-4, which names it to the other tools.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "statement": s("What is required, as \"The rover shall ...\""),
                "level": s("The level, by name, prefix or id"),
                "group": s("A group to put it in instead, by name or id"),
                "after": s("The requirement or group it goes after; \"\" for first. Last by default."),
                "document": s("A longer explanation, in Markdown"),
                "links_to": list("Requirements (by key) or groups on lower levels it links down to"),
                "owner": s("Who owns it, by name, email or id"),
                "on_event": on_event(),
            })
        },
        required: &["spec", "statement"],
        destructive: false,
        build: add_requirement,
    },
    Tool {
        name: "edit_requirement",
        title: "Edit a requirement",
        description: "Changes a requirement's statement, document, owner or state: only the \
            fields given. Use link_requirements for its links, move_spec_items to move it.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "requirement": s("The requirement, by key (as SYS-4), statement or id"),
                "statement": s("A new statement"),
                "document": s("A new document, in Markdown, replacing it"),
                "owner": s("Who owns it, by name, email or id; \"\" for no one"),
                "state": { "enum": ["Open", "Completed", "Dropped"] },
                "on_event": on_event(),
            })
        },
        required: &["spec", "requirement"],
        destructive: false,
        build: edit_requirement,
    },
    Tool {
        name: "link_requirements",
        title: "Link requirements",
        description: "Links a requirement down to requirements or groups on lower levels, keeping \
            its other links; with unlink, takes those links off.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "from": s("The requirement that links, by key, statement or id"),
                "to": list("What it links down to: requirements by key, or groups by name"),
                "unlink": { "type": "boolean", "description": "Take these links off instead" },
                "on_event": on_event(),
            })
        },
        required: &["spec", "from", "to"],
        destructive: false,
        build: link_requirements,
    },
    Tool {
        name: "move_spec_items",
        title: "Move requirements or groups",
        description: "Moves requirements and groups, in the order given, to a level or group.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "items": list("Requirements by key, groups by name"),
                "level": s("The level to move them to, by name, prefix or id"),
                "group": s("A group to move them into instead"),
                "after": s("What they go after there; \"\" for first. Last by default."),
                "on_event": on_event(),
            })
        },
        required: &["spec", "items"],
        destructive: false,
        build: move_spec_items,
    },
    Tool {
        name: "remove_spec_item",
        title: "Remove a requirement or group",
        description: "Removes a requirement, or a group of a spec.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "item": s("A requirement by key, or a group by name"),
                "on_event": on_event(),
            })
        },
        required: &["spec", "item"],
        destructive: true,
        build: remove_spec_item,
    },
    Tool {
        name: "add_event",
        title: "Add an event to a spec's timeline",
        description: "Adds an event of a spec's lifecycle, such as a review (SRR, PDR, CDR) or a \
            baseline. Events are completed in order.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "name": s("The event's name"),
                "after": s("The open event it goes after; \"\" for first of the open ones. Last by \
                    default."),
                "target": { "type": "string", "format": "date", "description": "When it is due" },
                "notes": s("Notes, in Markdown"),
            })
        },
        required: &["spec", "name"],
        destructive: false,
        build: add_event,
    },
    Tool {
        name: "edit_event",
        title: "Edit an event",
        description: "Changes an event's name, target date or notes.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "event": s("The event, by name or id"),
                "name": s("A new name"),
                "target": { "type": ["string", "null"], "format": "date", "description": "When it \
                    is due; null for no date" },
                "notes": s("Notes, in Markdown, replacing them"),
            })
        },
        required: &["spec", "event"],
        destructive: false,
        build: edit_event,
    },
    Tool {
        name: "sign_off_event",
        title: "Sign off an event",
        description: "Signs the open event off as the token's user, or withdraws the sign off.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "event": s("The event, by name or id"),
                "withdraw": { "type": "boolean" },
            })
        },
        required: &["spec", "event"],
        destructive: false,
        build: sign_off_event,
    },
    Tool {
        name: "complete_event",
        title: "Complete an event",
        description: "Completes an open event, once every earlier one is and its review items \
            are decided: the edits kept on it are made, and milestones tied to it are reached. \
            It cannot be undone.",
        properties: || {
            json!({
                "spec": s("The spec, by name or id"),
                "event": s("The event, by name or id"),
            })
        },
        required: &["spec", "event"],
        destructive: true,
        build: complete_event,
    },
];
// }}}

// outlines {{{
fn person_name(t: &Tenant, id: Uuid) -> String {
    t.users()
        .get(&id)
        .map_or_else(|| id.to_string(), |u| u.name().to_string())
}

pub(super) fn node_name(plan: &Plan, node: PlanNode) -> String {
    let id = node_id(node);
    let name = match node {
        PlanNode::Task(_) => plan.tasks().get(&id).map(|i| i.name()),
        PlanNode::Milestone(_) => plan.milestones().get(&id).map(|i| i.name()),
        PlanNode::TaskGroup(_) => plan.task_groups().get(&id).map(|i| i.name()),
        PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => None,
    };
    name.map_or_else(|| id.to_string(), str::to_string)
}

fn parent_name(plan: &Plan, parent: Parent) -> Value {
    match parent {
        Parent::Plan => Value::Null,
        Parent::Node(id) => json!(node_name(plan, PlanNode::TaskGroup(id))),
    }
}

fn constraint_json(c: TimeConstraint, end: Option<NodeEnd>) -> Value {
    let (kind, day) = match c {
        TimeConstraint::None => return Value::Null,
        TimeConstraint::Earliest(d) => ("Earliest", d),
        TimeConstraint::Latest(d) => ("Latest", d),
        TimeConstraint::Fixed(d) => ("Fixed", d),
    };
    match end {
        Some(NodeEnd::End) => json!({ "kind": kind, "date": day, "of": "End" }),
        _ => json!({ "kind": kind, "date": day }),
    }
}

fn sorted(mut items: Vec<Value>) -> Vec<Value> {
    items.sort_by(|a, b| {
        let at = |v: &Value| {
            (
                v["start"].as_str().map(str::to_string),
                v["name"].as_str().map(str::to_string),
            )
        };
        at(a).cmp(&at(b))
    });
    items
}

/// Who a worker is: a person, anyone with some tags, or the placeholder, and for tags whom the
/// schedule picked, `picked`
fn worker_outline(t: &Tenant, a: &Allocation, picked: Option<Assignee>) -> Value {
    let hours = a.hours.get();
    match &a.worker {
        Worker::User(u) => json!({ "kind": "person", "who": person_name(t, *u), "hours": hours }),
        Worker::Placeholder => json!({
            "kind": "placeholder",
            "who": "placeholder",
            "about": "Nobody yet: always free, on the plan's default hours",
            "hours": hours,
        }),
        Worker::Collection(c) => {
            let tags: Vec<String> = c
                .tags
                .iter()
                .map(|id| {
                    t.tags()
                        .get(id)
                        .map_or_else(|| id.to_string(), |g| g.name().to_string())
                })
                .collect();
            let group = c.group.map(|id| {
                t.user_groups()
                    .get(&id)
                    .map_or_else(|| id.to_string(), |g| g.name().to_string())
            });
            let mut who = String::from(if c.everyone { "everyone" } else { "anyone" });
            match &group {
                Some(group) => who.push_str(&format!(" of the plan in {group}")),
                None => who.push_str(" of the plan"),
            }
            if !tags.is_empty() {
                who.push_str(&format!(" with {}", tags.join(" and ")));
            }
            let mut said = json!({ "kind": "tags", "who": who, "tags": tags, "hours": hours });
            if let Some(group) = group {
                said["group"] = json!(group);
            }
            if let Some(Assignee::User(u)) = picked {
                said["scheduled"] = json!(person_name(t, u));
            }
            said
        }
    }
}

/// A plan as an agent reads it: every item by name and id, with its schedule
pub fn plan_outline(t: &Tenant, schedule: Option<&TenantVolatileState>, id: ShortId) -> Value {
    let plan = &t.plans()[&id];
    let dates = schedule.and_then(|s| s.plans.get(&id));
    let depends = |d: &[PlanNode]| d.iter().map(|n| node_name(plan, *n)).collect::<Vec<_>>();
    let tasks = plan
        .tasks()
        .iter()
        .map(|(id, task)| {
            let when = dates.and_then(|d| d.tasks.get(id));
            let c = task.time_constraint();
            json!({
                "id": id,
                "name": task.name(),
                "group": parent_name(plan, task.parent()),
                "duration": task.duration(),
                "status": task.persistent_state().status,
                "description": task.description(),
                "depends_on": depends(task.dependencies()),
                "workers": task.allocations().iter().map(|a| {
                    let picked = when.and_then(|w| w.workers.get(&a.id)).copied();
                    worker_outline(t, a, picked)
                }).collect::<Vec<_>>(),
                "constraint": constraint_json(c.constraint, Some(c.end)),
                "start": when.map(|w| w.date_range.start()),
                "end": when.map(|w| w.date_range.end()),
            })
        })
        .collect();
    let milestones = plan
        .milestones()
        .iter()
        .map(|(id, m)| {
            let when = dates.and_then(|d| d.milestones.get(id));
            json!({
                "id": id,
                "name": m.name(),
                "group": parent_name(plan, m.parent()),
                "description": m.description(),
                "depends_on": depends(m.dependencies()),
                "constraint": constraint_json(m.time_constraint(), None),
                "tied_to": m.tie().map(|tie| {
                    let spec = t.specs().get(&tie.spec).map_or(tie.spec.to_string(), |s| s.name().to_string());
                    format!("{spec} › {}", tie.name)
                }),
                "start": when.map(|w| w.date),
            })
        })
        .collect();
    let groups = plan
        .task_groups()
        .iter()
        .map(|(id, g)| {
            let when = dates.and_then(|d| d.task_groups.get(id));
            let c = g.time_constraint();
            json!({
                "id": id,
                "name": g.name(),
                "group": parent_name(plan, g.parent()),
                "description": g.description(),
                "depends_on": depends(g.dependencies()),
                "constraint": constraint_json(c.constraint, Some(c.end)),
                "start": when.map(|w| w.date_range.start()),
                "end": when.map(|w| w.date_range.end()),
            })
        })
        .collect();
    let people: Vec<String> = plan.users().keys().map(|u| person_name(t, *u)).collect();
    json!({
        "id": id.to_string(),
        "name": plan.name(),
        "public": plan.public(),
        "people": people,
        "task_groups": sorted(groups),
        "tasks": sorted(tasks),
        "milestones": sorted(milestones),
        "buffers": plan.plan_buffers().keys().collect::<Vec<_>>(),
        "delays": plan.plan_delays().keys().collect::<Vec<_>>(),
    })
}

fn members_outline(t: &Tenant, spec: &Spec, members: &[Member]) -> Vec<Value> {
    let named = |m: &Member| match m {
        Member::Requirement(id) => spec.requirements().get(id).map(|r| r.key().to_string()),
        Member::Group(id) => spec.groups().get(id).map(|g| format!("group {}", g.name())),
    };
    members
        .iter()
        .filter_map(|m| match m {
            Member::Requirement(id) => {
                let r = spec.requirements().get(id)?;
                let mut out = json!({
                    "id": r.id(),
                    "key": r.key(),
                    "statement": r.statement(),
                    "state": r.state(),
                    "links_to": r.links().iter().filter_map(named).collect::<Vec<_>>(),
                });
                if let Some(owner) = r.owner() {
                    out["owner"] = json!(person_name(t, owner));
                }
                if !r.document().is_empty() {
                    out["document"] = json!(r.document());
                }
                Some(out)
            }
            Member::Group(id) => {
                let g = spec.groups().get(id)?;
                Some(json!({
                    "group": g.name(),
                    "id": g.id(),
                    "items": members_outline(t, spec, g.members()),
                }))
            }
        })
        .collect()
}

/// A spec as an agent reads it: its levels top down, each with its requirements and groups in
/// order, and its timeline
pub fn spec_outline(t: &Tenant, id: ShortId) -> Value {
    let spec = &t.specs()[&id];
    let levels: Vec<Value> = spec
        .levels()
        .iter()
        .map(|l| {
            json!({
                "id": l.id(),
                "name": l.name(),
                "prefix": l.prefix(),
                "items": members_outline(t, spec, l.members()),
            })
        })
        .collect();
    let events: Vec<Value> = spec
        .events()
        .iter()
        .map(|e| {
            json!({
                "id": e.id(),
                "name": e.name(),
                "target": e.target(),
                "completed": e.completed().map(|c| c.day),
                "signed_off_by": e.signoffs().iter().map(|s| person_name(t, s.who)).collect::<Vec<_>>(),
                "edits_kept_on_it": e.staged().len(),
                "review_items": e.items().len(),
            })
        })
        .collect();
    json!({
        "id": id.to_string(),
        "name": spec.name(),
        "description": spec.description(),
        "access": spec.access(),
        "levels": levels,
        "events": events,
    })
}
// }}}
