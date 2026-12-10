// modules {{{
use std::{collections::HashSet, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use chrono::NaiveDate;
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use plinko::{
    codec,
    common::{crud::Crud, short_id::ShortId},
    multitenancy::{
        tenant::Tenant,
        tenant_update::{PlanTenantUpdate, TenantUpdate, TenantUpdateType},
        user::{NewTenantLoginUser, Role, TenantLoginUser},
    },
    net::{actor, http},
    planner::items::{
        parent::Parent,
        task::{Allocation, NewTask, TaskPatch, Worker},
    },
    planner::resources::tag::NewTag,
    planner::{plan::NewPlan, plan_update::PlanUpdate},
    protocol::{
        ClientMessage, Created, OUTDATED, Resume, ServerMessage, plans_digest, socket_query,
    },
    scheduler::state::TenantVolatileState,
    store::Store,
};
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};
use tower::ServiceExt;
use uuid::Uuid;
// }}}

// helpers {{{
const PASSWORD: &str = "correct horse";

struct Server {
    app: Router,
    handle: actor::Handle,
    admin: Uuid,
}

fn today() -> NaiveDate {
    chrono::Utc::now().date_naive()
}

async fn server() -> Server {
    server_on(today()).await
}

async fn server_on(day: NaiveDate) -> Server {
    let admin = TenantLoginUser::new(
        "Admin".to_string(),
        "admin@example.com".to_string(),
        Role::Admin,
    );
    let admin_id = *admin.id();
    let tenant = Tenant::new_with_login(ShortId::new(), "Tenant".to_string(), day, admin);
    let store = Arc::new(Store::open_in_memory().unwrap());
    store.create(&tenant).unwrap();
    store.set_password(admin_id, PASSWORD).unwrap();
    let handle = actor::start(store).unwrap();
    let app = http::router(handle.clone(), None, false);
    Server {
        app,
        handle,
        admin: admin_id,
    }
}

async fn call(
    app: &Router,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, body)
}

fn post(uri: &str, body: &str) -> axum::http::request::Builder {
    let _ = body;
    Request::post(uri).header(header::CONTENT_TYPE, "application/json")
}

