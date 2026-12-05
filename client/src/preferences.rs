//! The signed-in person's name, password, date display, and tokens for agents.

// modules {{{
use leptos::{prelude::*, task::spawn_local};
use plinko::{
    common::crud::Crud,
    multitenancy::{tenant_update::TenantUpdateType, user::TenantLoginUserPatch},
    protocol::{MadeToken, NewToken, TokenInfo},
};

use crate::{
    api,
    format::{DateFormat, WeekStart, use_preferences},
    keyscope::{Table, marked},
    nav::{Availability, Route},
    popup::{Popup, use_open_popup},
    ui::{Back, Field, KeyLabel, Select, Text, Toggle, use_sync},
};
// }}}

// keys {{{
pub static PREFERENCES_KEYS: Table = Table {
    name: "Preferences",
    rows: &[
        marked(&["n"], "Type your display name"),
        marked(&["e"], "Type your email"),
        marked(&["c"], "Change your password, from your current one"),
        marked(&["f"], "Choose how dates show"),
        marked(&["w"], "Choose the day weeks start on"),
        marked(&["a"], "Edit your availability"),
        marked(&["t"], "Type the name of a new token for an agent"),
    ],
    parent: None,
    leave: None,
};
// }}}

// Preferences {{{
#[component]
pub fn Preferences() -> impl IntoView {
    crate::keyscope::listen_page((), |_| Some(&PREFERENCES_KEYS));
    view! {
        <div class="people">
            <Back to=Route::Home />
            <h1>"Preferences"</h1>
            <Profile />
            <Password />
            <Display />
            <Tokens />
        </div>
    }
}
// }}}

// Profile {{{
#[component]
fn Profile() -> impl IntoView {
    let sync = use_sync();
    let me = sync.me.get_untracked().map(|m| m.id).unwrap_or_default();
    // as saved now, which a save since the page opened has changed
    let saved = move || {
        sync.tenant
            .with_untracked(|t| {
                let user = t.as_ref()?.users().get(&me)?;
                Some((user.name().to_string(), user.email().to_string()))
            })
            .unwrap_or_default()
    };
    let (old_name, old_email) = saved();
    let name = RwSignal::new(old_name);
    let email = RwSignal::new(old_email);
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (old_name, old_email) = saved();
        let (name, email) = (name.get_untracked(), email.get_untracked());
        let patch = TenantLoginUserPatch {
            id: me,
            name: (name != old_name && !name.trim().is_empty()).then_some(name),
            email: (email != old_email && !email.trim().is_empty()).then_some(email),
            ..Default::default()
        };
        if patch.name.is_some() || patch.email.is_some() {
            sync.send(TenantUpdateType::User(Crud::Update(patch)));
        }
    };
    view! {
        <section>
            <h2>"Profile"</h2>
            <form class="form" on:submit=save>
                <Field label="Display Name" key='N'>
                    <Text value=name on_input=Callback::new(move |v| name.set(v)) />
                </Field>
                <Field label="Email" key='E'>
                    <Text value=email on_input=Callback::new(move |v| email.set(v)) kind="email" />
                </Field>
                <button type="submit" class="primary">"Save Profile"</button>
            </form>
        </section>
    }
}
// }}}

// Password {{{
#[component]
fn Password() -> impl IntoView {
    let current = RwSignal::new(String::new());
    let new = RwSignal::new(String::new());
    let again = RwSignal::new(String::new());
    let result = RwSignal::new(None::<Result<(), String>>);
    let change = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if new.get_untracked() != again.get_untracked() {
            result.set(Some(Err("The new passwords do not match".to_string())));
            return;
        }
        spawn_local(async move {
            let done =
                api::change_password(None, Some(&current.get_untracked()), &new.get_untracked())
                    .await;
            if done.is_ok() {
                current.set(String::new());
                new.set(String::new());
                again.set(String::new());
            }
            result.set(Some(done));
        });
    };
    view! {
        <section>
            <h2>"Change Password"</h2>
            <form class="form" on:submit=change>
                <Field label="Current Password" key='C'>
                    <Text value=current on_input=Callback::new(move |v| current.set(v)) kind="password" />
                </Field>
                <Field label="New Password">
                    <Text value=new on_input=Callback::new(move |v| new.set(v)) kind="password" />
                </Field>
                <Field label="Confirm New Password">
                    <Text value=again on_input=Callback::new(move |v| again.set(v)) kind="password" />
                </Field>
                {move || match result.get() {
                    Some(Err(why)) => view! { <p class="error">{why}</p> }.into_any(),
                    Some(Ok(())) => view! { <p class="small">"Password changed"</p> }.into_any(),
                    None => ().into_any(),
                }}
                <button type="submit" class="primary">"Change Password"</button>
            </form>
        </section>
    }
}
// }}}

// Display {{{
#[component]
fn Display() -> impl IntoView {
    let sync = use_sync();
    let prefs = use_preferences();
    let me = sync.me.get_untracked().map(|m| m.id).unwrap_or_default();
    let open_popup = use_open_popup();
    view! {
        <section>
            <h2>"Display"</h2>
            <Field label="Date Format" key='F'>
                <Select
                    value=Signal::derive(move || prefs.date_format.get().label().to_string())
                    options=Signal::stored(
                        DateFormat::ALL.map(|f| (f.label().to_string(), f.label().to_string())).to_vec(),
                    )
                    on_change=Callback::new(move |v: String| {
                        if let Some(f) = DateFormat::ALL.into_iter().find(|f| f.label() == v) {
                            prefs.date_format.set(f);
                        }
                    })
                />
            </Field>
            <Field label="Week Starts On" key='W'>
                <Select
                    value=Signal::derive(move || prefs.week_start.get().label().to_string())
                    options=Signal::stored(
                        WeekStart::ALL.map(|w| (w.label().to_string(), w.label().to_string())).to_vec(),
                    )
                    on_change=Callback::new(move |v: String| {
                        if let Some(w) = WeekStart::ALL.into_iter().find(|w| w.label() == v) {
                            prefs.week_start.set(w);
                        }
                    })
                />
            </Field>
            <button type="button" class="quiet" data-key="a" on:click=move |_| open_popup.run(Popup::Hours(Availability::User(me)))><KeyLabel text="Edit my availability" key='a' /></button>
        </section>
    }
}
// }}}

