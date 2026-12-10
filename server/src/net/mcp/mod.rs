//! The MCP server agents work through, at `/mcp`: JSON-RPC posted to the one endpoint, answered
//! with JSON, signed in with an agent's token. Its tools read the tenant as the token's user sees
//! it, and make or try any update the web page can, through the same checks. See `docs/agents.md`.

mod dates;
mod help;
mod summary;
mod tools;

// modules {{{
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::{
    codec,
    common::short_id::ShortId,
    multitenancy::{
        tenant::Tenant,
        tenant_update::{TenantUpdateType, Via},
    },
    net::actor::{AgentOutcome, AgentView, Handle},
    protocol::Created,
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
/// What `with_dates` does, for every tool that changes something
pub const WITH_DATES: &str = "With dry_run, also schedule the result and list in dates what \
    would move, which takes as long as scheduling. A real change always lists what it moved.";
/// How long a change waits for the schedule to take it in before saying it has not yet
const SETTLE: Duration = Duration::from_secs(10);
/// The longest `read_plan` waits for a schedule
const LONGEST_WAIT: Duration = Duration::from_secs(30);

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
                what it depends on, who works it, and the dates the server scheduled for it. \
                Pass a write's seq as after_seq to wait until the dates take it in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": named,
                    "full": full,
                    "after_seq": {
                        "type": "integer",
                        "description": "Wait until the schedule takes in the write that gave \
                            this seq",
                    },
                    "wait_ms": {
                        "type": "integer",
                        "description": "How long to wait for after_seq, 10000 by default, 30000 \
                            at most",
                    },
                },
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
            "name": "help",
            "title": "Help",
            "description": "More than the tools' descriptions say, by topic: the shape and \
                examples of each kind of update apply_update takes (as Plan.Task or \
                Spec.Requirement), how scheduling works, and what each status means. Without a \
                topic, lists them.",
            "inputSchema": {
                "type": "object",
                "properties": { "topic": { "type": "string" } },
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "apply_update",
            "title": "Make or try an update",
            "description": "Makes any update the web page can, checked the same way, for what \
                the tools named for a task do not cover. Takes ids only, as read_plan and \
                read_spec give them. help's updates topic says how it takes them, and a topic \
                for each kind gives its shape and examples.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "update": {
                        "type": "object",
                        "description": "One update, as the web page sends it: an object with \
                            one key, the kind of update, as help shows",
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
                    "with_dates": {
                        "type": "boolean",
                        "description": WITH_DATES,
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
            let settled = match input.get("after_seq").and_then(Value::as_u64) {
                Some(seq) => Some(handle.settled(Some(seq), wait(&input)).await),
                None => None,
            };
            read(handle, &token, |v| read_plan(v, &asked, full, settled)).await
        }
        "read_spec" => {
            let asked = text(&input, "spec")?;
            let full = input.get("full").and_then(Value::as_bool) == Some(true);
            read(handle, &token, |v| read_spec(v, &asked, full)).await
        }
        "help" => help::help(input.get("topic").and_then(Value::as_str)),
        "apply_update" => match parse_updates(&input) {
            Ok(updates) => make(handle, &token, &input, |_| Ok(updates)).await,
            Err(why) => Err(why),
        },
        name => match tools::find(name) {
            Some(tool) => make(handle, &token, &input, |t| tool.build(t, &input)).await,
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

/// How long `read_plan` waits for `after_seq`
fn wait(input: &Value) -> Duration {
    let asked = input.get("wait_ms").and_then(Value::as_u64);
    asked
        .map_or(SETTLE, Duration::from_millis)
        .min(LONGEST_WAIT)
}

/// `settled` says whether a schedule as of the update asked for came in time, if one was asked
fn read_plan(
    view: &AgentView,
    asked: &str,
    full: bool,
    settled: Option<bool>,
) -> Result<Value, String> {
    let plans = view.tenant.plans().iter().map(|(id, p)| (id, p, p.name()));
    let (id, plan) = find("plan", plans, asked)?;
    let mut read = if full {
        let schedule = view
            .schedule
            .as_ref()
            .and_then(|s| s.plans.get(id))
            .map(to_json);
        json!({
            "id": id.to_string(),
            "plan": to_json(plan),
            "schedule": schedule,
        })
    } else {
        tools::plan_outline(&view.tenant, view.schedule.as_deref(), *id)
    };
    read["seq"] = json!(view.seq);
    read["schedule_seq"] = json!(view.schedule_seq);
    read["schedule_note"] = json!(match settled {
        Some(false) =>
            "The schedule had not taken in the update asked for when the wait ran \
            out: these dates are older. Read again with a longer wait_ms.",
        _ =>
            "start and end are the dates as of schedule_seq, end being the day after the last \
            day, and null where an item could not be placed. A change is scheduled shortly after \
            it is made; to be sure the dates take in a change, pass its seq as after_seq.",
    });
    Ok(read)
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

/// What an `apply_update` asks for, or why it is not one the server takes
fn parse_updates(input: &Value) -> Result<Vec<TenantUpdateType>, String> {
    let (raw, listed) = match (input.get("update"), input.get("updates")) {
        (Some(one), None) => (vec![one], false),
        (None, Some(Value::Array(many))) if !many.is_empty() => (many.iter().collect(), true),
        (None, Some(_)) => return Err("updates is a list of one or more updates".to_string()),
        (Some(_), Some(_)) => return Err("Give update or updates, not both".to_string()),
        (None, None) => return Err("apply_update needs an update, see help".to_string()),
    };
    raw.into_iter()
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
                    "The update is not one the server takes, at {at}: {}. help gives the shape \
                     of each kind.",
                    e.inner()
                )
            })
        })
        .collect()
}

