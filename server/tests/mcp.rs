//! Agents at `/mcp`: signed in with a token alone, reading the tenant as its user sees it, and
//! making or trying updates through the same checks as the web page.

// modules {{{
use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use plinko::{
    common::short_id::ShortId,
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdateType, Via},
        user::{Role, TenantLoginUser},
    },
    net::{actor, http},
    planner::plan::NewPlan,
    protocol::{MadeToken, TokenInfo},
    requirements::update::SpecTenantUpdate,
    store::Store,
};
use serde_json::{Value, json};
use tower::ServiceExt;
// }}}

// helpers {{{
const PASSWORD: &str = "correct horse";

struct Server {
    app: Router,
    store: Arc<Store>,
    admin: uuid::Uuid,
}

fn server() -> Server {
    let admin = TenantLoginUser::new(
        "Admin".to_string(),
        "admin@example.com".to_string(),
        Role::Admin,
    );
    let admin_id = *admin.id();
    let today = chrono::Utc::now().date_naive();
    let tenant = Tenant::new_with_login(ShortId::new(), "Tenant".to_string(), today, admin);
    let store = Arc::new(Store::open_in_memory().unwrap());
    store.create(&tenant).unwrap();
    store.set_password(admin_id, PASSWORD).unwrap();
    let handle = actor::start(store.clone()).unwrap();
    Server {
        app: http::router(handle, None, false),
        store,
        admin: admin_id,
    }
}

async fn call(app: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

fn rpc(token: Option<&str>, message: &Value) -> Request<Body> {
    let mut request = Request::post("/mcp").header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    request.body(Body::from(message.to_string())).unwrap()
}

/// The answer's `result`, failing on anything else
async fn ask(app: &Router, token: &str, method: &str, params: Value) -> Value {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let (status, body) = call(app, rpc(Some(token), &message)).await;
    assert_eq!(status, StatusCode::OK);
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["id"], 1);
    answer["result"].clone()
}