fn login_body(email: &str, password: &str) -> Body {
    Body::from(format!(r#"{{"email":"{email}","password":"{password}"}}"#))
}

fn cookie_of(headers: &axum::http::HeaderMap) -> String {
    let set = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    set.split(';').next().unwrap().to_string()
}
// }}}

// logging_in_gives_a_session_that_logging_out_ends {{{
#[tokio::test]
async fn logging_in_gives_a_session_that_logging_out_ends() {
    let server = server().await;
    let wrong = post("/api/login", "")
        .body(login_body("admin@example.com", "nope"))
        .unwrap();
    assert_eq!(call(&server.app, wrong).await.0, StatusCode::UNAUTHORIZED);
    let unknown = post("/api/login", "")
        .body(login_body("who@example.com", PASSWORD))
        .unwrap();
    assert_eq!(call(&server.app, unknown).await.0, StatusCode::UNAUTHORIZED);

    let login = post("/api/login", "")
        .body(login_body("ADMIN@example.com", PASSWORD))
        .unwrap();
    let (status, headers, body) = call(&server.app, login).await;
    assert_eq!(status, StatusCode::OK);
    let set = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax"));
    assert!(String::from_utf8(body).unwrap().contains("Admin"));
    let cookie = cookie_of(&headers);

    let me = |cookie: &str| {
        Request::get("/api/me")
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(call(&server.app, me(&cookie)).await.0, StatusCode::OK);
    assert_eq!(
        call(&server.app, me("plinko_session=made-up")).await.0,
        StatusCode::UNAUTHORIZED
    );
    let anonymous = Request::get("/api/me").body(Body::empty()).unwrap();
    assert_eq!(
        call(&server.app, anonymous).await.0,
        StatusCode::UNAUTHORIZED
    );

    let logout = Request::post("/api/logout")
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&server.app, logout).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        call(&server.app, me(&cookie)).await.0,
        StatusCode::UNAUTHORIZED
    );
}
// }}}

// the_clients_files_are_checked_for_a_new_release_each_time {{{
#[tokio::test]
async fn the_clients_files_are_checked_for_a_new_release_each_time() {
    let server = server().await;
    let dir = std::env::temp_dir().join(format!("plinko-files-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
    std::fs::write(dir.join("plinko_client.js"), "").unwrap();
    let app = http::router(server.handle.clone(), Some(dir.clone()), false);
    for path in ["/", "/plinko_client.js", "/plans"] {
        let (status, headers, _) =
            call(&app, Request::get(path).body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-cache", "{path}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
// }}}

// a_compressed_copy_is_sent_to_a_browser_that_accepts_it {{{
#[tokio::test]
async fn a_compressed_copy_is_sent_to_a_browser_that_accepts_it() {
    let server = server().await;
    let dir = std::env::temp_dir().join(format!("plinko-files-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
    std::fs::write(dir.join("plinko_client_bg.wasm"), "plain").unwrap();
    std::fs::write(dir.join("plinko_client_bg.wasm.br"), "brotli").unwrap();
    std::fs::write(dir.join("plinko_client_bg.wasm.gz"), "gzip").unwrap();
    std::fs::write(dir.join("style.css"), "only plain").unwrap();
    let app = http::router(server.handle.clone(), Some(dir.clone()), false);
    let get = |path: &str, accepts: Option<&str>| {
        let request = Request::get(path);
        let request = match accepts {
            Some(accepts) => request.header(header::ACCEPT_ENCODING, accepts),
            None => request,
        };
        request.body(Body::empty()).unwrap()
    };
    let wasm = "/plinko_client_bg.wasm";
    let cases = [
        (wasm, Some("gzip, deflate, br"), Some("br"), "brotli"),
        (wasm, Some("gzip"), Some("gzip"), "gzip"),
        (wasm, None, None, "plain"),
        ("/style.css", Some("gzip, br"), None, "only plain"),
    ];
    for (path, accepts, encoding, body) in cases {
        let (status, headers, sent) = call(&app, get(path, accepts)).await;
        assert_eq!(status, StatusCode::OK, "{path} {accepts:?}");
        let sent_encoding = headers
            .get(header::CONTENT_ENCODING)
            .map(|e| e.to_str().unwrap());
        assert_eq!(sent_encoding, encoding, "{path} {accepts:?}");
        assert_eq!(sent, body.as_bytes(), "{path} {accepts:?}");
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "no-cache",
            "{path} {accepts:?}"
        );
        assert_eq!(
            headers[header::VARY],
            "accept-encoding",
            "{path} {accepts:?}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
// }}}

// requests_from_other_origins_are_refused {{{
#[tokio::test]
async fn requests_from_other_origins_are_refused() {
    let server = server().await;
    let login = post("/api/login", "")
        .header(header::HOST, "plinko.example.com")
        .header(header::ORIGIN, "https://evil.example.com")
        .body(login_body("admin@example.com", PASSWORD))
        .unwrap();
    assert_eq!(call(&server.app, login).await.0, StatusCode::FORBIDDEN);
    let login = post("/api/login", "")
        .header(header::HOST, "plinko.example.com")
        .header(header::ORIGIN, "https://plinko.example.com")
        .body(login_body("admin@example.com", PASSWORD))
        .unwrap();
    assert_eq!(call(&server.app, login).await.0, StatusCode::OK);
}
// }}}

// passwords_change_for_oneself_with_the_old_one_and_for_others_as_admin {{{
#[tokio::test]
async fn passwords_change_for_oneself_with_the_old_one_and_for_others_as_admin() {
    let server = server().await;
    let login = post("/api/login", "")
        .body(login_body("admin@example.com", PASSWORD))
        .unwrap();
    let cookie = cookie_of(&call(&server.app, login).await.1);
    let change = |cookie: &str, body: &str| {
        post("/api/password", "")
            .header(header::COOKIE, cookie)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let (status, _, _) = call(
        &server.app,
        change(&cookie, r#"{"current":"wrong one","new":"another one"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = call(
        &server.app,
        change(&cookie, r#"{"current":"correct horse","new":"short"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, headers, _) = call(
        &server.app,
        change(
            &cookie,
            r#"{"current":"correct horse","new":"another one"}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // the old session is gone, the response carries a new one
    let me = |cookie: &str| {
        Request::get("/api/me")
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        call(&server.app, me(&cookie)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&server.app, me(&cookie_of(&headers))).await.0,
        StatusCode::OK
    );
    let login = post("/api/login", "")
        .body(login_body("admin@example.com", "another one"))
        .unwrap();
    assert_eq!(call(&server.app, login).await.0, StatusCode::OK);
}
// }}}

// helpers {{{
type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn listen(server: &Server) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let listener = axum::serve::ListenerExt::tap_io(listener, |tcp| {
        let _ = tcp.set_nodelay(true);
    });
    tokio::spawn(axum::serve(listener, server.app.clone()).into_future());
    address
}

async fn connect(
    address: std::net::SocketAddr,
    token: &str,
) -> Result<Socket, Box<tungstenite::Error>> {
    connect_resuming(address, token, None).await
}

async fn connect_resuming(
    address: std::net::SocketAddr,
    token: &str,
    resume: Option<Resume>,
) -> Result<Socket, Box<tungstenite::Error>> {
    connect_with(address, token, &socket_query(resume)).await
}

async fn connect_with(
    address: std::net::SocketAddr,
    token: &str,
    query: &str,
) -> Result<Socket, Box<tungstenite::Error>> {
    let mut request = format!("ws://{address}/ws{query}")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        header::COOKIE,
        format!("plinko_session={token}").parse().unwrap(),
    );
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(socket, _)| socket)
        .map_err(Box::new)
}

async fn next(socket: &mut Socket) -> ServerMessage {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), socket.next())
            .await
            .expect("a message arrives")
            .expect("the socket is open")
            .unwrap();
        if let tungstenite::Message::Binary(bytes) = message {
            return codec::decode(&bytes).unwrap();
        }
    }
}

async fn quiet(socket: &mut Socket) -> bool {
    tokio::time::timeout(Duration::from_millis(300), socket.next())
        .await
        .is_err()
}

/// Whether the server closes the socket before long, after whatever else it sends
async fn closes(socket: &mut Socket) -> bool {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), socket.next()).await {
            Err(_) => return false,
            Ok(Some(Ok(tungstenite::Message::Binary(_)))) => {}
            Ok(Some(Ok(tungstenite::Message::Close(_))) | None | Some(Err(_))) => return true,
            Ok(Some(Ok(_))) => {}
        }
    }
}

async fn ask_history(socket: &mut Socket, request: u32, spec: ShortId) {
    let bytes = codec::encode(&ClientMessage::History { request, spec }).unwrap();
    socket
        .send(tungstenite::Message::Binary(bytes.into()))
        .await
        .unwrap();
}

async fn send(socket: &mut Socket, request: u32, update: TenantUpdateType) {
    let bytes = codec::encode(&ClientMessage::Update { request, update }).unwrap();
    socket
        .send(tungstenite::Message::Binary(bytes.into()))
        .await
        .unwrap();
}

/// Reads until the answer to `request`: its sequence number or why not, and what came before it
async fn answer(socket: &mut Socket, request: u32) -> (Result<u64, String>, Vec<ServerMessage>) {
    let mut before = Vec::new();
    loop {
        match next(socket).await {
            ServerMessage::Ack {
                request: r, seq, ..
            } if r == request => return (Ok(seq), before),
            ServerMessage::Rejected { request: r, error } if r == request => {
                return (Err(error), before);
            }
            other => before.push(other),
        }
    }
}
// }}}

// the_socket_needs_a_session_and_starts_with_a_snapshot {{{
#[tokio::test]
async fn the_socket_needs_a_session_and_starts_with_a_snapshot() {
    let server = server().await;
    let address = listen(&server).await;
    assert!(connect(address, "made-up").await.is_err());
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    let ServerMessage::Snapshot { seq, user, tenant } = next(&mut socket).await else {
        panic!("a snapshot comes first");
    };
    assert_eq!((seq, user, tenant.today()), (0, server.admin, today()));
    // then the schedule, which exists once the scheduling thread has run
    assert!(matches!(
        next(&mut socket).await,
        ServerMessage::Schedule { seq: 0, .. }
    ));
}
// }}}

// a_client_of_another_build_is_told_it_is_outdated {{{
#[tokio::test]
async fn a_client_of_another_build_is_told_it_is_outdated() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    for query in ["", "?build=another"] {
        let mut socket = connect_with(address, &token, query).await.unwrap();
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next()).await;
        let Ok(Some(Ok(tungstenite::Message::Close(Some(close))))) = message else {
            panic!("the socket closes at once, with a reason");
        };
        assert_eq!(u16::from(close.code), OUTDATED, "for {query:?}");
    }
}
// }}}

// updates_are_applied_in_order_and_shared_with_those_who_may_see_them {{{
#[tokio::test]
async fn updates_are_applied_in_order_and_shared_with_those_who_may_see_them() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut admin = connect(address, &token).await.unwrap();
    assert!(matches!(
        next(&mut admin).await,
        ServerMessage::Snapshot { .. }
    ));

    // a member, who sees no plans yet
    let new = NewTenantLoginUser {
        id: Uuid::nil(),
        name: "Member".to_string(),
        email: "member@example.com".to_string(),
        role: Role::Member,
    };
    send(&mut admin, 1, TenantUpdateType::User(Crud::Add(new))).await;
    assert_eq!(answer(&mut admin, 1).await.0, Ok(1));
    let member = server
        .handle
        .user_by_email("member@example.com".to_string())
        .await
        .unwrap();
    assert_ne!(member, Uuid::nil(), "the server gave it an id");
    let member_token = server.handle.store.start_session(member).unwrap();
    let mut other = connect(address, &member_token).await.unwrap();
    let ServerMessage::Snapshot { tenant, .. } = next(&mut other).await else {
        panic!("a snapshot comes first");
    };
    assert_eq!(tenant.users().len(), 2);
    assert!(tenant.plans().is_empty());

    // the admin makes a plan: the member is told nothing about it
    let plan = NewPlan {
        public: false,
        id: ShortId::new(),
        name: "Secret".to_string(),
    };
    send(
        &mut admin,
        2,
        TenantUpdateType::Plan(PlanTenantUpdate::Add(plan)),
    )
    .await;
    let (seq, before) = answer(&mut admin, 2).await;
    assert_eq!(seq, Ok(2));
    let plan = before
        .iter()
        .find_map(|m| match m {
            ServerMessage::Snapshot { tenant, .. } => tenant.plans().keys().next().copied(),
            _ => None,
        })
        .expect("the admin is sent the plan");
    while !matches!(
        next(&mut other).await,
        ServerMessage::Schedule { seq: 2, .. } | ServerMessage::ScheduleChanges { seq: 2, .. }
    ) {}
    assert!(quiet(&mut other).await);

    // a refused update is answered as such and changes nothing
    send(&mut other, 7, TenantUpdateType::SetToday(today())).await;
    assert!(answer(&mut other, 7).await.0.is_err());

    // adding the member to the plan shows it to them, as a snapshot since what they see changed
    let update = PlanUpdate::join(member);
    let update = TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
    send(&mut admin, 3, update).await;
    assert_eq!(answer(&mut admin, 3).await.0, Ok(3));
    loop {
        if let ServerMessage::Snapshot { seq, tenant, .. } = next(&mut other).await {
            assert_eq!(seq, 3);
            assert_eq!(tenant.plans()[&plan].users().len(), 2);
            break;
        }
    }
    // with the last schedule at once, as the client drops the one it had for a snapshot
    assert!(matches!(
        next(&mut other).await,
        ServerMessage::Schedule { seq: 2, .. }
    ));
}
// }}}

// starring_a_plan_is_only_shared_with_those_who_may_see_it {{{
#[tokio::test]
async fn starring_a_plan_is_only_shared_with_those_who_may_see_it() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut admin = connect(address, &token).await.unwrap();
    let new = NewPlan {
        public: false,
        id: ShortId::new(),
        name: "Secret".to_string(),
    };
    send(
        &mut admin,
        1,
        TenantUpdateType::Plan(PlanTenantUpdate::Add(new)),
    )
    .await;
    assert_eq!(answer(&mut admin, 1).await.0, Ok(1));
    let plan = *server
        .handle
        .store
        .load()
        .unwrap()
        .0
        .plans()
        .keys()
        .next()
        .unwrap();
    let new = NewTenantLoginUser {
        id: Uuid::nil(),
        name: "Member".to_string(),
        email: "member@example.com".to_string(),
        role: Role::Member,
    };
    send(&mut admin, 2, TenantUpdateType::User(Crud::Add(new))).await;
    assert_eq!(answer(&mut admin, 2).await.0, Ok(2));
    let member = server
        .handle
        .user_by_email("member@example.com".to_string())
        .await
        .unwrap();
    let member_token = server.handle.store.start_session(member).unwrap();
    let mut other = connect(address, &member_token).await.unwrap();
    assert!(matches!(
        next(&mut other).await,
        ServerMessage::Snapshot { .. }
    ));

    send(&mut admin, 3, TenantUpdateType::Favourite(plan, true)).await;
    assert_eq!(answer(&mut admin, 3).await.0, Ok(3));
    let user = TenantUpdateType::User(Crud::Add(NewTenantLoginUser {
        id: Uuid::nil(),
        name: "Another".to_string(),
        email: "another@example.com".to_string(),
        role: Role::Member,
    }));
    send(&mut admin, 4, user).await;
    assert_eq!(answer(&mut admin, 4).await.0, Ok(4));
    // the member hears of the next update but not of the star
    loop {
        match next(&mut other).await {
            ServerMessage::Update { seq: 4, .. } => break,
            ServerMessage::Schedule { .. } | ServerMessage::ScheduleChanges { .. } => {}
            _ => panic!("the member was sent the star or a snapshot"),
        }
    }
}
// }}}

// logging_out_closes_the_sockets_of_that_session {{{
#[tokio::test]
async fn logging_out_closes_the_sockets_of_that_session() {
    let server = server().await;
    let address = listen(&server).await;
    let login = post("/api/login", "")
        .body(login_body("admin@example.com", PASSWORD))
        .unwrap();
    let cookie = cookie_of(&call(&server.app, login).await.1);
    let token = cookie.strip_prefix("plinko_session=").unwrap();
    let mut socket = connect(address, token).await.unwrap();
    let other = server.handle.store.start_session(server.admin).unwrap();
    let mut elsewhere = connect(address, &other).await.unwrap();
    assert!(matches!(
        next(&mut socket).await,
        ServerMessage::Snapshot { .. }
    ));
    let logout = Request::post("/api/logout")
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&server.app, logout).await.0, StatusCode::NO_CONTENT);
    assert!(closes(&mut socket).await);
    // another session of the same person stays
    assert!(matches!(
        next(&mut elsewhere).await,
        ServerMessage::Snapshot { .. }
    ));
    send(&mut elsewhere, 1, TenantUpdateType::SetToday(today())).await;
    assert!(answer(&mut elsewhere, 1).await.0.is_err());
}
// }}}

