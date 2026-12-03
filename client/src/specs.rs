//! The requirements page: a card for each spec, favourites first.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    multitenancy::tenant_update::TenantUpdateType,
    protocol::Created,
    requirements::{
        spec::{Access, State},
        update::{NewSpec, SpecTenantUpdate},
    },
};

use crate::{
    keyscope::{Action, Binding, Table, doc},
    nav::{Route, SpecTab, navigate},
    ui::{Actions, Field, KeyBadge, KeyLabel, Modal, Text, use_sync},
};
// }}}

// keys {{{
#[derive(Clone, Copy)]
pub struct SpecsKeys {
    creating: RwSignal<bool>,
    search: NodeRef<leptos::html::Input>,
}

pub static SPECS_KEYS: Table<SpecsKeys> = Table {
    name: "The specs",
    rows: &[
        doc(&["enter"], "Open the spec whose card has focus"),
        Binding {
            keys: &["/"],
            also: &[],
            about: "Find a spec by name",
            action: Action::Run(|k, _| k.search.get_untracked().is_some_and(|s| s.focus().is_ok())),
            inherit: false,
        },
        Binding {
            keys: &["n"],
            also: &[],
            about: "Make a new spec",
            action: Action::Run(|k, _| {
                k.creating.set(true);
                true
            }),
            inherit: false,
        },
        Binding {
            keys: &["f"],
            also: &[],
            about: "Star the spec whose card has focus as a favourite, or take its star away",
            action: Action::Run(|_, _| press_star()),
            inherit: false,
        },
    ],
    parent: None,
    leave: None,
};

/// Clicks the star of the card focus is in
fn press_star() -> bool {
    use wasm_bindgen::JsCast;
    let card = document()
        .active_element()
        .and_then(|e| e.closest(".cards li").ok().flatten());
    let link = card
        .as_ref()
        .and_then(|c| c.query_selector("a.card").ok().flatten())
        .and_then(|a| a.get_attribute("href"));
    let star = card
        .and_then(|c| c.query_selector(".star").ok().flatten())
        .and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok());
    let Some(star) = star else {
        return false;
    };
    star.click();
    if let Some(link) = link {
        crate::ui::focus_once_drawn(format!("a.card[href=\"{link}\"]"));
    }
    true
}
// }}}

#[derive(Clone, Debug, PartialEq, Hash)]
struct Card {
    id: ShortId,
    name: String,
    requirements: usize,
    done: usize,
    levels: usize,
    favourite: bool,
    access: Access,
}

// use_cards {{{
fn use_cards() -> Memo<Vec<Card>> {
    let sync = use_sync();
    Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
        sync.tenant.with(|tenant| {
            let Some(tenant) = tenant else {
                return Vec::new();
            };
            let starred = me
                .and_then(|me| tenant.users().get(&me))
                .map(|u| u.spec_favourites().clone())
                .unwrap_or_default();
            let mut cards: Vec<Card> = tenant
                .specs()
                .values()
                .map(|spec| Card {
                    id: *spec.id(),
                    name: spec.name().to_string(),
                    requirements: spec.requirements().len(),
                    done: spec
                        .requirements()
                        .values()
                        .filter(|r| r.state() != State::Open)
                        .count(),
                    levels: spec.levels().len(),
                    favourite: starred.contains(spec.id()),
                    access: spec.access(),
                })
                .collect();
            cards.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
            cards
        })
    })
}
// }}}

// Specs {{{
#[component]
pub fn Specs() -> impl IntoView {
    crate::shell::use_page_title(|| "Requirements".to_string());
    let cards = use_cards();
    let typed = RwSignal::new(String::new());
    let creating = RwSignal::new(false);
    let search = NodeRef::<leptos::html::Input>::new();
    crate::ui::arrows_between(".specs a.card");
    crate::keyscope::listen_page(SpecsKeys { creating, search }, |_| Some(&SPECS_KEYS));
    let pick = move |favourite: bool| {
        Memo::new(move |_| {
            let kept: Vec<Card> = cards.with(|c| {
                c.iter()
                    .filter(|c| c.favourite == favourite)
                    .cloned()
                    .collect()
            });
            typed.with(|t| crate::fuzzy::ranked(t, &kept, |c| &c.name))
        })
    };
    let (favourites, others) = (pick(true), pick(false));
    view! {
        <div class="specs">
            <div class="bar">
                <h1>"Requirements"</h1>
                <div class="switchersearch">
                    <KeyBadge key="/" of=&SPECS_KEYS />
                    <input
                        type="text"
                        class="search"
                        placeholder="Find a spec…"
                        node_ref=search
                        prop:value=move || typed.get()
                        on:input=move |ev| typed.set(event_target_value(&ev))
                    />
                </div>
                <button type="button" class="primary" on:click=move |_| creating.set(true)>
                    <KeyLabel text="New Spec" key='N' />
                </button>
            </div>
            <Show when=move || cards.with(Vec::is_empty)>
                <div class="empty">
                    <p class="title">"No specs yet"</p>
                    <p>"A spec gathers requirements into levels, from what is needed down to each part. Make one to get started."</p>
                </div>
            </Show>
            <Show when=move || favourites.with(|f| !f.is_empty())>
                <h2 class="section">"Favourites"</h2>
                <SpecCards cards=favourites />
                <h2 class="section">"All Specs"</h2>
            </Show>
            <SpecCards cards=others />
            <Show when=move || creating.get()>
                <NewSpecForm on_close=Callback::new(move |_| creating.set(false)) />
            </Show>
        </div>
    }
}
// }}}