async fn tool(app: &Router, token: &str, name: &str, arguments: Value) -> Value {
    ask(
        app,
        token,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await
}

fn new_plan(name: &str) -> Value {
    let update = TenantUpdateType::Plan(PlanTenantUpdate::Add(NewPlan {
        id: ShortId::new(),
        name: name.to_string(),
        public: false,
    }));
    serde_json::to_value(update).unwrap()
}

async fn plan_names(app: &Router, token: &str) -> Vec<String> {
    let overview = tool(app, token, "overview", json!({})).await;
    overview["structuredContent"]["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect()
}
// }}}

// signing_in_takes_a_token_alone {{{
#[tokio::test]
async fn signing_in_takes_a_token_alone() {
    let s = server();
    let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
    let (status, _) = call(&s.app, rpc(None, &ping)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "no token");
    let (status, _) = call(&s.app, rpc(Some("plinko_madeup"), &ping)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a token never made");
    // a session's own token is no use here
    let session = s.store.start_session(s.admin).unwrap();
    let (status, _) = call(&s.app, rpc(Some(&session), &ping)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a session's token");
    let (token, _) = s.store.make_token(s.admin, "Agent", None, true).unwrap();
    let (status, _) = call(&s.app, rpc(Some(&token), &ping)).await;
    assert_eq!(status, StatusCode::OK);
    // nor is a token any use for the web page
    let me = Request::get("/api/me")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&s.app, me).await.0, StatusCode::UNAUTHORIZED);
    // expired, it no longer signs in
    let lifetime = Some(std::time::Duration::ZERO);
    let (expired, _) = s.store.make_token(s.admin, "Old", lifetime, true).unwrap();
    let (status, _) = call(&s.app, rpc(Some(&expired), &ping)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "an expired token");
}
// }}}

// a_session_makes_lists_and_revokes_its_tokens {{{
#[tokio::test]
async fn a_session_makes_lists_and_revokes_its_tokens() {
    let s = server();
    let session = s.store.start_session(s.admin).unwrap();
    let cookie = format!("plinko_session={session}");
    let make = Request::post("/api/tokens")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, &cookie)
        .body(Body::from(
            r#"{"name":"Release agent","days":30,"writes":false}"#,
        ))
        .unwrap();
    let (status, body) = call(&s.app, make).await;
    assert_eq!(status, StatusCode::OK);
    let made: MadeToken = serde_json::from_slice(&body).unwrap();
    assert!(made.token.starts_with("plinko_"));
    assert!(!made.info.writes && made.info.expires.is_some());
    let list = Request::get("/api/tokens")
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let (_, body) = call(&s.app, list).await;
    let listed: Vec<TokenInfo> = serde_json::from_slice(&body).unwrap();
    assert_eq!(listed, vec![made.info.clone()]);
    assert!(
        !String::from_utf8_lossy(&body).contains(&made.token),
        "never shown again"
    );
    // used, it says when
    let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
    assert_eq!(
        call(&s.app, rpc(Some(&made.token), &ping)).await.0,
        StatusCode::OK
    );
    assert!(s.store.tokens_of(s.admin).unwrap()[0].last_used.is_some());
    let revoke = Request::delete(format!("/api/tokens/{}", made.info.id))
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&s.app, revoke).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        call(&s.app, rpc(Some(&made.token), &ping)).await.0,
        StatusCode::UNAUTHORIZED,
        "revoked at once"
    );
    // a nameless token is refused
    let nameless = Request::post("/api/tokens")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, &cookie)
        .body(Body::from(r#"{"name":"  ","days":null,"writes":true}"#))
        .unwrap();
    assert_eq!(call(&s.app, nameless).await.0, StatusCode::BAD_REQUEST);
}
// }}}

// an_agent_learns_the_server_on_connecting {{{
#[tokio::test]
async fn an_agent_learns_the_server_on_connecting() {
    let s = server();
    let (token, _) = s.store.make_token(s.admin, "Agent", None, true).unwrap();
    let started = ask(
        &s.app,
        &token,
        "initialize",
        json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
    )
    .await;
    assert_eq!(
        started["protocolVersion"], "2025-03-26",
        "the version asked for"
    );
    assert!(started["capabilities"]["tools"].is_object());
    assert!(
        started["instructions"]
            .as_str()
            .unwrap()
            .contains("dry_run")
    );
    // a notification has no answer
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(
        call(&s.app, rpc(Some(&token), &initialized)).await.0,
        StatusCode::ACCEPTED
    );
    let tools = ask(&s.app, &token, "tools/list", json!({})).await;
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names[..3], ["overview", "read_plan", "read_spec"]);
    assert_eq!(names.last(), Some(&"apply_update"));
    assert!(names.contains(&"add_task") && names.contains(&"link_requirements"));
    for tool in tools["tools"].as_array().unwrap() {
        let changes = tool["annotations"]["readOnlyHint"] != true;
        let tries = tool["inputSchema"]["properties"].get("dry_run").is_some();
        assert_eq!(
            changes, tries,
            "{} takes dry_run if it changes anything",
            tool["name"]
        );
    }
    // the shapes of updates are in help, kept out of every session's context
    let listed = tool(&s.app, &token, "help", json!({})).await;
    let topics: Vec<&str> = ok(&listed)["topics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["topic"].as_str().unwrap())
        .collect();
    for topic in [
        "updates",
        "scheduling",
        "statuses",
        "Plan.Describe",
        "Spec.Requirement",
    ] {
        assert!(topics.contains(&topic), "{topic} in {topics:?}");
    }
    let describe = tool(&s.app, &token, "help", json!({ "topic": "plan.describe" })).await;
    let text = ok(&describe)["text"].as_str().unwrap();
    let example = text
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with('{'))
        .unwrap();
    serde_json::from_str::<TenantUpdateType>(example).unwrap_or_else(|e| panic!("{example}: {e}"));
    let wrong = tool(&s.app, &token, "help", json!({ "topic": "Plan.Nothing" })).await;
    assert_eq!(wrong["isError"], true);
    let unknown = json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" });
    let (_, body) = call(&s.app, rpc(Some(&token), &unknown)).await;
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["error"]["code"], -32601);
}
// }}}

// a_dry_run_says_what_it_would_do_and_changes_nothing {{{
#[tokio::test]
async fn a_dry_run_says_what_it_would_do_and_changes_nothing() {
    let s = server();
    let (token, _) = s.store.make_token(s.admin, "Agent", None, true).unwrap();
    let tried = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "update": new_plan("Rover build"), "dry_run": true }),
    )
    .await;
    assert!(tried.get("isError").is_none(), "{tried}");
    let said = &tried["structuredContent"];
    assert_eq!(said["dry_run"], true);
    assert!(said["would_make"]["plan"].is_string());
    assert_eq!(said["summary"], json!(["creates plan Rover build"]));
    assert!(plan_names(&s.app, &token).await.is_empty(), "nothing made");
    // made for real, it is there, and read by name
    let made = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "update": new_plan("Rover build") }),
    )
    .await;
    assert!(made["structuredContent"]["seq"].is_u64(), "{made}");
    assert_eq!(plan_names(&s.app, &token).await, ["Rover build"]);
    let read = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "rover BUILD" }),
    )
    .await;
    assert_eq!(read["structuredContent"]["name"], "Rover build");
    let full = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "rover build", "full": true }),
    )
    .await;
    assert_eq!(full["structuredContent"]["plan"]["name"], "Rover build");
    let missing = tool(&s.app, &token, "read_plan", json!({ "plan": "Lander" })).await;
    assert_eq!(missing["isError"], true);
    assert!(
        missing["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("There are: Rover build")
    );
}
// }}}

