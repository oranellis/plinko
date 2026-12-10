//! HTTP: logging in and out, passwords, agents' tokens, the WebSocket, MCP for agents, and the
//! client's files.

// modules {{{
use std::{path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::sync::mpsc;
use tower_http::services::{ServeDir, ServeFile};
use uuid::Uuid;

use crate::{
    codec,
    net::{
        actor::{self, Command, Handle},
        mcp,
    },
    protocol::{BUILD, ClientMessage, MadeToken, NewToken, OUTDATED, Profile, Resume},
    store::{Store, auth::SESSION_LIFETIME},
};
// }}}

// constants {{{
const COOKIE: &str = "plinko_session";
const MIN_PASSWORD_LENGTH: usize = 8;
/// Far more than any change a person makes, and little enough that no one change holds the
/// tenant up
const MAX_MESSAGE: usize = 1 << 20;
/// Each hash takes tens of megabytes, so only this many at once
const HASHES_AT_ONCE: usize = 4;
const LONGEST_TOKEN_NAME: usize = 100;
/// Ten years, past which a token might as well never expire
const MOST_TOKEN_DAYS: u32 = 3650;
// }}}

#[derive(Clone)]
struct AppState {
    handle: Handle,
    /// Off only for local tests over plain HTTP
    secure_cookies: bool,
    hashing: Arc<tokio::sync::Semaphore>,
}

// AppState supporting types {{{
#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct ChangePassword {
    /// The caller's own if left out
    user: Option<Uuid>,
    /// Needed to change one's own
    current: Option<String>,
    new: String,
}

/// A `Resume`, if all there
#[derive(Deserialize)]
struct SocketQuery {
    build: Option<String>,
    seq: Option<u64>,
    user: Option<Uuid>,
    plans: Option<u64>,
}
// }}}

// router {{{
pub fn router(handle: Handle, files: Option<PathBuf>, secure_cookies: bool) -> Router {
    let state = AppState {
        handle,
        secure_cookies,
        hashing: Arc::new(tokio::sync::Semaphore::new(HASHES_AT_ONCE)),
    };
    let app = Router::new()
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/me", get(me))
        .route("/api/password", post(password))
        .route("/api/tokens", get(tokens).post(make_token))
        .route("/api/tokens/{id}", delete(revoke_token))
        .route("/mcp", post(mcp_post).get(no_stream).delete(no_stream))
        .route("/ws", get(socket))
        .with_state(state);
    match files {
        Some(dir) => {
            // a release build has a .br and a .gz beside each large file, sent instead when the
            // browser accepts them; without them the file itself is sent
            let index = ServeFile::new(dir.join("index.html"))
                .precompressed_br()
                .precompressed_gzip();
            let files = ServeDir::new(dir)
                .precompressed_br()
                .precompressed_gzip()
                .fallback(index);
            app.fallback_service(files)
                .layer(axum::middleware::map_response(revalidated))
        }
        None => app,
    }
}

/// The client's files keep their names from one release to the next, so the browser checks
/// them each time, which costs only a not modified while they are the same. A file may be sent
/// compressed, so a cache must keep a copy for each encoding asked for.
async fn revalidated(mut response: Response) -> Response {
    let headers = response.headers_mut();
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    headers.append(header::VARY, HeaderValue::from_static("accept-encoding"));
    response
}
// }}}

// helpers {{{
/// The session cookie goes with every request, the WebSocket too, so anything that changes state
/// or opens the socket must come from the page's own origin
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        // not a browser
        return true;
    };
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let origin = origin.to_str().ok().and_then(|o| o.split("://").nth(1));
    host.is_some() && host == origin
}

fn token(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    let found = cookies
        .split(';')
        .find_map(|c| c.trim().strip_prefix(&format!("{COOKIE}=")));
    found.map(str::to_string)
}

async fn user_of(state: &AppState, headers: &HeaderMap) -> Option<Uuid> {
    let token = token(headers)?;
    state.handle.store.session_user(&token).ok()?
}

fn session_cookie(state: &AppState, token: &str, lifetime: u64) -> (HeaderName, HeaderValue) {
    let secure = if state.secure_cookies { "; Secure" } else { "" };
    let cookie =
        format!("{COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={lifetime}{secure}");
    let value = HeaderValue::from_str(&cookie).expect("a cookie is plain text");
    (header::SET_COOKIE, value)
}