// only_a_known_time_zone_is_taken {{{
#[tokio::test]
async fn only_a_known_time_zone_is_taken() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    let zone = |z: &str| TenantUpdateType::SetTimeZone(Some(z.to_string()));
    send(&mut socket, 1, zone("Mars/Olympus_Mons")).await;
    assert!(answer(&mut socket, 1).await.0.is_err());
    send(&mut socket, 2, zone("Pacific/Kiritimati")).await;
    assert!(answer(&mut socket, 2).await.0.is_ok());
    let (saved, _) = server.handle.store.load().unwrap();
    assert_eq!(saved.time_zone(), Some("Pacific/Kiritimati"));
    // today follows the zone, fourteen hours ahead of UTC
    assert_eq!(saved.today(), actor::today_in(Some("Pacific/Kiritimati")));
}
// }}}

// a_socket_closes_once_its_session_has_expired {{{
#[tokio::test]
async fn a_socket_closes_once_its_session_has_expired() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    assert!(matches!(
        next(&mut socket).await,
        ServerMessage::Snapshot { .. }
    ));
    // gone from the store with nothing said to the actor, as an expired session is
    server.handle.store.end_session(&token).unwrap();
    let _ = server.handle.commands.send(actor::Command::Tick);
    assert!(closes(&mut socket).await);
}
// }}}

