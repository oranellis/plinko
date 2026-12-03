//! The frame around every page.

// modules {{{
use leptos::{prelude::*, task::spawn_local};

use crate::{
    api,
    finder::Finder,
    help::HelpButton,
    home::Home,
    icons::{Icon, IconKind},
    nav::{Route, navigate, use_route},
    people::People,
    person::{PersonWindowView, provide_person_window},
    plan::PlanPage,
    preferences::Preferences,
    ui::{Status, use_sync},
};
// }}}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Plan(crate::nav::Viewed),
    People,
    Preferences,
    Tenant,
    Specs,
    Spec(plinko::common::short_id::ShortId),
}

/// The name a page gives itself, shown in the middle of the top bar
#[derive(Clone, Copy)]
pub struct PageTitle(pub RwSignal<Option<String>>);

/// Shows `title` in the top bar while the page calling it is open
pub fn use_page_title(title: impl Fn() -> String + Send + Sync + 'static) {
    let shown = expect_context::<PageTitle>().0;
    Effect::new(move |_| shown.set(Some(title())));
    on_cleanup(move || {
        shown.try_set(None);
    });
}

/// A tenant's name past 80 characters, cut to 77 and an ellipsis
fn shortened(name: &str) -> String {
    if name.chars().count() <= 80 {
        return name.to_string();
    }
    let cut: String = name.chars().take(77).collect();
    format!("{cut}...")
}

// Shell {{{
#[component]
pub fn Shell() -> impl IntoView {
    let sync = use_sync();
    let route = use_route();
    provide_context(route);
    let person = provide_person_window();
    let popup = crate::popup::provide_popup();
    let page_title = RwSignal::new(None::<String>);
    provide_context(PageTitle(page_title));
    provide_context(crate::views::AskedView(RwSignal::new(None)));
    let switcher = RwSignal::new(false);
    provide_context(crate::nav::Switcher(switcher));
    provide_context(crate::nav::ChartPlace(StoredValue::new(None)));
    Effect::new(move |_| {
        route.track();
        person.set(None);
        popup.set(None);
    });
    // the plans are the chart as last shown, or all of them with the plans to pick from
    Effect::new(move |_| {
        if route.get() == Route::Plans {
            let last = crate::nav::last_viewed();
            if last.is_none() {
                switcher.set(true);
            }
            let viewed = last.unwrap_or(crate::nav::Viewed::All);
            crate::nav::replace(Route::Plan(viewed, crate::nav::PlanTab::Gantt, None));
        }
    });
    // a tab change or opening an item keeps the same page, so its state survives
    let page = Memo::new(move |_| match route.get() {
        Route::Home => Page::Home,
        // as it goes on to, so nothing is made twice
        Route::Plans => Page::Plan(crate::nav::last_viewed().unwrap_or(crate::nav::Viewed::All)),
        Route::Plan(viewed, _, _) => Page::Plan(viewed),
        Route::People => Page::People,
        Route::Preferences => Page::Preferences,
        Route::Tenant => Page::Tenant,
        Route::Specs => Page::Specs,
        Route::Spec(spec, _, _) => Page::Spec(spec),
    });
    let name = Memo::new(move |_| {
        let name = sync
            .tenant
            .with(|t| t.as_ref().map(|t| t.name().to_string()).unwrap_or_default());
        shortened(&name)
    });
    // what gives way when the title would be cut short: first the tabs' words, then the tenant's
    // name. Tried in turn on the page itself, since only it knows how wide each is.
    let header = NodeRef::<leptos::html::Header>::new();
    let title_box = NodeRef::<leptos::html::Span>::new();
    let fit = move || {
        let (Some(header), Some(title)) = (header.get_untracked(), title_box.get_untracked())
        else {
            return;
        };
        for level in 0..=2 {
            let _ = header.set_attribute("data-fit", &level.to_string());
            let fits = title.scroll_width() <= title.client_width()
                && header.scroll_width() <= header.client_width();
            if fits {
                break;
            }
        }
    };
    crate::ui::window_listener("resize", move |_: web_sys::Event| fit());
    Effect::new(move |_| {
        page_title.track();
        name.track();
        header.track();
        request_animation_frame(fit);
    });
    let logout = move |()| {
        spawn_local(async move {
            api::logout().await;
            sync.end();
        });
    };
    let link = move |label: &'static str,
                     icon: IconKind,
                     to: Signal<Route>,
                     active: Signal<bool>| {
        view! {
            <a href=move || to.get().path() class:active=move || active.get() title=label aria-label=label>
                <Icon kind=icon size=16 />
                <span class="label">{label}</span>
            </a>
        }
    };
    let on_plans = Signal::derive(move || matches!(route.get(), Route::Plans | Route::Plan(..)));
    let (plans, people) = (Signal::stored(Route::Plans), Signal::stored(Route::People));
    let specs = Signal::stored(Route::Specs);
    let on_specs = Signal::derive(move || matches!(route.get(), Route::Specs | Route::Spec(..)));
    // allocations and hours are reached from the people page, so that tab stays lit
    let on_people = Signal::derive(move || matches!(route.get(), Route::People));
    // the first tab stop, past the top bar to the page
    let page_box = NodeRef::<leptos::html::Main>::new();
    let skip = move |_| {
        if let Some(main) = page_box.get_untracked() {
            let _ = main.focus();
        }
    };
    view! {
        <div class="shell">
            <button type="button" class="skiplink" on:click=skip>"Skip to content"</button>
            <header class="top" node_ref=header data-fit="0">
                <div class="topleft">
                <a class="brand" href=Route::Home.path() title="Home">
                    <img src="plinko_logo.svg" alt="" />
                    <span class="word">{name}</span>
                </a>
                <nav class="tabs" aria-label="Main">
                {link("Plans", IconKind::Gantt, plans, on_plans)}
                    {link("Requirements", IconKind::Spec, specs, on_specs)}
                    {link("People", IconKind::Users, people, on_people)}
                </nav>
                </div>
                <span class="pagetitle" node_ref=title_box>{move || page_title.get()}</span>
                <div class="topright">
                    <Status />
                    <HelpButton />
                    <UserMenu on_logout=Callback::new(logout) />
                </div>
            </header>
            <Toast />
            <Finder />
            <PersonWindowView />
            <crate::person::HoverCard />
            <crate::popup::PopupView />
            <main class="page" node_ref=page_box tabindex="-1">
                {move || match page.get() {
                    Page::Home => view! { <Home /> }.into_any(),
                    Page::Plan(viewed) => view! { <PlanPage viewed=viewed /> }.into_any(),
                    Page::People => view! { <People /> }.into_any(),
                    Page::Preferences => view! { <Preferences /> }.into_any(),
                    Page::Tenant => view! { <crate::tenant::TenantSettings /> }.into_any(),
                    Page::Specs => view! { <crate::specs::Specs /> }.into_any(),
                    Page::Spec(spec) => view! { <crate::spec::SpecPage spec=spec /> }.into_any(),
                }}
            </main>
        </div>
    }
}
// }}}

