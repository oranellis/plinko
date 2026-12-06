//! The MCP server agents work through, at `/mcp`: JSON-RPC posted to the one endpoint, answered
//! with JSON, signed in with an agent's token. Its tools read the tenant as the token's user sees
//! it, and make or try any update the web page can, through the same checks. See `docs/agents.md`.

mod summary;
mod tools;

// modules {{{
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{
    codec,
    common::{crud::Crud, short_id::ShortId},
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdateType, Via},
    },
    net::actor::{AgentOutcome, AgentView, Handle},
    planner::{
        items::{
            dependency::PlanNode,
            milestone::{MilestonePatch, Tie},
            parent::Parent,
            task::{NewTask, TaskPatch},
        },
        plan_update::PlanUpdate,
    },
    protocol::Created,
    requirements::{
        spec::{Member, Place},
        update::{NewRequirement, RequirementPatch, SpecTenantUpdate, SpecUpdate},
    },
    store::auth::TokenUser,
};
// }}}

// constants {{{
/// The versions of the protocol this speaks, newest first
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The most changes a result lists, the rest counted
const MOST_CHANGES: usize = 200;
/// Longer strings in a change are cut short
const LONGEST_TEXT: usize = 400;

const INSTRUCTIONS: &str = "\
Plinko plans work and manages requirements. Everything here is as the token's user sees it, and \
every change goes through the same checks as the web page, shows live to everyone, and is \
recorded under the token's user.

Plans hold tasks, task groups (which nest), milestones, buffers and delays. Each item has a uuid. \
Tasks have a duration in working days, dependencies on other items, and allocations of people; \
the server schedules every plan and gives each task its dates, which `read_plan` returns.

Specs hold requirements in levels, ordered top down, each named by the spec's authors (such as \
stakeholder, system and component needs) with a prefix that starts its requirements' keys. A \
level holds requirements and groups, which nest. A requirement links down to requirements or \
groups on lower levels. A spec has a timeline of events (reviews and baselines, such as SRR, PDR, \
CDR), completed in order; a milestone of a plan can be tied to an event, and is then reached only \
once the event is completed.

Work like this: call `overview` to find plans and specs, then `read_plan` or `read_spec` for \
their items. Every tool takes names as well as ids: a plan or spec by name, a task by name, a \
requirement by its key (as SYS-4), a person by name or email. Change things with the tools named \
for the task (add_task, add_requirement, link_requirements, tie_milestone, ...); each takes \
`dry_run: true` to say what it would change without changing it, a line for each thing, in \
`summary`. `apply_update` takes any update \
the web page can send, for anything those tools do not cover. A refused change says what was \
wrong and where, and changes nothing.";
// }}}

// Request {{{
/// One JSON-RPC message, a request with an id or a notification without
struct Request {
    id: Option<Value>,
    method: String,
    params: Value,
}

impl Request {
    fn parse(body: &Value) -> Result<Self, Value> {
        let invalid = |why: &str| error(Value::Null, -32600, why);
        let object = body
            .as_object()
            .ok_or_else(|| invalid("a message is one JSON-RPC object"))?;
        if object.get("jsonrpc") != Some(&json!("2.0")) {
            return Err(invalid("jsonrpc must be \"2.0\""));
        }
        let method = object
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("a request has a method"))?;
        Ok(Self {
            id: object.get("id").cloned(),
            method: method.to_string(),
            params: object.get("params").cloned().unwrap_or(Value::Null),
        })
    }
}