// removing_someone_ends_their_sessions_and_closes_their_sockets {{{
#[tokio::test]
async fn removing_someone_ends_their_sessions_and_closes_their_sockets() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut admin = connect(address, &token).await.unwrap();
    let new = NewTenantLoginUser {
        id: Uuid::nil(),
        name: "Member".to_string(),
        email: "member@example.com".to_string(),
        role: Role::Member,
    };
    send(&mut admin, 1, TenantUpdateType::User(Crud::Add(new))).await;
    assert_eq!(answer(&mut admin, 1).await.0, Ok(1));
    let member = server
        .handle
        .user_by_email("member@example.com".to_string())
        .await
        .unwrap();
    let member_token = server.handle.store.start_session(member).unwrap();
    let mut other = connect(address, &member_token).await.unwrap();
    assert!(matches!(
        next(&mut other).await,
        ServerMessage::Snapshot { .. }
    ));

    send(&mut admin, 2, TenantUpdateType::User(Crud::Remove(member))).await;
    assert_eq!(answer(&mut admin, 2).await.0, Ok(2));
    assert!(closes(&mut other).await);
    let session = server.handle.store.session_user(&member_token).unwrap();
    assert_eq!(session, None);
}
// }}}

// a_burst_of_updates_ends_with_a_schedule_for_the_last {{{
#[tokio::test]
async fn a_burst_of_updates_ends_with_a_schedule_for_the_last() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    for request in 1..=10 {
        let new = NewPlan {
            public: false,
            id: ShortId::new(),
            name: "Plan".to_string(),
        };
        let add = TenantUpdateType::Plan(PlanTenantUpdate::Add(new));
        send(&mut socket, request, add).await;
    }
    assert_eq!(answer(&mut socket, 10).await.0, Ok(10));
    // the schedule can trail, but it gets there
    while !matches!(
        next(&mut socket).await,
        ServerMessage::Schedule { seq: 10, .. } | ServerMessage::ScheduleChanges { seq: 10, .. }
    ) {}
}
// }}}