/// Off the async threads, since hashing a password takes a while
async fn blocking<T: Send + 'static>(
    store: &Arc<Store>,
    call: impl FnOnce(&Store) -> crate::common::error::PlinkoResult<T> + Send + 'static,
) -> Option<T> {
    let store = store.clone();
    tokio::task::spawn_blocking(move || call(&store).ok())
        .await
        .ok()?
}

/// `blocking`, waiting its turn among the others that hash a password
async fn hashing<T: Send + 'static>(
    state: &AppState,
    call: impl FnOnce(&Store) -> crate::common::error::PlinkoResult<T> + Send + 'static,
) -> Option<T> {
    let _turn = state.hashing.acquire().await.ok()?;
    blocking(&state.handle.store, call).await
}
// }}}

// login {{{
async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(login): Json<Login>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let user = state.handle.user_by_email(login.email).await;
    let store = state.handle.store.clone();
    let checked = hashing(&state, move |s| {
        s.check_password(user.unwrap_or_default(), &login.password)
    })
    .await;
    let (Some(user), Some(true)) = (user, checked) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(token) = blocking(&store, move |s| s.start_session(user)).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let cookie = session_cookie(&state, &token, SESSION_LIFETIME.as_secs());
    match state.handle.profile(user).await {
        Some(profile) => ([cookie], Json(profile)).into_response(),
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}
// }}}

// logout {{{
async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some(token) = token(&headers) {
        let _ = state.handle.store.end_session(&token);
        let _ = state.handle.commands.send(Command::SessionEnded(token));
    }
    ([session_cookie(&state, "", 0)], StatusCode::NO_CONTENT).into_response()
}
// }}}