// a_refused_update_says_what_and_where {{{
#[tokio::test]
async fn a_refused_update_says_what_and_where() {
    let s = server();
    let (token, _) = s.store.make_token(s.admin, "Agent", None, true).unwrap();
    let wrong = json!({ "Plan": { "Add": { "id": "AAAAAAAA", "name": "X" } } });
    let refused = tool(&s.app, &token, "apply_update", json!({ "update": wrong })).await;
    assert_eq!(refused["isError"], true);
    let why = refused["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("Plan.Add") && why.contains("public"), "{why}");
    let unknown = json!({ "Plann": {} });
    let refused = tool(&s.app, &token, "apply_update", json!({ "update": unknown })).await;
    let why = refused["content"][0]["text"].as_str().unwrap();
    assert!(
        why.contains("unknown variant") && why.contains("Plan"),
        "{why}"
    );
    // checked by the tenant as the web page's updates are
    let today = json!({ "SetToday": "2020-01-01" });
    let refused = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "update": today, "dry_run": true }),
    )
    .await;
    assert_eq!(refused["isError"], true);
    assert!(
        refused["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("always today")
    );
}
// }}}

// a_token_that_only_reads_can_only_try {{{
#[tokio::test]
async fn a_token_that_only_reads_can_only_try() {
    let s = server();
    let (token, _) = s.store.make_token(s.admin, "Reader", None, false).unwrap();
    let tried = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "update": new_plan("Rover build"), "dry_run": true }),
    )
    .await;
    assert!(tried.get("isError").is_none(), "{tried}");
    let refused = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "update": new_plan("Rover build") }),
    )
    .await;
    assert_eq!(refused["isError"], true);
    assert!(plan_names(&s.app, &token).await.is_empty());
}
// }}}

// tools the size of a task {{{
/// Makes a plan and a spec to work in, and gives the token's text
async fn workspace(s: &Server) -> String {
    let (token, _) = s.store.make_token(s.admin, "Planner", None, true).unwrap();
    let made = tool(
        &s.app,
        &token,
        "create_plan",
        json!({ "name": "Rover build" }),
    )
    .await;
    assert!(made.get("isError").is_none(), "{made}");
    let made = tool(&s.app, &token, "create_spec", json!({ "name": "Rover" })).await;
    assert!(made.get("isError").is_none(), "{made}");
    for (name, prefix) in [("Mission", "MIS"), ("System", "SYS")] {
        let made = tool(
            &s.app,
            &token,
            "add_level",
            json!({ "spec": "rover", "name": name, "prefix": prefix }),
        )
        .await;
        assert!(made.get("isError").is_none(), "{made}");
    }
    token
}

fn ok(result: &Value) -> &Value {
    assert!(result.get("isError").is_none(), "{result}");
    &result["structuredContent"]
}