// a_new_password_keeps_this_browsers_sockets_and_closes_the_others {{{
#[tokio::test]
async fn a_new_password_keeps_this_browsers_sockets_and_closes_the_others() {
    let server = server().await;
    let address = listen(&server).await;
    let login = post("/api/login", "")
        .body(login_body("admin@example.com", PASSWORD))
        .unwrap();
    let cookie = cookie_of(&call(&server.app, login).await.1);
    let token = cookie.strip_prefix("plinko_session=").unwrap();
    let mut here = connect(address, token).await.unwrap();
    let other = server.handle.store.start_session(server.admin).unwrap();
    let mut elsewhere = connect(address, &other).await.unwrap();
    for socket in [&mut here, &mut elsewhere] {
        assert!(matches!(next(socket).await, ServerMessage::Snapshot { .. }));
    }
    let change = post("/api/password", "")
        .header(header::COOKIE, &cookie)
        .body(Body::from(
            r#"{"current":"correct horse","new":"another one"}"#,
        ))
        .unwrap();
    let (status, headers, _) = call(&server.app, change).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(closes(&mut elsewhere).await);
    // this browser's socket goes on, and is the new session's: logging out of it closes it
    send(&mut here, 1, TenantUpdateType::SetToday(today())).await;
    assert!(answer(&mut here, 1).await.0.is_err());
    let logout = Request::post("/api/logout")
        .header(header::COOKIE, cookie_of(&headers))
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&server.app, logout).await.0, StatusCode::NO_CONTENT);
    assert!(closes(&mut here).await);
}
// }}}

// the_server_sets_the_clock_to_today_and_nobody_else_does {{{
#[tokio::test]
async fn the_server_sets_the_clock_to_today_and_nobody_else_does() {
    // it starts on another day, which the server corrects as it starts and is not left to a client
    let server = server_on(NaiveDate::from_ymd_opt(2024, 1, 1).unwrap()).await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    send(&mut socket, 1, TenantUpdateType::SetToday(today())).await;
    assert!(answer(&mut socket, 1).await.0.is_err());
    // the saved tenant is on today before long
    for _ in 0..100 {
        if server.handle.store.load().unwrap().0.today() == today() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the clock was not set");
}
// }}}

// every_socket_is_sent_a_heartbeat {{{
#[tokio::test]
async fn every_socket_is_sent_a_heartbeat() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    assert!(matches!(
        next(&mut socket).await,
        ServerMessage::Snapshot { .. }
    ));
    // as the actor's timer would
    let _ = server.handle.commands.send(actor::Command::Heartbeat);
    while !matches!(next(&mut socket).await, ServerMessage::Heartbeat) {}
}
// }}}

