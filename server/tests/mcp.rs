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
        tenant_update::{PlanTenantUpdate, TenantUpdateType},
        user::{Role, TenantLoginUser},
    },
    net::{actor, http},
    planner::plan::NewPlan,
    protocol::{MadeToken, TokenInfo},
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
    assert_eq!(
        names,
        ["overview", "read_plan", "read_spec", "apply_update"]
    );
    // each example in apply_update's description is an update the server takes
    let description = tools["tools"][3]["description"].as_str().unwrap();
    let examples: Vec<&str> = description
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('{'))
        .collect();
    assert_eq!(examples.len(), 5);
    for example in examples {
        serde_json::from_str::<TenantUpdateType>(example)
            .unwrap_or_else(|e| panic!("{example}: {e}"));
    }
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
    let changes = said["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c["path"].as_str().unwrap().starts_with("plans.")
                && c["added"]["name"] == "Rover build"),
        "{changes:?}"
    );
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
    assert_eq!(read["structuredContent"]["plan"]["name"], "Rover build");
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