#[tokio::test]
async fn an_agent_plans_work_by_name() {
    let s = server();
    let token = workspace(&s).await;
    let t = |name: &'static str, input: Value| {
        let app = s.app.clone();
        let token = token.clone();
        async move { tool(&app, &token, name, input).await }
    };
    ok(&t(
        "add_task_group",
        json!({ "plan": "Rover build", "name": "Chassis" }),
    )
    .await);
    ok(&t(
        "add_task",
        json!({ "plan": "Rover build", "name": "Design", "group": "chassis", "duration": 3 }),
    )
    .await);
    let built = t(
        "add_task",
        json!({
            "plan": "Rover build",
            "name": "Build",
            "group": "Chassis",
            "duration": 5,
            "depends_on": ["design"],
            "workers": [{ "who": "admin@example.com", "hours": 6 }],
        }),
    )
    .await;
    assert_eq!(
        ok(&built)["made"].as_array().map(Vec::len),
        None,
        "one thing made: {built}"
    );
    ok(&t(
        "add_milestone",
        json!({ "plan": "Rover build", "name": "Rolled out", "depends_on": ["Chassis"] }),
    )
    .await);
    let read = t("read_plan", json!({ "plan": "Rover build" })).await;
    let plan = ok(&read);
    let build = plan["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Build")
        .unwrap();
    assert_eq!(build["group"], "Chassis");
    assert_eq!(build["duration"], 5);
    assert_eq!(build["depends_on"], json!(["Design"]));
    assert_eq!(
        build["workers"],
        json!([{ "kind": "person", "who": "Admin", "hours": 6 }])
    );
    assert_eq!(plan["milestones"][0]["depends_on"], json!(["Chassis"]));
    // edits name only what changes
    ok(&t(
        "edit_task",
        json!({ "plan": "Rover build", "task": "Build", "duration": 8, "status": "InProgress" }),
    )
    .await);
    let plan = t("read_plan", json!({ "plan": "Rover build" })).await;
    let build = plan["structuredContent"]["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Build")
        .unwrap()
        .clone();
    assert_eq!(
        (build["duration"].clone(), build["status"].clone()),
        (json!(8), json!("InProgress"))
    );
    assert_eq!(build["depends_on"], json!(["Design"]), "kept");
    // a name that is not there says what is
    let wrong = t(
        "edit_task",
        json!({ "plan": "Rover build", "task": "Paint", "duration": 1 }),
    )
    .await;
    assert_eq!(wrong["isError"], true);
    let why = wrong["content"][0]["text"].as_str().unwrap();
    assert!(
        why.contains("no task in Rover build \"Paint\"") && why.contains("Build, Design"),
        "{why}"
    );
    ok(&t(
        "remove_plan_item",
        json!({ "plan": "Rover build", "item": "Rolled out" }),
    )
    .await);
    let plan = t("read_plan", json!({ "plan": "Rover build" })).await;
    assert!(
        plan["structuredContent"]["milestones"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn an_agent_writes_requirements_by_key() {
    let s = server();
    let token = workspace(&s).await;
    let t = |name: &'static str, input: Value| {
        let app = s.app.clone();
        let token = token.clone();
        async move { tool(&app, &token, name, input).await }
    };
    ok(&t(
        "add_requirement",
        json!({ "spec": "Rover", "level": "SYS", "statement": "The wheels shall turn" }),
    )
    .await);
    ok(&t(
        "add_spec_group",
        json!({ "spec": "Rover", "level": "System", "name": "Power" }),
    )
    .await);
    ok(&t(
        "add_requirement",
        json!({ "spec": "Rover", "group": "Power", "statement": "The battery shall last a day" }),
    )
    .await);
    // linked down as it is made, to what is named by key and by group
    let made = t(
        "add_requirement",
        json!({
            "spec": "Rover",
            "level": "Mission",
            "statement": "The rover shall cross the crater",
            "links_to": ["SYS-1", "Power"],
            "owner": "Admin",
        }),
    )
    .await;
    ok(&made);
    let spec = t("read_spec", json!({ "spec": "Rover" })).await;
    let mission = &spec["structuredContent"]["levels"][0];
    assert_eq!(mission["items"][0]["key"], "MIS-1");
    assert_eq!(
        mission["items"][0]["links_to"],
        json!(["SYS-1", "group Power"])
    );
    assert_eq!(mission["items"][0]["owner"], "Admin");
    let system = &spec["structuredContent"]["levels"][1];
    assert_eq!(system["items"][1]["group"], "Power");
    assert_eq!(system["items"][1]["items"][0]["key"], "SYS-2");
    ok(&t(
        "link_requirements",
        json!({ "spec": "Rover", "from": "MIS-1", "to": ["Power"], "unlink": true }),
    )
    .await);
    ok(&t(
        "link_requirements",
        json!({ "spec": "Rover", "from": "mis-1", "to": ["SYS-2"] }),
    )
    .await);
    ok(&t("edit_requirement", json!({ "spec": "Rover", "requirement": "SYS-1", "state": "Completed", "statement": "All six wheels shall turn" })).await);
    let spec = t("read_spec", json!({ "spec": "Rover" })).await;
    let levels = &spec["structuredContent"]["levels"];
    assert_eq!(levels[0]["items"][0]["links_to"], json!(["SYS-1", "SYS-2"]));
    assert_eq!(levels[1]["items"][0]["state"], "Completed");
    assert_eq!(
        levels[1]["items"][0]["statement"],
        "All six wheels shall turn"
    );
    // a timeline, and a milestone tied to it
    ok(&t(
        "add_event",
        json!({ "spec": "Rover", "name": "PDR", "target": "2030-01-10" }),
    )
    .await);
    ok(&t(
        "add_milestone",
        json!({ "plan": "Rover build", "name": "Design reviewed" }),
    )
    .await);
    ok(&t("tie_milestone", json!({ "plan": "Rover build", "milestone": "Design reviewed", "spec": "Rover", "event": "PDR" })).await);
    let plan = t("read_plan", json!({ "plan": "Rover build" })).await;
    assert_eq!(
        plan["structuredContent"]["milestones"][0]["tied_to"],
        "Rover › PDR"
    );
    let spec = t("read_spec", json!({ "spec": "Rover" })).await;
    assert_eq!(
        spec["structuredContent"]["events"][0]["target"],
        "2030-01-10"
    );
}

#[tokio::test]
async fn a_tool_of_several_steps_makes_all_or_none() {
    let s = server();
    let token = workspace(&s).await;
    // someone in the tenant, but not in the plan, so not to be asked to work in it
    let ada = json!({ "User": { "Add": { "id": uuid::Uuid::new_v4(), "name": "Ada", "email": "ada@example.com", "role": "Member" } } });
    ok(&tool(&s.app, &token, "apply_update", json!({ "update": ada })).await);
    let seq = |v: &Value| v["structuredContent"]["seq"].as_u64().unwrap();
    let before = seq(&tool(&s.app, &token, "overview", json!({})).await);
    // adding the task is fine; giving it to Ada, its second step, is refused, so neither is made
    let refused = tool(
        &s.app,
        &token,
        "add_task",
        json!({ "plan": "Rover build", "name": "Second", "workers": [{ "who": "Ada" }] }),
    )
    .await;
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("In step 2 of 2"),
        "{refused}"
    );
    let after = seq(&tool(&s.app, &token, "overview", json!({})).await);
    assert_eq!(after, before, "nothing logged");
    let plan = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "Rover build" }),
    )
    .await;
    assert!(
        plan["structuredContent"]["tasks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // tried, a tool of several steps says what it would make
    let tried = tool(
        &s.app,
        &token,
        "add_task",
        json!({ "plan": "Rover build", "name": "Third", "duration": 2, "dry_run": true }),
    )
    .await;
    assert!(ok(&tried)["would_make"]["item"].is_string(), "{tried}");
}

#[tokio::test]
async fn the_log_says_what_made_each_change() {
    let s = server();
    let token = workspace(&s).await;
    ok(&tool(
        &s.app,
        &token,
        "add_task",
        json!({ "plan": "Rover build", "name": "Logged", "duration": 2 }),
    )
    .await);
    ok(&tool(
        &s.app,
        &token,
        "add_requirement",
        json!({ "spec": "Rover", "level": "MIS", "statement": "Logged" }),
    )
    .await);
    let info = s.store.tokens_of(s.admin).unwrap();
    let agent = Via::Agent {
        token: info[0].id,
        name: "Planner".to_string(),
    };
    let log = s.store.since(0).unwrap();
    assert!(!log.is_empty());
    for (_, update) in &log {
        assert_eq!((update.actor, &update.via), (s.admin, &agent));
    }
    let spec = log
        .iter()
        .find_map(|(_, u)| match &u.update_type {
            TenantUpdateType::Spec(SpecTenantUpdate::Add(new)) => Some(new.id),
            _ => None,
        })
        .unwrap();
    let history = s.store.spec_history(&spec).unwrap();
    assert!(!history.is_empty() && history.iter().all(|h| h.entry.via == agent));
}
// }}}

// edit_level_and_lists {{{
#[tokio::test]
async fn a_level_is_edited_and_a_list_of_updates_tried_together() {
    let s = server();
    let token = workspace(&s).await;
    ok(&tool(
        &s.app,
        &token,
        "add_requirement",
        json!({ "spec": "Rover", "level": "MIS", "statement": "First" }),
    )
    .await);
    ok(&tool(
        &s.app,
        &token,
        "edit_level",
        json!({ "spec": "Rover", "level": "Mission", "prefix": "STK", "name": "Stakeholder" }),
    )
    .await);
    ok(&tool(
        &s.app,
        &token,
        "add_requirement",
        json!({ "spec": "Rover", "level": "STK", "statement": "Second" }),
    )
    .await);
    let spec = tool(&s.app, &token, "read_spec", json!({ "spec": "Rover" })).await;
    let top = &spec["structuredContent"]["levels"][0];
    assert_eq!(
        (top["name"].clone(), top["prefix"].clone()),
        (json!("Stakeholder"), json!("STK"))
    );
    let keys: Vec<&str> = top["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["MIS-1", "STK-2"], "kept, and numbering carried on");
    // a list: a requirement added under a chosen id, then linked to by it, tried together
    let ids = |level: usize| {
        spec["structuredContent"]["levels"][level]["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let spec_id = spec["structuredContent"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let chosen = uuid::Uuid::new_v4();
    let first = top["items"][0]["id"].as_str().unwrap().to_string();
    let updates = json!([
        { "Spec": { "Update": [spec_id, { "Level": { "Update": { "id": ids(1), "prefix": "SYS2" } } }] } },
        { "Spec": { "Update": [spec_id, { "Requirement": { "Add": { "id": chosen, "statement": "Under", "place": { "level": ids(1), "group": null }, "after": null } } }] } },
        { "Spec": { "Update": [spec_id, { "Requirement": { "Update": { "id": first, "links": [{ "Requirement": chosen }] } } }] } },
    ]);
    let tried = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "updates": updates, "dry_run": true }),
    )
    .await;
    let summary = ok(&tried)["summary"].to_string();
    assert!(
        summary.contains(r#"adds requirement SYS2-1 \"Under\""#),
        "{summary}"
    );
    assert!(summary.contains("MIS-1: links none → SYS2-1"), "{summary}");
    assert_eq!(
        tried["structuredContent"]["would_make"]["item"]
            .as_str()
            .map(str::len),
        Some(36)
    );
    let made = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "updates": updates }),
    )
    .await;
    ok(&made);
    let spec = tool(&s.app, &token, "read_spec", json!({ "spec": "Rover" })).await;
    assert_eq!(
        spec["structuredContent"]["levels"][0]["items"][0]["links_to"],
        json!(["SYS2-1"])
    );
    // a bad one says which
    let bad = json!([updates[0], { "Spec": {} }]);
    let refused = tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "updates": bad, "dry_run": true }),
    )
    .await;
    assert!(
        refused["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("at updates[1]"),
        "{refused}"
    );
}
// }}}