fn answer(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
// }}}

// handle {{{
/// The answer to one message, `None` for a notification, which has none
pub async fn handle(handle: &Handle, token: TokenUser, body: &Value) -> Option<Value> {
    let request = match Request::parse(body) {
        Ok(request) => request,
        Err(refused) => return Some(refused),
    };
    let id = request.id.clone()?;
    let result = match request.method.as_str() {
        "initialize" => Ok(initialize(&request.params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(handle, token, &request.params).await,
        method => Err((-32601, format!("There is no method {method}"))),
    };
    Some(match result {
        Ok(result) => answer(id, result),
        Err((code, message)) => error(id, code, &message),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked
        .filter(|v| VERSIONS.contains(v))
        .unwrap_or(VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "plinko", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}
// }}}

// tools {{{
fn tools() -> Value {
    let named = json!({ "type": "string", "description": "Its id, or its name" });
    let full = json!({
        "type": "boolean",
        "description": "Everything the server holds of it, as stored, instead of the outline",
    });
    let mut listed: Vec<Value> = serde_json::from_value(json!([
        {
            "name": "overview",
            "title": "Overview",
            "description": "What the token's user sees: the tenant, today's date, and the plans, \
                specs and people, each with its id and name. Start here.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "read_plan",
            "title": "Read a plan",
            "description": "A plan's tasks, task groups and milestones, each with its id, name, \
                what it depends on, who works it, and the dates the server scheduled for it.",
            "inputSchema": {
                "type": "object",
                "properties": { "plan": named, "full": full },
                "required": ["plan"],
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "read_spec",
            "title": "Read a spec",
            "description": "A spec's levels top down, each with its requirements (key, \
                statement, state, links down) and groups in order, and the events of its timeline.",
            "inputSchema": {
                "type": "object",
                "properties": { "spec": named, "full": full },
                "required": ["spec"],
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "apply_update",
            "title": "Make or try an update",
            "description": apply_description(),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "update": {
                        "type": "object",
                        "description": "One update, as the web page sends it: an object with \
                            one key, the kind of update, as in the examples",
                    },
                    "updates": {
                        "type": "array",
                        "items": { "type": "object" },
                        "description": "Several updates instead, made in order, all or none. \
                            Something one adds can be named in a later one by the id given \
                            for it in the add, which the server replaces with the real one.",
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "Check it and say what it would do, changing nothing",
                        "default": false,
                    },
                    "details": {
                        "type": "boolean",
                        "description": "Also list every field of the tenant that changes, by path",
                    },
                },
            },
            "annotations": { "destructiveHint": true },
        },
    ]))
    .unwrap_or_default();
    let apply = listed.pop();
    listed.extend(tools::TOOLS.iter().map(tools::Tool::listed));
    listed.extend(apply);
    Value::Array(listed)
}

/// What `apply_update` takes, with examples made from the types themselves, so they are right
fn apply_description() -> String {
    let plan = ShortId::try_from("PLANid01".to_string()).unwrap_or_default();
    let spec = ShortId::try_from("SPECid01".to_string()).unwrap_or_default();
    let id = |n: u128| Uuid::from_u128(n);
    let plan_update =
        |u: PlanUpdate| TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(u)));
    let spec_update =
        |u: SpecUpdate| TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(u)));
    let examples = [
        (
            "Add a task at the top of a plan (any id given for something new is replaced)",
            plan_update(PlanUpdate::Task(Crud::Add(NewTask {
                id: Uuid::nil(),
                name: "Write the report".to_string(),
                parent: Parent::Plan,
            }))),
        ),
        (
            "Give a task a duration of 5 working days, after another task",
            plan_update(PlanUpdate::Task(Crud::Update(TaskPatch {
                id: id(1),
                duration: Some(5),
                dependencies: Some(vec![PlanNode::Task(id(2))]),
                ..Default::default()
            }))),
        ),
        (
            "Add a requirement to a level of a spec, at its top",
            spec_update(SpecUpdate::Requirement(Crud::Add(NewRequirement {
                id: Uuid::nil(),
                statement: "The rover shall cross the crater".to_string(),
                document: String::new(),
                place: Place {
                    level: id(3),
                    group: None,
                },
                after: None,
            }))),
        ),
        (
            "Change a requirement's statement, and link it down to a requirement below",
            spec_update(SpecUpdate::Requirement(Crud::Update(RequirementPatch {
                id: id(4),
                statement: Some("The rover shall cross every crater".to_string()),
                links: Some(vec![Member::Requirement(id(5))]),
                ..Default::default()
            }))),
        ),
        (
            "Tie a milestone to an event of a spec's timeline",
            plan_update(PlanUpdate::Milestone(Crud::Update(MilestonePatch {
                id: id(6),
                tie: Some(Some(Tie {
                    spec,
                    event: id(7),
                    name: String::new(),
                })),
                ..Default::default()
            }))),
        ),
    ];
    let mut said = String::from(
        "Makes any update the web page can, checked the same way, or with dry_run tries it on a \
         copy and says what would change, a line for each thing. Use the tools named for a task first: this takes ids \
         only, as read_plan and read_spec give them. updates takes a list, made in order, all or \
         none, and tried together with dry_run, so a dry run can show what a change leads to. A \
         refused update says what was wrong and where.\n\n\
         The kinds of update are User, UserGroup, Availability, DefaultSchedule, Favourite, \
         Plan, Tag, Rename, SetTimeZone, Spec, SpecFavourite and Descriptor. A plan's are \
         Plan.Update[plan id, {Task|TaskGroup|Milestone|PlanBuffer|PlanDelay|User|Group|Target|\
         Affinity|AffinityRules|Data|Describe|Availability|SchedulerData|Public|OwnHours|\
         ResetHours}], each item one of {Add|Update|Remove}. A spec's are Spec.Update[spec id, \
         {Rename|Describe|Access|Bin|Level|Group|Requirement|Move|Evidence|State|Pin|Event}]. \
         An update to an item names only the fields that change.\n\nExamples:\n",
    );
    for (about, update) in examples {
        let update = serde_json::to_string(&update).unwrap_or_default();
        said.push_str(&format!("- {about}:\n  {update}\n"));
    }
    said
}

/// A tool's answer, or a JSON-RPC error for a broken call
async fn call(handle: &Handle, token: TokenUser, params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call needs the tool's name".to_string()))?;
    let input = params.get("arguments").cloned().unwrap_or(json!({}));
    let done = match name {
        "overview" => read(handle, &token, |v| Ok(overview(v))).await,
        "read_plan" => {
            let asked = text(&input, "plan")?;
            let full = input.get("full").and_then(Value::as_bool) == Some(true);
            read(handle, &token, |v| read_plan(v, &asked, full)).await
        }
        "read_spec" => {
            let asked = text(&input, "spec")?;
            let full = input.get("full").and_then(Value::as_bool) == Some(true);
            read(handle, &token, |v| read_spec(v, &asked, full)).await
        }
        "apply_update" => apply(handle, &token, &input).await,
        name => match tools::find(name) {
            Some(tool) => change(handle, &token, tool, &input).await,
            None => return Err((-32602, format!("There is no tool {name}"))),
        },
    };
    Ok(match done {
        Ok(result) => json!({
            "content": [{ "type": "text", "text": pretty(&result) }],
            "structuredContent": result,
        }),
        Err(why) => json!({
            "content": [{ "type": "text", "text": why }],
            "isError": true,
        }),
    })
}

fn text(input: &Value, field: &str) -> Result<String, (i64, String)> {
    input
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or((-32602, format!("{field} is needed, as an id or a name")))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}
// }}}

// reads {{{
async fn read(
    handle: &Handle,
    token: &TokenUser,
    with: impl FnOnce(&AgentView) -> Result<Value, String>,
) -> Result<Value, String> {
    let view = handle
        .agent_read(token.user)
        .await
        .ok_or("The token's user is gone")?;
    with(&view)
}

fn overview(view: &AgentView) -> Value {
    let t = &view.tenant;
    let mut plans: Vec<Value> = t
        .plans()
        .iter()
        .map(|(id, p)| json!({ "id": id.to_string(), "name": p.name() }))
        .collect();
    let mut specs: Vec<Value> = t
        .specs()
        .iter()
        .map(|(id, s)| json!({ "id": id.to_string(), "name": s.name() }))
        .collect();
    let mut people: Vec<Value> = t
        .users()
        .iter()
        .map(|(id, u)| json!({ "id": id, "name": u.name(), "email": u.email() }))
        .collect();
    for list in [&mut plans, &mut specs, &mut people] {
        list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    }
    json!({
        "tenant": t.name(),
        "today": t.today(),
        "time_zone": t.time_zone(),
        "seq": view.seq,
        "plans": plans,
        "specs": specs,
        "people": people,
    })
}

/// The one whose id or name is `asked`, names compared without case, or what there is to ask for
fn find<'a, T>(
    kind: &str,
    all: impl Iterator<Item = (&'a ShortId, &'a T, &'a str)>,
    asked: &str,
) -> Result<(&'a ShortId, &'a T), String> {
    let all: Vec<_> = all.collect();
    if let Some((id, item, _)) = all.iter().find(|(id, _, _)| id.to_string() == asked) {
        return Ok((id, item));
    }
    let named: Vec<_> = all
        .iter()
        .filter(|(_, _, name)| name.eq_ignore_ascii_case(asked.trim()))
        .collect();
    match named.as_slice() {
        [(id, item, _)] => Ok((id, item)),
        [] => {
            let mut there: Vec<&str> = all.iter().map(|(_, _, name)| *name).collect();
            there.sort_unstable();
            Err(format!(
                "There is no {kind} {asked:?}. There are: {}",
                there.join(", ")
            ))
        }
        many => {
            let ids: Vec<String> = many.iter().map(|(id, _, _)| id.to_string()).collect();
            Err(format!(
                "{} {kind}s are called {asked:?}; ask by id: {}",
                many.len(),
                ids.join(", ")
            ))
        }
    }
}

fn read_plan(view: &AgentView, asked: &str, full: bool) -> Result<Value, String> {
    let plans = view.tenant.plans().iter().map(|(id, p)| (id, p, p.name()));
    let (id, plan) = find("plan", plans, asked)?;
    if !full {
        return Ok(tools::plan_outline(
            &view.tenant,
            view.schedule.as_deref(),
            *id,
        ));
    }
    let schedule = view
        .schedule
        .as_ref()
        .and_then(|s| s.plans.get(id))
        .map(to_json);
    Ok(json!({
        "id": id.to_string(),
        "plan": to_json(plan),
        "schedule": schedule,
        "schedule_note": "The schedule trails changes while the server works it out",
    }))
}

fn read_spec(view: &AgentView, asked: &str, full: bool) -> Result<Value, String> {
    let specs = view.tenant.specs().iter().map(|(id, s)| (id, s, s.name()));
    let (id, spec) = find("spec", specs, asked)?;
    if !full {
        return Ok(tools::spec_outline(&view.tenant, *id));
    }
    Ok(json!({ "id": id.to_string(), "spec": to_json(spec) }))
}
// }}}

// apply {{{
fn via(token: &TokenUser) -> Via {
    Via::Agent {
        token: token.token,
        name: token.name.clone(),
    }
}

fn dry_run(input: &Value, token: &TokenUser) -> Result<bool, String> {
    let dry_run = input
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !dry_run && !token.writes {
        return Err(
            "This token only reads: try the change with dry_run, or make a token that writes"
                .to_string(),
        );
    }
    Ok(dry_run)
}

/// A tool the size of a task: its updates, made in order, all or none, or tried
async fn change(
    handle: &Handle,
    token: &TokenUser,
    tool: &tools::Tool,
    input: &Value,
) -> Result<Value, String> {
    let dry_run = dry_run(input, token)?;
    let view = handle
        .agent_read(token.user)
        .await
        .ok_or("The token's user is gone")?;
    let updates = tool.build(&view.tenant, input)?;
    let outcome = handle
        .agent_update(token.user, via(token), updates, dry_run)
        .await?;
    Ok(outcome_json(&outcome, dry_run, details(input)))
}

async fn apply(handle: &Handle, token: &TokenUser, input: &Value) -> Result<Value, String> {
    let (raw, listed) = match (input.get("update"), input.get("updates")) {
        (Some(one), None) => (vec![one], false),
        (None, Some(Value::Array(many))) if !many.is_empty() => (many.iter().collect(), true),
        (None, Some(_)) => return Err("updates is a list of one or more updates".to_string()),
        (Some(_), Some(_)) => return Err("Give update or updates, not both".to_string()),
        (None, None) => return Err("apply_update needs an update, as in its examples".to_string()),
    };
    let updates = raw
        .into_iter()
        .enumerate()
        .map(|(i, raw)| {
            serde_path_to_error::deserialize::<_, TenantUpdateType>(raw).map_err(|e| {
                let at = e.path().to_string();
                let at = match (listed, at.as_str()) {
                    (false, ".") => "the top".to_string(),
                    (false, _) => at,
                    (true, ".") => format!("updates[{i}]"),
                    (true, _) => format!("updates[{i}].{at}"),
                };
                format!(
                    "The update is not one the server takes, at {at}: {}. See apply_update's \
                     examples.",
                    e.inner()
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let dry_run = dry_run(input, token)?;
    let outcome = handle
        .agent_update(token.user, via(token), updates, dry_run)
        .await?;
    Ok(outcome_json(&outcome, dry_run, details(input)))
}

fn details(input: &Value) -> bool {
    input.get("details").and_then(Value::as_bool) == Some(true)
}

/// What a change did or would do: a line for each thing, and with `details` every field of the
/// tenant that differs
fn outcome_json(outcome: &AgentOutcome, dry_run: bool, details: bool) -> Value {
    let mut changes = Vec::new();
    let mut more = 0;
    if details {
        diff(
            &tenant_json(&outcome.before),
            &tenant_json(&outcome.after),
            "",
            &mut changes,
            &mut more,
        );
    }
    let summary = summary::summary(&outcome.before, &outcome.after);
    let created: Vec<Value> = outcome
        .created
        .iter()
        .flatten()
        .map(|c| match c {
            Created::Plan(id) => json!({ "plan": id.to_string() }),
            Created::Item(id) => json!({ "item": id }),
        })
        .collect();
    let made_any = !created.is_empty();
    // one thing made reads as itself, more as a list in the order made
    let created = match created.len() {
        0 => None,
        1 => created.into_iter().next(),
        _ => Some(Value::Array(created)),
    };
    let mut said = Map::new();
    said.insert("dry_run".into(), json!(dry_run));
    said.insert(
        "result".into(),
        json!(match dry_run {
            true => "It would be taken; nothing was changed",
            false => "Made",
        }),
    );
    if let Some(seq) = outcome.seq {
        said.insert("seq".into(), json!(seq));
    }
    if let Some(created) = created {
        let key = match dry_run {
            true => "would_make",
            false => "made",
        };
        said.insert(key.into(), created);
    }
    said.insert("summary".into(), json!(summary));
    if details {
        said.insert("changes".into(), Value::Array(changes));
    }
    if more > 0 {
        said.insert("more_changes".into(), json!(more));
    }
    if dry_run && made_any {
        said.insert(
            "note".into(),
            json!("Something new gets its id when it is made, not this one"),
        );
    }
    Value::Object(said)
}

/// The parts of the tenant a change shows in, leaving out what only follows from them
fn tenant_json(tenant: &Tenant) -> Value {
    let mut whole = to_json(tenant);
    if let Some(object) = whole.as_object_mut() {
        object.remove("today");
    }
    whole
}

/// Each place `after` differs from `before`, as its path, with what was there and what is
fn diff(before: &Value, after: &Value, path: &str, out: &mut Vec<Value>, more: &mut usize) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let at = match path {
                    "" => key.clone(),
                    path => format!("{path}.{key}"),
                };
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => diff(x, y, &at, out, more),
                    (None, Some(y)) => {
                        record(out, more, json!({ "path": at, "added": shortened(y) }));
                    }
                    (Some(x), None) => {
                        record(out, more, json!({ "path": at, "removed": shortened(x) }));
                    }
                    (None, None) => {}
                }
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                diff(x, y, &format!("{path}[{i}]"), out, more);
            }
        }
        _ => record(
            out,
            more,
            json!({ "path": path, "before": shortened(before), "after": shortened(after) }),
        ),
    }
}

/// Listed while there is room, counted after
fn record(out: &mut Vec<Value>, more: &mut usize, change: Value) {
    match out.len() < MOST_CHANGES {
        true => out.push(change),
        false => *more += 1,
    }
}

/// Long text cut short, so one change does not swamp the rest
fn shortened(value: &Value) -> Value {
    match value {
        Value::String(s) if s.chars().count() > LONGEST_TEXT => {
            let cut: String = s.chars().take(LONGEST_TEXT).collect();
            json!(format!("{cut}…"))
        }
        Value::Array(items) => Value::Array(items.iter().map(shortened).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), shortened(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}
// }}}

// to_json {{{
/// As JSON. A map whose keys are not all strings, which JSON cannot hold, becomes a list of
/// `[key, value]` pairs.
pub fn to_json<T: serde::Serialize>(value: &T) -> Value {
    if let Ok(json) = serde_json::to_value(value) {
        return json;
    }
    let Ok(bytes) = codec::encode(value) else {
        return Value::Null;
    };
    rmpv::decode::read_value(&mut bytes.as_slice()).map_or(Value::Null, from_msgpack)
}

fn from_msgpack(value: rmpv::Value) -> Value {
    use rmpv::Value as M;
    match value {
        M::Nil | M::Ext(..) => Value::Null,
        M::Boolean(b) => Value::Bool(b),
        M::Integer(i) => i
            .as_i64()
            .map(Value::from)
            .or_else(|| i.as_u64().map(Value::from))
            .unwrap_or(Value::Null),
        M::F32(f) => serde_json::Number::from_f64(f64::from(f)).map_or(Value::Null, Value::Number),
        M::F64(f) => serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number),
        M::String(s) => Value::String(s.into_str().unwrap_or_default()),
        M::Binary(bytes) => Value::String(bytes.iter().map(|b| format!("{b:02x}")).collect()),
        M::Array(items) => Value::Array(items.into_iter().map(from_msgpack).collect()),
        M::Map(pairs) => {
            if pairs.iter().all(|(k, _)| k.is_str()) {
                let fields = pairs.into_iter().map(|(k, v)| {
                    let key = k.as_str().unwrap_or_default().to_string();
                    (key, from_msgpack(v))
                });
                Value::Object(fields.collect())
            } else {
                let pairs = pairs
                    .into_iter()
                    .map(|(k, v)| Value::Array(vec![from_msgpack(k), from_msgpack(v)]));
                Value::Array(pairs.collect())
            }
        }
    }
}
// }}}