// a_client_that_stops_reading_is_dropped_and_holds_nobody_up {{{
#[tokio::test]
async fn a_client_that_stops_reading_is_dropped_and_holds_nobody_up() {
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut socket = connect(address, &token).await.unwrap();
    let stalled_token = server.handle.store.start_session(server.admin).unwrap();
    let (out, mut stalled) = tokio::sync::mpsc::channel(actor::QUEUE);
    let subscribed = server
        .handle
        .subscribe(server.admin, stalled_token, out, None);
    assert!(subscribed.await.is_some());
    // one at a time, as a person makes them, each also sent to the one that is not reading
    for request in 1..=actor::QUEUE as u32 {
        let user = TenantUpdateType::User(Crud::Add(NewTenantLoginUser {
            id: Uuid::nil(),
            name: "Member".to_string(),
            email: format!("member{request}@example.com"),
            role: Role::Member,
        }));
        send(&mut socket, request, user).await;
        assert_eq!(answer(&mut socket, request).await.0, Ok(u64::from(request)));
    }
    // what was queued is still there to read, then the queue ends
    let mut queued = 0;
    while tokio::time::timeout(Duration::from_secs(5), stalled.recv())
        .await
        .expect("the queue ends")
        .is_some()
    {
        queued += 1;
    }
    assert_eq!(queued, actor::QUEUE);
}
// }}}

// helpers {{{
/// An admin's socket, a plan, and a member who is not in it; the member's copy is at update 2
struct Shared {
    address: std::net::SocketAddr,
    admin: Socket,
    plan: ShortId,
    member: Uuid,
    member_token: String,
}

async fn shared(server: &Server) -> Shared {
    let address = listen(server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut admin = connect(address, &token).await.unwrap();
    let new = NewPlan {
        public: false,
        id: ShortId::new(),
        name: "Secret".to_string(),
    };
    send(
        &mut admin,
        1,
        TenantUpdateType::Plan(PlanTenantUpdate::Add(new)),
    )
    .await;
    assert_eq!(answer(&mut admin, 1).await.0, Ok(1));
    let new = NewTenantLoginUser {
        id: Uuid::nil(),
        name: "Member".to_string(),
        email: "member@example.com".to_string(),
        role: Role::Member,
    };
    send(&mut admin, 2, TenantUpdateType::User(Crud::Add(new))).await;
    assert_eq!(answer(&mut admin, 2).await.0, Ok(2));
    let plan = *server
        .handle
        .store
        .load()
        .unwrap()
        .0
        .plans()
        .keys()
        .next()
        .unwrap();
    let member = server
        .handle
        .user_by_email("member@example.com".to_string())
        .await
        .unwrap();
    let member_token = server.handle.store.start_session(member).unwrap();
    Shared {
        address,
        admin,
        plan,
        member,
        member_token,
    }
}

fn add_tag(name: &str) -> TenantUpdateType {
    TenantUpdateType::Tag(Crud::Add(NewTag {
        id: Uuid::nil(),
        name: name.to_string(),
    }))
}

fn seqs(updates: &[(u64, TenantUpdate)]) -> Vec<u64> {
    updates.iter().map(|(seq, _)| *seq).collect()
}
// }}}

// a_client_that_comes_back_is_sent_only_what_it_missed_and_may_see {{{
#[tokio::test]
async fn a_client_that_comes_back_is_sent_only_what_it_missed_and_may_see() {
    let server = server().await;
    let Shared {
        address,
        mut admin,
        plan,
        member,
        member_token,
    } = shared(&server).await;

    // a task in the plan the member is not in, then a tag everyone sees
    let task = PlanUpdate::Task(Crud::Add(NewTask {
        id: Uuid::nil(),
        name: "Task".to_string(),
        parent: Parent::Plan,
    }));
    let task = TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(task)));
    send(&mut admin, 3, task).await;
    assert_eq!(answer(&mut admin, 3).await.0, Ok(3));
    send(&mut admin, 4, add_tag("Tag")).await;
    assert_eq!(answer(&mut admin, 4).await.0, Ok(4));

    let resume = Resume {
        seq: 2,
        user: member,
        plans: plans_digest([]),
    };
    let mut other = connect_resuming(address, &member_token, Some(resume))
        .await
        .unwrap();
    let ServerMessage::Resumed { seq, updates } = next(&mut other).await else {
        panic!("the member resumes");
    };
    assert_eq!((seq, seqs(&updates)), (4, vec![4]));
    assert!(matches!(
        next(&mut other).await,
        ServerMessage::Schedule { .. }
    ));

    let token = server.handle.store.start_session(server.admin).unwrap();
    let resume = Resume {
        seq: 2,
        user: server.admin,
        plans: plans_digest([plan]),
    };
    let mut again = connect_resuming(address, &token, Some(resume))
        .await
        .unwrap();
    let ServerMessage::Resumed { seq, updates } = next(&mut again).await else {
        panic!("the admin resumes");
    };
    assert_eq!((seq, seqs(&updates)), (4, vec![3, 4]));
    // and is live again from there
    send(&mut admin, 5, add_tag("Another")).await;
    assert_eq!(answer(&mut admin, 5).await.0, Ok(5));
    loop {
        if let ServerMessage::Update { seq, .. } = next(&mut again).await {
            assert_eq!(seq, 5);
            break;
        }
    }
}
// }}}