/// Makes or tries the updates `build` makes of what the token's user sees, all or none, and says
/// what they did and, unless a dry run without `with_dates`, what they moved in the schedule
async fn make(
    handle: &Handle,
    token: &TokenUser,
    input: &Value,
    build: impl FnOnce(&Tenant) -> Result<Vec<TenantUpdateType>, String>,
) -> Result<Value, String> {
    let dry_run = dry_run(input, token)?;
    let with_dates = !dry_run || input.get("with_dates").and_then(Value::as_bool) == Some(true);
    // what moved is told from a schedule that has taken in everything before the change
    let settled = !with_dates || handle.settled(None, SETTLE).await;
    let view = handle
        .agent_read(token.user)
        .await
        .ok_or("The token's user is gone")?;
    let updates = build(&view.tenant)?;
    let mut outcome = handle
        .agent_update(token.user, via(token), updates, dry_run)
        .await?;
    let mut said = outcome_json(&outcome, dry_run, details(input));
    if with_dates {
        let tried = outcome.tried.take();
        let dates = match settled {
            true => moved(handle, token, &view, &outcome, tried).await?,
            false => unsettled(outcome.seq),
        };
        // a list of lines, or null and why
        match dates {
            Value::String(why) => {
                said["dates"] = Value::Null;
                said["dates_note"] = json!(why);
            }
            lines => said["dates"] = lines,
        }
    }
    Ok(said)
}

/// The lines of what the change moved, the schedule before it being `view`'s
async fn moved(
    handle: &Handle,
    token: &TokenUser,
    view: &AgentView,
    outcome: &AgentOutcome,
    tried: Option<Box<Tenant>>,
) -> Result<Value, String> {
    let Some(old) = view.schedule.as_deref() else {
        return Ok(unsettled(outcome.seq));
    };
    let user = token.user;
    let (names, new) = match (outcome.seq, tried) {
        // nothing was changed
        (None, None) => return Ok(json!([])),
        (Some(seq), _) => {
            if !handle.settled(Some(seq), SETTLE).await {
                return Ok(unsettled(Some(seq)));
            }
            let now = handle
                .agent_read(user)
                .await
                .ok_or("The token's user is gone")?;
            let Some(schedule) = now.schedule else {
                return Ok(unsettled(Some(seq)));
            };
            (now.tenant, schedule)
        }
        (None, Some(mut tried)) => {
            // a dry run is scheduled here, as the scheduler would, without holding anyone up
            let schedule = tokio::task::spawn_blocking(move || {
                crate::scheduler::schedule(&mut tried);
                let visible = tried.visible_plans(&user);
                tried.schedule().map(|s| Box::new(s.visible_to(&visible)))
            })
            .await
            .map_err(|_| "The dry run's schedule could not be worked out".to_string())?;
            let Some(schedule) = schedule else {
                return Ok(json!([]));
            };
            (outcome.after.clone(), schedule)
        }
    };
    Ok(json!(dates::moved(&view.tenant, &names, old, &new)))
}

/// What a change says of the schedule when it had not taken the change in in time
fn unsettled(seq: Option<u64>) -> Value {
    match seq {
        Some(seq) => json!(format!(
            "Still being scheduled, so what it moves is not known yet: read_plan with after_seq \
             {seq} gives the dates once it is"
        )),
        None => json!(
            "The schedule is still taking in earlier changes, so what this would move \
            is not known yet: try again shortly"
        ),
    }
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
