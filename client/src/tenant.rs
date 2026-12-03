//! The tenant's own settings: its name, the time zone its days follow, and the hours new people
//! and plans start with. Only admins see or change them.

// modules {{{
use leptos::prelude::*;
use plinko::multitenancy::tenant_update::TenantUpdateType;
use wasm_bindgen::{JsCast, JsValue};

use crate::{
    format,
    keyscope::{Table, marked},
    nav::{Availability, Route},
    popup::{Popup, use_open_popup},
    ui::{Back, Choice, Field, KeyLabel, Picker, Text, use_sync},
};
// }}}

// keys {{{
pub static TENANT_KEYS: Table = Table {
    name: "Tenant Settings",
    rows: &[
        marked(&["n"], "Type the tenant's name"),
        marked(&["z"], "Find its time zone"),
        marked(&["u"], "Use UTC"),
        marked(&["d"], "Edit the default hours"),
    ],
    parent: None,
    leave: None,
};
// }}}

// TenantSettings {{{
#[component]
pub fn TenantSettings() -> impl IntoView {
    let sync = use_sync();
    let admin = Memo::new(move |_| sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin)));
    crate::keyscope::listen_page((), |_| Some(&TENANT_KEYS));
    view! {
        <div class="people">
            <Back to=Route::Home />
            <h1>"Tenant Settings"</h1>
            <Show
                when=move || admin.get()
                fallback=|| view! { <p class="small">"Only admins change the tenant's settings."</p> }
            >
                <Name />
                <TimeZone />
                <DefaultHours />
                <Descriptors />
            </Show>
        </div>
    }
}
// }}}

// Descriptors {{{
/// What people listed on a requirement are to it, offered in every spec
#[component]
fn Descriptors() -> impl IntoView {
    let sync = use_sync();
    let all = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                Some(
                    t.as_ref()?
                        .descriptors()
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default()
    });
    let typed = RwSignal::new(String::new());
    let add = move || {
        let text = typed.get_untracked().trim().to_string();
        if !text.is_empty() {
            sync.send(TenantUpdateType::Descriptor(text, true));
            typed.set(String::new());
        }
    };
    view! {
        <section>
            <h2>"People Descriptors"</h2>
            <p class="small">
                "What someone listed on a requirement is to it, as the letters of RACI. These are "
                "offered in every spec, before what each spec pins."
            </p>
            <div class="defaultlinks">
                <For each=move || all.get() key=|d| d.clone() children=move |d| {
                    let gone = d.clone();
                    view! {
                        <span class="chip">
                            {d}
                            <button type="button" class="plain" aria-label="Remove" on:click=move |_| sync.send(TenantUpdateType::Descriptor(gone.clone(), false))>"✕"</button>
                        </span>
                    }
                } />
            </div>
            <div class="row">
                <input
                    type="text"
                    placeholder="Add a descriptor, as Accountable"
                    prop:value=move || typed.get()
                    on:input=move |ev| typed.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); add(); }
                />
                <button type="button" on:click=move |_| add()>"Add"</button>
            </div>
        </section>
    }
}
// }}}

// Name {{{
#[component]
fn Name() -> impl IntoView {
    let sync = use_sync();
    let saved = move || {
        sync.tenant
            .with_untracked(|t| t.as_ref().map(|t| t.name().to_string()))
            .unwrap_or_default()
    };
    let name = RwSignal::new(saved());
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let typed = name.get_untracked().trim().to_string();
        if !typed.is_empty() && typed != saved() {
            sync.send(TenantUpdateType::Rename(typed));
        }
    };
    view! {
        <section>
            <h2>"Name"</h2>
            <form class="form" on:submit=save>
                <Field label="Name, shown at the top of every page" key='N'>
                    <Text value=name on_input=Callback::new(move |v| name.set(v)) />
                </Field>
                <button type="submit" class="primary">"Save Name"</button>
            </form>
        </section>
    }
}
// }}}

// TimeZone {{{
#[component]
fn TimeZone() -> impl IntoView {
    let sync = use_sync();
    let zone = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().and_then(|t| t.time_zone().map(str::to_string)))
    });
    let today = Memo::new(move |_| sync.tenant.with(|t| t.as_ref().map(|t| t.today())));
    let here = browser_zone();
    let choices = Signal::stored(
        zones()
            .into_iter()
            .map(|z| Choice::new(z.clone(), z.replace('_', " "), ""))
            .collect::<Vec<_>>(),
    );
    let set = move |zone: Option<String>| sync.send(TenantUpdateType::SetTimeZone(zone));
    view! {
        <section>
            <h2>"Time Zone"</h2>
            <p class="small">
                "The day changes at midnight here, which decides what is today for everyone. "
                {move || today.get().map(|d| format!("Today is {} there.", format::day(d)))}
            </p>
            <Field label="Zone" key='Z'>
                <Picker
                    value=Signal::derive(move || zone.get().unwrap_or_default())
                    choices=choices
                    on_change=Callback::new(move |z: String| set(Some(z)))
                    placeholder="UTC"
                />
            </Field>
            <div class="row">
                {here.map(|here| {
                    let label = format!("Use this browser's, {}", here.replace('_', " "));
                    let chosen = here.clone();
                    view! {
                        <button
                            type="button"
                            class="quiet"
                            disabled=move || zone.with(|z| z.as_deref() == Some(here.as_str()))
                            on:click=move |_| set(Some(chosen.clone()))
                        >{label}</button>
                    }
                })}
                <button type="button" class="quiet" data-key="u" disabled=move || zone.with(Option::is_none) on:click=move |_| set(None)><KeyLabel text="Use UTC" key='U' /></button>
            </div>
        </section>
    }
}

/// The zone the browser is in, by its IANA name
fn browser_zone() -> Option<String> {
    let format = js_sys::Intl::DateTimeFormat::new(&js_sys::Array::new(), &js_sys::Object::new());
    let options = format.resolved_options();
    js_sys::Reflect::get(&options, &JsValue::from_str("timeZone"))
        .ok()?
        .as_string()
}

/// Every zone the browser knows, which is what it can show dates in
fn zones() -> Vec<String> {
    let listed = || -> Option<Vec<String>> {
        let intl = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("Intl")).ok()?;
        let list = js_sys::Reflect::get(&intl, &JsValue::from_str("supportedValuesOf")).ok()?;
        let list = list.dyn_into::<js_sys::Function>().ok()?;
        let found = list.call1(&intl, &JsValue::from_str("timeZone")).ok()?;
        let found = found.dyn_into::<js_sys::Array>().ok()?;
        Some(found.iter().filter_map(|z| z.as_string()).collect())
    };
    let mut zones = listed().unwrap_or_default();
    // an older browser lists none, but still knows its own
    zones.extend(browser_zone().filter(|z| !zones.contains(z)));
    zones.sort();
    zones
}
// }}}

// DefaultHours {{{
#[component]
fn DefaultHours() -> impl IntoView {
    let open_popup = use_open_popup();
    view! {
        <section>
            <h2>"Default Hours"</h2>
            <p class="small">"Every plan follows these unless it has its own, so a company holiday is set here once. New people start with a copy of them."</p>
            <button type="button" class="quiet" data-key="d" on:click=move |_| open_popup.run(Popup::Hours(Availability::Default))>
                <KeyLabel text="Edit default hours" key='d' />
            </button>
        </section>
    }
}
// }}}
