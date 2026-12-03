mod api;
mod availability;
mod card;
mod chart_edit;
mod collection;
mod context;
mod data;
mod datepicker;
mod draft;
mod edit_keys;
mod editor;
mod escape;
mod finder;
mod format;
mod forms;
mod fuzzy;
mod gantt;
mod guard;
mod help;
mod home;
mod icons;
mod keyscope;
mod login;
mod mine;
mod model;
mod nav;
mod people;
mod person;
mod plan;
mod plans;
mod popup;
mod preferences;
mod rulecalendar;
mod searchlist;
mod session;
mod settings;
mod shared;
mod shell;
mod spec;
mod specs;
mod sync;
mod tenant;
mod ties;
mod ui;
mod views;

use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::prelude::wasm_bindgen;

use crate::{login::Login, shell::Shell, sync::Sync};

#[component]
fn App() -> impl IntoView {
    let sync = Sync::new();
    escape::listen();
    keyscope::listen();
    escape::release_clicks();
    escape::reveal_on_touch();
    provide_context(sync);
    provide_context(nav::Reveal(RwSignal::new(None)));
    format::provide_preferences();
    let booted = RwSignal::new(false);
    spawn_local(async move {
        // a server that cannot be reached shows the login, which says so
        if let Ok(Some(profile)) = api::me().await {
            sync.me.set(Some(profile));
            sync.connect();
        }
        booted.set(true);
    });
    view! {
        <Show when=move || booted.get() fallback=|| view! { <p class="loading">"Loading…"</p> }>
            <Show when=move || sync.me.with(Option::is_some) fallback=|| view! { <Login /> }>
                <Show
                    when=move || sync.tenant.with(Option::is_some)
                    fallback=|| view! { <p class="loading">"Loading your plans…"</p> }
                >
                    <Shell />
                </Show>
            </Show>
        </Show>
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}