// UserMenu {{{
#[component]
fn UserMenu(on_logout: Callback<()>) -> impl IntoView {
    let sync = use_sync();
    let open = RwSignal::new(false);
    crate::keyscope::Scope::new(
        crate::keyscope::Kind::Own,
        move || open.get(),
        Callback::new(move |()| open.set(false)),
    );
    let (name, email) = account_names(sync);
    view! {
        <div class="user-menu">
            <button
                type="button"
                class="plain avatar"
                title="Your account"
                aria-label="Your account"
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <Icon kind=IconKind::Person size=26 />
            </button>
            <Show when=move || open.get()>
                <div class="menu-backdrop" on:click=move |_| open.set(false)></div>
                <div class="menu" role="menu">
                    <div class="who">
                        <strong>{name}</strong>
                        <span class="small">{email}</span>
                    </div>
                    <a role="menuitem" href=Route::Preferences.path() on:click=move |_| open.set(false)>"Preferences"</a>
                    <Show when=move || sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin))>
                        <a role="menuitem" href=Route::Tenant.path() on:click=move |_| open.set(false)>"Tenant Settings"</a>
                    </Show>
                    <button type="button" role="menuitem" on:click=move |_| { open.set(false); on_logout.run(()); }>
                        "Log out"
                    </button>
                </div>
            </Show>
        </div>
    }
}
// }}}

// account_names {{{
fn account_names(sync: crate::sync::Sync) -> (Signal<String>, Signal<String>) {
    let me = move || sync.me.with(|m| m.as_ref().map(|m| m.id));
    let name = move || {
        let id = me()?;
        let known = sync.tenant.with(|t| {
            t.as_ref()
                .and_then(|t| t.users().get(&id))
                .map(|u| u.name().to_string())
        });
        known.or_else(|| sync.me.with(|m| m.as_ref().map(|m| m.name.clone())))
    };
    let email = move || {
        let id = me()?;
        sync.tenant.with(|t| {
            t.as_ref()
                .and_then(|t| t.users().get(&id))
                .map(|u| u.email().to_string())
        })
    };
    (
        Signal::derive(move || name().unwrap_or_default()),
        Signal::derive(move || email().unwrap_or_default()),
    )
}
// }}}

// open_plan {{{
pub fn open_plan(plan: plinko::common::short_id::ShortId) {
    navigate(Route::Plan(
        crate::nav::Viewed::One(plan),
        crate::nav::PlanTab::Gantt,
        None,
    ));
}
// }}}

// Toast {{{
const TOAST_FOR: std::time::Duration = std::time::Duration::from_secs(5);

#[component]
fn Toast() -> impl IntoView {
    let sync = use_sync();
    let notices_shown = StoredValue::new(0u32);
    Effect::new(move |_| {
        if sync.notice.with(Option::is_none) {
            return;
        }
        let this_notice = notices_shown.get_value() + 1;
        notices_shown.set_value(this_notice);
        let fade = move || {
            if notices_shown.try_get_value() == Some(this_notice) {
                sync.notice.try_set(None);
            }
        };
        set_timeout(fade, TOAST_FOR);
    });
    move || {
        sync.notice.get().map(|said| {
            view! {
                <div class="toast" role="alert" title="Dismiss" on:click=move |_| sync.notice.set(None)>
                    {said}
                </div>
            }
        })
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_tenant_names_are_cut_to_77_characters_and_an_ellipsis() {
        assert_eq!(shortened("Acme"), "Acme");
        let eighty = "a".repeat(80);
        assert_eq!(shortened(&eighty), eighty);
        let long = "é".repeat(81);
        assert_eq!(shortened(&long), format!("{}...", "é".repeat(77)));
    }
}
// }}}