// me {{{
async fn me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = user_of(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match state.handle.profile(user).await {
        Some(profile) => Json::<Profile>(profile).into_response(),
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}
// }}}

// password {{{
/// Anyone may change their own password given the current one, an admin may set anyone's
async fn password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(change): Json<ChangePassword>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(me) = user_of(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if change.new.chars().count() < MIN_PASSWORD_LENGTH {
        return (StatusCode::BAD_REQUEST, "the password is too short").into_response();
    }
    let target = change.user.unwrap_or(me);
    let admin = state.handle.profile(me).await.is_some_and(|p| p.admin);
    let store = state.handle.store.clone();
    if target == me {
        let current = change.current.unwrap_or_default();
        let checked = hashing(&state, move |s| s.check_password(me, &current)).await;
        if checked != Some(true) {
            return StatusCode::FORBIDDEN.into_response();
        }
    } else if !admin || state.handle.profile(target).await.is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let new = change.new;
    let set = hashing(&state, move |s| {
        s.set_password(target, &new)?;
        s.end_sessions_of(target)
    })
    .await;
    if set.is_none() {
        let _ = state.handle.commands.send(Command::SessionsOfEnded(target));
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    if target != me {
        let _ = state.handle.commands.send(Command::SessionsOfEnded(target));
        return StatusCode::NO_CONTENT.into_response();
    }
    // changing your own password ends every session, so this one starts again. This browser's
    // sockets go on under it: closed, they would reconnect with the old cookie and be logged out.
    let Some(fresh) = blocking(&store, move |s| s.start_session(me)).await else {
        let _ = state.handle.commands.send(Command::SessionsOfEnded(me));
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let renewed = Command::SessionRenewed {
        user: me,
        old: token(&headers),
        new: fresh.clone(),
    };
    let _ = state.handle.commands.send(renewed);
    let cookie = session_cookie(&state, &fresh, SESSION_LIFETIME.as_secs());
    ([cookie], StatusCode::NO_CONTENT).into_response()
}
// }}}

// tokens {{{
/// The signed-in user's tokens for agents
async fn tokens(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = user_of(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match blocking(&state.handle.store, move |s| s.tokens_of(user)).await {
        Some(tokens) => Json(tokens).into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn make_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(new): Json<NewToken>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(user) = user_of(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let name = new.name.trim().to_string();
    if name.is_empty() || name.chars().count() > LONGEST_TOKEN_NAME {
        return (
            StatusCode::BAD_REQUEST,
            "a token needs a name, of up to 100 characters",
        )
            .into_response();
    }
    let days = new.days.map(|d| d.clamp(1, MOST_TOKEN_DAYS));
    let lifetime = days.map(|d| std::time::Duration::from_secs(u64::from(d) * 24 * 60 * 60));
    let made = blocking(&state.handle.store, move |s| {
        s.make_token(user, &name, lifetime, new.writes)
    })
    .await;
    match made {
        Some((token, info)) => Json(MadeToken { token, info }).into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn revoke_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(user) = user_of(&state, &headers).await else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match blocking(&state.handle.store, move |s| s.revoke_token(user, id)).await {
        Some(true) => StatusCode::NO_CONTENT.into_response(),
        Some(false) => StatusCode::NOT_FOUND.into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
// }}}

// mcp {{{
/// An agent's message, signed in with its token alone: a session's cookie is no use here, and a
/// token is no use anywhere else. A page of another origin is refused, against DNS rebinding.
async fn mcp_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.trim().to_string());
    let token = match bearer {
        Some(bearer) => blocking(&state.handle.store, move |s| s.token_user(&bearer))
            .await
            .flatten(),
        None => None,
    };
    let Some(token) = token else {
        let challenge = (
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"plinko\""),
        );
        let why = "An agent signs in with a token made in Preferences, sent as \
            Authorization: Bearer <token>";
        return (StatusCode::UNAUTHORIZED, [challenge], why).into_response();
    };
    let message: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(e) => {
            let refused = serde_json::json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("That is not JSON: {e}") },
            });
            return (StatusCode::BAD_REQUEST, Json(refused)).into_response();
        }
    };
    match mcp::handle(&state.handle, token, &message).await {
        Some(answer) => Json(answer).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// Nothing is pushed to agents, so there is no stream to open, and no session to end
async fn no_stream() -> Response {
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}
// }}}

// socket {{{
async fn socket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SocketQuery>,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (Some(token), Some(user)) = (token(&headers), user_of(&state, &headers).await) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    // a page can only read the close code of a socket that opened, not the status of a refusal
    if query.build.as_deref() != Some(BUILD) {
        return upgrade.on_upgrade(|mut socket| async move {
            let close = CloseFrame {
                code: OUTDATED,
                reason: "another build".into(),
            };
            let _ = socket.send(Message::Close(Some(close))).await;
        });
    }
    let resume = match query {
        SocketQuery {
            seq: Some(seq),
            user: Some(user),
            plans: Some(plans),
            ..
        } => Some(Resume { seq, user, plans }),
        _ => None,
    };
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| serve(state.handle, user, token, resume, socket))
}
// }}}

// serve {{{
/// Until either side closes; the actor closes when the session ends
async fn serve(
    handle: Handle,
    user: Uuid,
    token: String,
    resume: Option<Resume>,
    socket: WebSocket,
) {
    let (mut sink, mut stream) = socket.split();
    let (out, mut outgoing) = mpsc::channel(actor::QUEUE);
    let Some(subscriber) = handle.subscribe(user, token, out, resume).await else {
        return;
    };
    let mut sending = tokio::spawn(async move {
        while let Some(message) = outgoing.recv().await {
            let Ok(bytes) = codec::encode(&message) else {
                continue;
            };
            if sink.send(Message::Binary(bytes.into())).await.is_err() {
                return;
            }
        }
        let _ = sink.send(Message::Close(None)).await;
    });
    loop {
        let message = tokio::select! {
            message = stream.next() => message,
            _ = &mut sending => break,
        };
        let Some(Ok(message)) = message else {
            break;
        };
        match message {
            Message::Binary(bytes) => {
                let command = match codec::decode(&bytes) {
                    Ok(ClientMessage::Update { request, update }) => Command::Update {
                        subscriber,
                        request,
                        update,
                    },
                    Ok(ClientMessage::History { request, spec }) => Command::History {
                        subscriber,
                        request,
                        spec,
                    },
                    Err(_) => break,
                };
                if handle.commands.send(command).is_err() {
                    break;
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = handle.commands.send(Command::Unsubscribe(subscriber));
    sending.abort();
}
// }}}