// a_change_says_what_it_did_in_words {{{
#[tokio::test]
async fn a_change_says_what_it_did_in_words() {
    let s = server();
    let token = workspace(&s).await;
    let calls = [
        (
            "add_task_group",
            json!({ "plan": "Rover build", "name": "Chassis" }),
            vec![r#"Rover build: adds task group "Chassis""#],
        ),
        (
            "add_task",
            json!({ "plan": "Rover build", "name": "Design", "group": "Chassis", "duration": 3 }),
            vec![r#"Rover build: adds task "Design" in group "Chassis" (duration 3)"#],
        ),
        (
            "add_task",
            json!({ "plan": "Rover build", "name": "Build", "duration": 5, "depends_on": ["Design"], "workers": [{ "who": "Admin", "hours": 6 }], "constraint": { "kind": "Earliest", "date": "2030-01-01" } }),
            vec![
                r#"Rover build: adds task "Build" (duration 5; depends on "Design"; workers Admin 6h; constraint Earliest 2030-01-01)"#,
            ],
        ),
        (
            "edit_task",
            json!({ "plan": "Rover build", "task": "Build", "duration": 8, "status": "InProgress", "depends_on": [] }),
            vec![
                r#"Rover build: task "Build": depends on "Design" → none; duration 5 → 8; status NotStarted → InProgress"#,
            ],
        ),
        (
            "add_requirement",
            json!({ "spec": "Rover", "level": "SYS", "statement": "The wheels shall turn" }),
            vec![r#"Rover: adds requirement SYS-1 "The wheels shall turn" to level System"#],
        ),
        (
            "add_spec_group",
            json!({ "spec": "Rover", "level": "MIS", "name": "Driving" }),
            vec!["Rover: adds group Driving to level Mission"],
        ),
        (
            "add_requirement",
            json!({ "spec": "Rover", "group": "Driving", "statement": "The rover shall cross the crater", "links_to": ["SYS-1"], "owner": "Admin" }),
            vec![
                r#"Rover: adds requirement MIS-1 "The rover shall cross the crater" to group Driving, linked to SYS-1, owned by Admin"#,
            ],
        ),
        (
            "edit_requirement",
            json!({ "spec": "Rover", "requirement": "MIS-1", "state": "Completed" }),
            vec![r#"Rover: MIS-1: state "Open" → "Completed""#],
        ),
        (
            "edit_level",
            json!({ "spec": "Rover", "level": "MIS", "prefix": "STK" }),
            vec![r#"Rover: level Mission: prefix "MIS" → "STK""#],
        ),
        (
            "move_spec_items",
            json!({ "spec": "Rover", "items": ["MIS-1"], "level": "STK" }),
            vec!["Rover: MIS-1: moves to level Mission"],
        ),
        (
            "add_milestone",
            json!({ "plan": "Rover build", "name": "Reviewed" }),
            vec![r#"Rover build: adds milestone "Reviewed""#],
        ),
        (
            "add_event",
            json!({ "spec": "Rover", "name": "PDR" }),
            vec!["Rover: adds event PDR"],
        ),
        (
            "tie_milestone",
            json!({ "plan": "Rover build", "milestone": "Reviewed", "spec": "Rover", "event": "PDR", "dry_run": true }),
            vec![r#"Rover build: milestone "Reviewed": tied to nothing → event "PDR""#],
        ),
        (
            "remove_spec_item",
            json!({ "spec": "Rover", "item": "SYS-1", "dry_run": true }),
            vec![
                r#"Rover: removes requirement SYS-1 "The wheels shall turn""#,
                "Rover: MIS-1: links SYS-1 → none",
            ],
        ),
        (
            "remove_plan_item",
            json!({ "plan": "Rover build", "item": "Design" }),
            vec![r#"Rover build: removes task "Design""#],
        ),
    ];
    for (name, input, expected) in calls {
        let result = tool(&s.app, &token, name, input).await;
        assert_eq!(ok(&result)["summary"], json!(expected), "{name}");
        assert!(
            result["structuredContent"].get("changes").is_none(),
            "only with details"
        );
    }
    let detailed = tool(&s.app, &token, "edit_task", json!({ "plan": "Rover build", "task": "Build", "duration": 2, "dry_run": true, "details": true })).await;
    assert!(
        ok(&detailed)["changes"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    );
}
// }}}

// a_change_says_what_it_moves_in_the_schedule {{{
/// The dates of `item`'s entry in the outline's list `kind`
fn dated<'a>(plan: &'a Value, kind: &str, item: &str) -> &'a Value {
    plan[kind]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == item)
        .unwrap_or_else(|| panic!("no {item} in {plan}"))
}

fn lines(result: &Value) -> Vec<String> {
    let dates = &ok(result)["dates"];
    let dates = dates.as_array().unwrap_or_else(|| panic!("dates: {dates}"));
    dates
        .iter()
        .map(|l| l.as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a_change_says_what_it_moves_in_the_schedule() {
    let s = server();
    let token = workspace(&s).await;
    let t = |name: &'static str, input: Value| {
        let app = s.app.clone();
        let token = token.clone();
        async move { tool(&app, &token, name, input).await }
    };
    ok(&t(
        "add_task",
        json!({ "plan": "Rover build", "name": "Design", "duration": 3 }),
    )
    .await);
    let made = t(
        "add_milestone",
        json!({ "plan": "Rover build", "name": "Designed", "depends_on": ["Design"] }),
    )
    .await;
    // a real change lists what it moved, here the milestone it added
    assert!(
        lines(&made)
            .iter()
            .any(|l| l.contains("milestone Designed")),
        "{made}"
    );
    let longer = json!({ "plan": "Rover build", "task": "Design", "duration": 5, "dry_run": true });
    // a dry run works out no dates unless asked to
    let tried = t("edit_task", longer.clone()).await;
    assert!(ok(&tried).get("dates").is_none(), "{tried}");
    let mut asked = longer.clone();
    asked["with_dates"] = json!(true);
    let tried = t("edit_task", asked).await;
    let would = lines(&tried);
    let milestone = would
        .iter()
        .find(|l| l.contains("milestone Designed"))
        .unwrap_or_else(|| panic!("{tried}"))
        .clone();
    assert!(
        would.iter().any(|l| l.contains("plan Rover build ends")),
        "{would:?}"
    );
    assert!(
        would.iter().any(|l| l.contains("task Design: end")),
        "{would:?}"
    );
    // milestones come before the tasks that moved them
    let at = |part: &str| would.iter().position(|l| l.contains(part)).unwrap();
    assert!(at("milestone Designed") < at("task Design"), "{would:?}");
    // a change that moves nothing says so, so a dry run's search places things as the
    // scheduler did
    let renamed = t(
        "edit_task",
        json!({ "plan": "Rover build", "task": "Design", "name": "Drawing", "dry_run": true, "with_dates": true }),
    )
    .await;
    assert_eq!(lines(&renamed), Vec::<String>::new());
    // made, it moves what the dry run said it would
    let mut made = longer;
    made["dry_run"] = json!(false);
    let made = t("edit_task", made).await;
    assert!(lines(&made).contains(&milestone), "{made} has {milestone}");
    let seq = ok(&made)["seq"].as_u64().unwrap();
    // and a read that waits for it shows those dates
    let read = t(
        "read_plan",
        json!({ "plan": "Rover build", "after_seq": seq }),
    )
    .await;
    let plan = ok(&read);
    assert!(plan["schedule_seq"].as_u64().unwrap() >= seq);
    let date = dated(plan, "milestones", "Designed")["start"]
        .as_str()
        .unwrap();
    assert!(milestone.ends_with(date), "{milestone} is on {date}");
}
// }}}

// descriptions_are_set_with_the_tools {{{
#[tokio::test]
async fn descriptions_are_set_with_the_tools() {
    let s = server();
    let token = workspace(&s).await;
    let t = |name: &'static str, input: Value| {
        let app = s.app.clone();
        let token = token.clone();
        async move { tool(&app, &token, name, input).await }
    };
    ok(&t(
        "add_task_group",
        json!({ "plan": "Rover build", "name": "Chassis", "description": "The **frame**" }),
    )
    .await);
    ok(&t(
        "add_task",
        json!({ "plan": "Rover build", "name": "Weld", "group": "Chassis", "description": "Tack first" }),
    )
    .await);
    ok(&t(
        "add_milestone",
        json!({ "plan": "Rover build", "name": "Welded", "description": "Signed off" }),
    )
    .await);
    let read = t("read_plan", json!({ "plan": "Rover build" })).await;
    let plan = ok(&read);
    assert_eq!(
        dated(plan, "task_groups", "Chassis")["description"],
        "The **frame**"
    );
    assert_eq!(dated(plan, "tasks", "Weld")["description"], "Tack first");
    assert_eq!(
        dated(plan, "milestones", "Welded")["description"],
        "Signed off"
    );
    ok(&t(
        "edit_task",
        json!({ "plan": "Rover build", "task": "Weld", "description": "Tack, then weld" }),
    )
    .await);
    ok(&t(
        "edit_milestone",
        json!({ "plan": "Rover build", "milestone": "Welded", "description": "" }),
    )
    .await);
    let read = t("read_plan", json!({ "plan": "Rover build" })).await;
    let plan = ok(&read);
    assert_eq!(
        dated(plan, "tasks", "Weld")["description"],
        "Tack, then weld"
    );
    assert_eq!(
        dated(plan, "milestones", "Welded")["description"],
        Value::Null
    );
}
// }}}

// a_worker_by_tags_reads_as_its_tags {{{
#[tokio::test]
async fn a_worker_by_tags_reads_as_its_tags() {
    let s = server();
    let token = workspace(&s).await;
    let added = tool(
        &s.app,
        &token,
        "add_task",
        json!({ "plan": "Rover build", "name": "Wire", "duration": 2 }),
    )
    .await;
    let task = ok(&added)["made"]["item"].as_str().unwrap().to_string();
    let read = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "Rover build" }),
    )
    .await;
    let plan = ok(&read)["id"].as_str().unwrap().to_string();
    let tag = uuid::Uuid::new_v4();
    let updates = json!([
        { "Tag": { "Add": { "id": tag, "name": "Electrical" } } },
        { "User": { "Update": { "id": s.admin, "tags": [tag] } } },
        { "Plan": { "Update": [plan, { "Task": { "Update": {
            "id": task,
            "allocations": [{
                "id": uuid::Uuid::new_v4(),
                "worker": { "Collection": { "group": null, "tags": [tag] } },
                "hours": 4,
            }],
        } } }] } },
        { "Plan": { "Update": [plan, { "Task": { "Update": {
            "id": task,
            "allocations": [
                { "id": uuid::Uuid::new_v4(), "worker": "Placeholder", "hours": 8 },
            ],
        } } }] } },
    ]);
    let tags_only = json!([updates[0].clone(), updates[1].clone(), updates[2].clone()]);
    ok(&tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "updates": tags_only }),
    )
    .await);
    let read = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "Rover build" }),
    )
    .await;
    let workers = &dated(ok(&read), "tasks", "Wire")["workers"];
    assert_eq!(workers[0]["kind"], "tags");
    assert_eq!(workers[0]["tags"], json!(["Electrical"]));
    assert_eq!(workers[0]["who"], "anyone of the plan with Electrical");
    let seq = ok(&read)["seq"].as_u64().unwrap();
    let read = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "Rover build", "after_seq": seq }),
    )
    .await;
    let workers = &dated(ok(&read), "tasks", "Wire")["workers"];
    assert_eq!(workers[0]["scheduled"], "Admin", "whom the schedule picked");
    ok(&tool(
        &s.app,
        &token,
        "apply_update",
        json!({ "update": updates[3] }),
    )
    .await);
    let read = tool(
        &s.app,
        &token,
        "read_plan",
        json!({ "plan": "Rover build" }),
    )
    .await;
    let workers = &dated(ok(&read), "tasks", "Wire")["workers"];
    assert_eq!(workers[0]["kind"], "placeholder");
}
// }}}
