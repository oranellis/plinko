//! The search over the whole app, opened with control-k: the pages and the plans, to go to one.

// modules {{{
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::{
    icons::{Icon, IconKind},
    nav::{Availability, PlanTab, Route},
    popup::{Popup, use_open_popup},
    searchlist::SearchList,
    ui::{Modal, use_sync},
};
// }}}

#[derive(Clone, PartialEq)]
struct Place {
    name: String,
    icon: IconKind,
    to: Route,
    /// Opened over the page instead of going to `to`
    popup: Option<Popup>,
    /// Goes to its chart with only your items on it
    mine: bool,
}

// Finder {{{
/// Control-k toggles it from anywhere, even inside a text box
#[component]
pub fn Finder() -> impl IntoView {
    let open = RwSignal::new(false);
    crate::ui::window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        if (ev.ctrl_key() || ev.meta_key()) && ev.key().eq_ignore_ascii_case("k") {
            ev.prevent_default();
            open.try_update(|o| *o = !*o);
        }
    });
    view! {
        <Show when=move || open.get()>
            <FinderWindow on_close=Callback::new(move |()| open.set(false)) />
        </Show>
    }
}
// }}}

// FinderWindow {{{
/// Each result is a link, so leaving unsaved edits still asks first
#[component]
fn FinderWindow(on_close: Callback<()>) -> impl IntoView {
    let open_popup = use_open_popup();
    let sync = use_sync();
    let input = NodeRef::<leptos::html::Input>::new();
    crate::ui::focus_when_drawn(input);
    let places = Memo::new(move |_| {
        let me = sync
            .me
            .with(|m| m.as_ref().map(|m| m.id))
            .unwrap_or_default();
        let page = |name: &str, icon, to| Place {
            name: name.to_string(),
            icon,
            to,
            popup: None,
            mine: false,
        };
        let window = |name: &str, icon, popup| Place {
            name: name.to_string(),
            icon,
            to: Route::People,
            popup: Some(popup),
            mine: false,
        };
        let mut places = vec![
            page("Home", IconKind::Home, Route::Home),
            page("Plans", IconKind::Gantt, Route::Plans),
            page(
                "All Plans",
                IconKind::Gantt,
                Route::Plan(crate::nav::Viewed::All, crate::nav::PlanTab::Gantt, None),
            ),
            page("People", IconKind::Users, Route::People),
            page("Requirements", IconKind::Spec, Route::Specs),
            Place {
                name: "My Tasks".to_string(),
                icon: IconKind::Allocation,
                to: Route::Plan(crate::nav::Viewed::All, crate::nav::PlanTab::Gantt, None),
                popup: None,
                mine: true,
            },
            window(
                "My Hours",
                IconKind::Resources,
                Popup::Hours(Availability::User(me)),
            ),
        ];
        let mut plans: Vec<Place> = sync.tenant.with(|t| {
            let plans = t.as_ref().map(|t| t.plans().iter());
            plans
                .into_iter()
                .flatten()
                .map(|(id, p)| {
                    page(
                        p.name(),
                        IconKind::List,
                        Route::Plan(crate::nav::Viewed::One(*id), PlanTab::Gantt, None),
                    )
                })
                .collect()
        });
        let specs = sync.tenant.with(|t| {
            let specs = t.as_ref().map(|t| t.specs().iter());
            let specs = specs.into_iter().flatten().map(|(id, s)| {
                page(
                    s.name(),
                    IconKind::Spec,
                    Route::Spec(*id, crate::nav::SpecTab::Requirements, None),
                )
            });
            specs.collect::<Vec<_>>()
        });
        plans.extend(specs);
        plans.sort_by(|a, b| a.name.cmp(&b.name).then(a.to.path().cmp(&b.to.path())));
        places.extend(plans);
        places
    });
    // the best matches first, pages before plans when they match as well
    let found = SearchList::new(move |typed| {
        places.with(|all| crate::fuzzy::ranked(typed, all, |p| &p.name))
    });
    let click_at = move || {
        let link = found
            .list
            .get_untracked()
            .and_then(|l| l.query_selector("a.at").ok().flatten())
            .and_then(|a| a.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(link) = link {
            link.click();
        }
    };
    view! {
        <Modal title="Go to" on_close=on_close>
            <input
                type="text"
                class="search"
                node_ref=input
                placeholder="Pages, plans and specs…"
                prop:value=move || found.typed.get()
                class:nothing=move || !found.typed.with(String::is_empty) && found.shown.with(Vec::is_empty)
                on:input=move |ev| found.input(&ev)
                on:keydown=move |ev| {
                    found.key(&ev, |_| click_at());
                }
            />
            <ul class="results" node_ref=found.list>
                <Show when=move || found.shown.with(Vec::is_empty)>
                    <li class="none">"No results"</li>
                </Show>
                <For each=move || found.shown.get().into_iter().enumerate() key=|(i, p)| (*i, p.to.path(), p.name.clone(), p.popup) children=move |(i, place)| {
                    let plan = match place.to {
                        Route::Plan(..) => Some("Plan"),
                        Route::Spec(..) => Some("Spec"),
                        _ => None,
                    };
                    let popup = place.popup;
                    let mine = place.mine;
                    let all = place.to == Route::Plan(crate::nav::Viewed::All, crate::nav::PlanTab::Gantt, None);
                    view! {
                        <li>
                            <a
                                href=place.to.path()
                                class:at=move || found.is_at(i)
                                on:click=move |ev| {
                                    if all {
                                        crate::views::open_view(crate::views::ViewOptions { mine, split: false, ..Default::default() });
                                    }
                                    if let Some(popup) = popup {
                                        ev.prevent_default();
                                        open_popup.run(popup);
                                    }
                                    on_close.run(());
                                }
                                on:pointerenter=move |_| found.at.set(i)
                            >
                                <span class="glyph"><Icon kind=place.icon size=14 /></span>
                                {place.name}
                                {plan.map(|kind| view! { <span class="picked">{kind}</span> })}
                            </a>
                        </li>
                    }
                } />
            </ul>
        </Modal>
    }
}
// }}}