// Tokens {{{
/// How long a new token lasts, in days, `None` until revoked
const LIFETIMES: [(&str, Option<u32>); 4] = [
    ("30 days", Some(30)),
    ("90 days", Some(90)),
    ("1 year", Some(365)),
    ("Until revoked", None),
];

/// Tokens agents sign in to `/mcp` with: made, shown once, listed with when each was last used,
/// and revoked
#[component]
fn Tokens() -> impl IntoView {
    let tokens = RwSignal::new(Vec::<TokenInfo>::new());
    let problem = RwSignal::new(None::<String>);
    let made = RwSignal::new(None::<MadeToken>);
    let name = RwSignal::new(String::new());
    let lifetime = RwSignal::new(LIFETIMES[1].0.to_string());
    let writes = RwSignal::new(false);
    let refresh = move || {
        spawn_local(async move {
            match api::tokens().await {
                Ok(all) => tokens.set(all),
                Err(why) => problem.set(Some(why)),
            }
        });
    };
    refresh();
    let make = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let days = LIFETIMES
            .iter()
            .find(|(label, _)| *label == lifetime.get_untracked())
            .and_then(|(_, days)| *days);
        let new = NewToken {
            name: name.get_untracked(),
            days,
            writes: writes.get_untracked(),
        };
        spawn_local(async move {
            match api::make_token(&new).await {
                Ok(token) => {
                    problem.set(None);
                    name.set(String::new());
                    made.set(Some(token));
                    refresh();
                }
                Err(why) => problem.set(Some(why)),
            }
        });
    };
    let revoke = move |id: uuid::Uuid| {
        spawn_local(async move {
            if let Err(why) = api::revoke_token(id).await {
                problem.set(Some(why));
            }
            if made.with_untracked(|m| m.as_ref().is_some_and(|m| m.info.id == id)) {
                made.set(None);
            }
            refresh();
        });
    };
    let origin = web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_default();
    view! {
        <section class="tokens">
            <h2>"Tokens for Agents"</h2>
            <p class="small">
                "An AI agent, such as Claude Code, works in Plinko through its MCP server, signed in "
                "with one of these. It acts as you, sees what you see, and can try any change as a dry "
                "run; only a token that can change things makes them."
            </p>
            <form class="form" on:submit=make>
                <Field label="Token Name" key='T'>
                    <Text value=name on_input=Callback::new(move |v| name.set(v)) placeholder="What uses it, as Release agent" />
                </Field>
                <Field label="Lasts">
                    <Select
                        value=lifetime
                        options=Signal::stored(LIFETIMES.iter().map(|(l, _)| (l.to_string(), l.to_string())).collect())
                        on_change=Callback::new(move |v| lifetime.set(v))
                    />
                </Field>
                <div class="field">
                    <span>"Can Change Things"</span>
                    <Toggle on=writes on_change=Callback::new(move |on| writes.set(on)) label="Can change things, not only read and try" />
                </div>
                <button type="submit" class="primary">"Make Token"</button>
            </form>
            {move || problem.get().map(|why| view! { <p class="error">{why}</p> })}
            {move || made.get().map(|m| {
                let command = format!(
                    "claude mcp add --transport http plinko {origin}/mcp --header \"Authorization: Bearer {}\"",
                    m.token
                );
                view! {
                    <div class="newtoken">
                        <p><strong>{format!("{} is made.", m.info.name)}</strong>" Copy it now: it is not shown again."</p>
                        <code class="tokentext">{m.token.clone()}</code>
                        <p class="small">"To use it in Claude Code:"</p>
                        <code class="tokentext">{command}</code>
                        <button type="button" class="quiet" on:click=move |_| made.set(None)>"Done"</button>
                    </div>
                }
            })}
            <ul class="tokenlist">
                <For each=move || tokens.get() key=|t| t.clone() children=move |t| {
                    let id = t.id;
                    let when = |seconds: Option<i64>| {
                        seconds
                            .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                            .map(|d| crate::format::day(d.date_naive()))
                    };
                    let facts = [
                        Some(if t.writes { "Changes things".to_string() } else { "Reads and tries".to_string() }),
                        when(Some(t.created)).map(|d| format!("made {d}")),
                        Some(match when(t.expires) { Some(d) => format!("expires {d}"), None => "never expires".to_string() }),
                        Some(match when(t.last_used) { Some(d) => format!("last used {d}"), None => "never used".to_string() }),
                    ];
                    let facts: Vec<String> = facts.into_iter().flatten().collect();
                    view! {
                        <li>
                            <strong>{t.name.clone()}</strong>
                            <span class="small">{facts.join(", ")}</span>
                            <button type="button" class="quiet danger" on:click=move |_| revoke(id)>"Revoke"</button>
                        </li>
                    }
                } />
                <Show when=move || tokens.with(Vec::is_empty)>
                    <li class="small">"No tokens yet"</li>
                </Show>
            </ul>
        </section>
    }
}
// }}}