// a_client_that_missed_a_change_to_what_it_sees_gets_a_snapshot {{{
#[tokio::test]
async fn a_client_that_missed_a_change_to_what_it_sees_gets_a_snapshot() {
    let server = server().await;
    let Shared {
        address,
        mut admin,
        plan,
        member,
        member_token,
    } = shared(&server).await;
    let update = PlanUpdate::join(member);
    let update = TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
    send(&mut admin, 3, update).await;
    assert_eq!(answer(&mut admin, 3).await.0, Ok(3));

    let resume = Resume {
        seq: 2,
        user: member,
        plans: plans_digest([]),
    };
    let mut other = connect_resuming(address, &member_token, Some(resume))
        .await
        .unwrap();
    let ServerMessage::Snapshot { seq, tenant, .. } = next(&mut other).await else {
        panic!("the member is sent a snapshot");
    };
    assert_eq!((seq, tenant.plans().len()), (3, 1));

    // nor does it resume from a copy with other plans than it may see
    let resume = Resume {
        seq: 3,
        user: member,
        plans: plans_digest([]),
    };
    let mut other = connect_resuming(address, &member_token, Some(resume))
        .await
        .unwrap();
    assert!(matches!(
        next(&mut other).await,
        ServerMessage::Snapshot { .. }
    ));
}
// }}}

// a_client_too_far_behind_or_from_before_a_snapshot_gets_a_snapshot {{{
#[tokio::test]
async fn a_client_too_far_behind_or_from_before_a_snapshot_gets_a_snapshot() {
    // the server moves the day on as it starts, which takes a snapshot at update 1
    let server = server_on(NaiveDate::from_ymd_opt(2024, 1, 1).unwrap()).await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut admin = connect(address, &token).await.unwrap();
    while !matches!(
        next(&mut admin).await,
        ServerMessage::Snapshot { seq: 1, .. } | ServerMessage::Update { seq: 1, .. }
    ) {}
    let resume = |seq| Resume {
        seq,
        user: server.admin,
        plans: plans_digest([]),
    };
    let mut early = connect_resuming(address, &token, Some(resume(0)))
        .await
        .unwrap();
    assert!(matches!(
        next(&mut early).await,
        ServerMessage::Snapshot { seq: 1, .. }
    ));

    let last = actor::LONGEST_RESUME as u32 + 3;
    for request in 2..=last {
        send(&mut admin, request, add_tag(&format!("Tag {request}"))).await;
        assert_eq!(answer(&mut admin, request).await.0, Ok(u64::from(request)));
    }
    let mut far = connect_resuming(address, &token, Some(resume(2)))
        .await
        .unwrap();
    assert!(matches!(
        next(&mut far).await,
        ServerMessage::Snapshot { .. }
    ));
    let mut near = connect_resuming(address, &token, Some(resume(3)))
        .await
        .unwrap();
    let ServerMessage::Resumed { updates, .. } = next(&mut near).await else {
        panic!("as far back as the limit resumes");
    };
    assert_eq!(updates.len() as u64, actor::LONGEST_RESUME);
}
// }}}

// helpers {{{
/// Reads until the schedule is for `seq` or later, taking changes as the client does, and says
/// how many changes it took
async fn follow(
    socket: &mut Socket,
    schedule: &mut Option<(u64, TenantVolatileState)>,
    seq: u64,
) -> usize {
    let mut changed = 0;
    while schedule.as_ref().is_none_or(|(at, _)| *at < seq) {
        match next(socket).await {
            ServerMessage::Schedule { seq, schedule: s } => *schedule = Some((seq, *s)),
            ServerMessage::ScheduleChanges { base, seq, changes } => {
                let (at, held) = schedule.as_mut().expect("changes follow a whole schedule");
                assert_eq!(*at, base);
                held.apply_changes(*changes);
                *at = seq;
                changed += 1;
            }
            _ => {}
        }
    }
    changed
}

/// The id of what request `request` made
async fn made(socket: &mut Socket, request: u32) -> Uuid {
    loop {
        if let ServerMessage::Ack {
            request: r,
            created: Some(Created::Item(id)),
            ..
        } = next(socket).await
            && r == request
        {
            return id;
        }
    }
}
// }}}