// SpecCards {{{
#[component]
fn SpecCards(#[prop(into)] cards: Signal<Vec<Card>>) -> impl IntoView {
    let sync = use_sync();
    view! {
        <ul class="cards">
            <For each=move || cards.get() key=|c| crate::ui::hashed(c) children=move |card| {
                let id = card.id;
                let starred = card.favourite;
                let here = RwSignal::new(false);
                let share = card.done * 100 / card.requirements.max(1);
                view! {
                    <li on:focusin=move |_| here.set(true) on:focusout=move |_| here.set(false)>
                        <a class="card speccard" href=Route::Spec(id, SpecTab::Requirements, None).path()>
                            <strong>{card.name.clone()}</strong>
                            <span>{match (card.requirements, card.levels) {
                                (1, l) => format!("1 requirement in {l} levels"),
                                (n, 1) => format!("{n} requirements in 1 level"),
                                (n, l) => format!("{n} requirements in {l} levels"),
                            }}</span>
                            <span class="donebar" title=format!("{} of {} done with", card.done, card.requirements)>
                                <span style=format!("width: {share}%")></span>
                            </span>
                            <span>{format!("{} done with, {} open", card.done, card.requirements - card.done)}</span>
                            {match card.access {
                                Access::Private => Some(view! { <span class="private">"Private"</span> }),
                                Access::ReadOnly => Some(view! { <span class="private">"Read only"</span> }),
                                Access::Public => None,
                            }}
                        </a>
                        <button
                            type="button"
                            class="star"
                            class:on=starred
                            title=if starred { "Remove from favourites" } else { "Add to favourites" }
                            aria-pressed=starred.to_string()
                            on:click=move |_| sync.send(TenantUpdateType::SpecFavourite(id, !starred))
                        >
                            "★"
                            <KeyBadge key="f" of=&SPECS_KEYS lit=here />
                        </button>
                    </li>
                }
            } />
        </ul>
    }
}
// }}}

// NewSpecForm {{{
#[component]
fn NewSpecForm(on_close: Callback<()>) -> impl IntoView {
    let sync = use_sync();
    let name = RwSignal::new(String::new());
    let access = RwSignal::new("private".to_string());
    let make = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if name.with_untracked(|n| n.trim().is_empty()) {
            return;
        }
        let new = NewSpec {
            id: ShortId::new(),
            name: name.get_untracked(),
            access: access_of(&access.get_untracked()),
        };
        sync.send_then(
            TenantUpdateType::Spec(SpecTenantUpdate::Add(new)),
            move |created| {
                if let Some(Created::Plan(spec)) = created {
                    navigate(Route::Spec(spec, SpecTab::Settings, None));
                }
            },
        );
        on_close.run(());
    };
    view! {
        <Modal title="New Spec" on_close=on_close>
            <form class="form" on:submit=make>
                <Field label="Spec Name">
                    <Text value=name on_input=Callback::new(move |v| name.set(v)) placeholder="Rover Drive Unit" />
                </Field>
                <Field label="Who sees it">
                    <crate::ui::Segmented
                        value=access
                        options=ACCESS.to_vec()
                        on_change=Callback::new(move |v| access.set(v))
                    />
                </Field>
                <p class="small">{move || access_about(&access.get())}</p>
                <Actions on_cancel=on_close />
            </form>
        </Modal>
    }
}
// }}}

/// The kinds of access, by value and label
pub const ACCESS: [(&str, &str); 3] = [
    ("private", "Private"),
    ("readonly", "Read Only"),
    ("public", "Public"),
];

pub fn access_value(access: Access) -> &'static str {
    match access {
        Access::Private => "private",
        Access::ReadOnly => "readonly",
        Access::Public => "public",
    }
}

pub fn access_of(value: &str) -> Access {
    match value {
        "public" => Access::Public,
        "readonly" => Access::ReadOnly,
        _ => Access::Private,
    }
}

/// What each kind of access means
pub fn access_about(access: &str) -> &'static str {
    match access {
        "public" => "Public: everyone sees it and can edit all of it.",
        "readonly" => "Read only: everyone sees it, and only its editors change it.",
        _ => "Private: only its viewers and editors, and admins, see it.",
    }
}