// a_schedule_sent_as_changes_ends_as_the_whole_one_would {{{
#[tokio::test]
async fn a_schedule_sent_as_changes_ends_as_the_whole_one_would() {
    let server = server().await;
    let Shared {
        address,
        mut admin,
        plan,
        member,
        member_token,
    } = shared(&server).await;
    // the member works in this plan, the admin in one the member does not see
    let new = NewPlan {
        public: false,
        id: ShortId::new(),
        name: "Hidden".to_string(),
    };
    send(
        &mut admin,
        3,
        TenantUpdateType::Plan(PlanTenantUpdate::Add(new)),
    )
    .await;
    assert_eq!(answer(&mut admin, 3).await.0, Ok(3));
    let hidden = *server
        .handle
        .store
        .load()
        .unwrap()
        .0
        .plans()
        .keys()
        .find(|p| **p != plan)
        .unwrap();
    let update = PlanUpdate::join(member);
    let update = TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
    send(&mut admin, 4, update).await;
    assert_eq!(answer(&mut admin, 4).await.0, Ok(4));
    let mut other = connect(address, &member_token).await.unwrap();
    let mut followed = None;
    follow(&mut other, &mut followed, 4).await;

    let in_plan =
        |plan, update| TenantUpdateType::Plan(PlanTenantUpdate::Update(plan, Box::new(update)));
    let mut request = 4;
    let mut tasks = Vec::new();
    for plan in [plan, hidden, plan, hidden] {
        request += 1;
        let new = PlanUpdate::Task(Crud::Add(NewTask {
            id: Uuid::nil(),
            name: "Task".to_string(),
            parent: Parent::Plan,
        }));
        send(&mut admin, request, in_plan(plan, new)).await;
        tasks.push((plan, made(&mut admin, request).await));
    }
    for days in [3, 5, 2] {
        for (plan, task) in &tasks {
            request += 1;
            let worker = if *plan == hidden {
                server.admin
            } else {
                member
            };
            let patch = TaskPatch {
                id: *task,
                duration: Some(days),
                allocations: Some(vec![Allocation::new(Worker::User(worker), 4)]),
                ..Default::default()
            };
            send(
                &mut admin,
                request,
                in_plan(*plan, PlanUpdate::Task(Crud::Update(patch))),
            )
            .await;
            answer(&mut admin, request).await.0.unwrap();
        }
    }
    let last = u64::from(request);
    assert!(follow(&mut other, &mut followed, last).await > 0);

    let mut fresh = connect(address, &member_token).await.unwrap();
    let mut whole = None;
    follow(&mut fresh, &mut whole, last).await;
    assert_eq!(followed, whole);
    let (_, schedule) = whole.unwrap();
    assert_eq!(schedule.plans.keys().collect::<Vec<_>>(), vec![&plan]);
    // the hidden plan's work is there, unnamed
    let days = schedule.users[&server.admin].assignments.values().flatten();
    let plans: HashSet<ShortId> = days.map(|a| a.plan).collect();
    assert_eq!(plans, HashSet::from([ShortId::default()]));
}
// }}}

// a_spec_s_history_is_sent_only_to_those_who_see_it {{{
#[tokio::test]
async fn a_spec_s_history_is_sent_only_to_those_who_see_it() {
    use plinko::requirements::{
        spec::Access,
        update::{NewSpec, SpecTenantUpdate, SpecUpdate},
    };
    let server = server().await;
    let address = listen(&server).await;
    let token = server.handle.store.start_session(server.admin).unwrap();
    let mut admin = connect(address, &token).await.unwrap();
    let new = NewSpec {
        id: ShortId::new(),
        name: "Rover".to_string(),
        access: Access::Private,
    };
    send(
        &mut admin,
        1,
        TenantUpdateType::Spec(SpecTenantUpdate::Add(new)),
    )
    .await;
    assert_eq!(answer(&mut admin, 1).await.0, Ok(1));
    let spec = *server
        .handle
        .store
        .load()
        .unwrap()
        .0
        .specs()
        .keys()
        .next()
        .unwrap();
    let rename = SpecUpdate::Rename("Rover 2".to_string());
    let update = TenantUpdateType::Spec(SpecTenantUpdate::Update(spec, Box::new(rename)));
    send(&mut admin, 2, update).await;
    assert_eq!(answer(&mut admin, 2).await.0, Ok(2));
    ask_history(&mut admin, 3, spec).await;
    loop {
        match next(&mut admin).await {
            ServerMessage::History {
                request: 3,
                entries,
                head,
                ..
            } => {
                assert_eq!(entries.len(), 2);
                assert_eq!(entries[1].hash, head);
                break;
            }
            ServerMessage::Rejected { .. } => panic!("the admin sees the spec"),
            _ => {}
        }
    }
    let new = NewTenantLoginUser {
        id: Uuid::nil(),
        name: "Member".to_string(),
        email: "member@example.com".to_string(),
        role: Role::Member,
    };
    send(&mut admin, 4, TenantUpdateType::User(Crud::Add(new))).await;
    assert_eq!(answer(&mut admin, 4).await.0, Ok(3));
    let member = server
        .handle
        .user_by_email("member@example.com".to_string())
        .await
        .unwrap();
    let member_token = server.handle.store.start_session(member).unwrap();
    let mut other = connect(address, &member_token).await.unwrap();
    ask_history(&mut other, 1, spec).await;
    assert!(answer(&mut other, 1).await.0.is_err());
}
// }}}
