//! One spec: its requirements in three columns, its history, and its settings.

// modules {{{
use leptos::prelude::*;
use plinko::common::short_id::ShortId;

use crate::{
    nav::{Route, SpecTab},
    ui::use_sync,
};

pub mod blocks;
pub mod card;
pub mod columns;
pub mod complete;
pub mod history;
pub mod markdown;
pub mod rows;
pub mod settings;
pub mod timeline;
pub mod work;
// }}}

// SpecPage {{{
#[component]
pub fn SpecPage(spec: ShortId) -> impl IntoView {
    let sync = use_sync();
    let route = expect_context::<RwSignal<Route>>();
    let tab = Memo::new(move |_| match route.get() {
        Route::Spec(_, tab, _) => tab,
        _ => SpecTab::Requirements,
    });
    let name = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref()?.specs().get(&spec).map(|s| s.name().to_string()))
    });
    crate::shell::use_page_title(move || name.get().unwrap_or_else(|| "Spec".to_string()));
    // the item in the address only when the page is first drawn: the columns keep it after
    let item = match route.get_untracked() {
        Route::Spec(_, _, item) => item,
        _ => None,
    };
    // the history follows the address, as its links go between an item's and the spec's
    let history_item = Memo::new(move |_| match route.get() {
        Route::Spec(_, SpecTab::History, item) => item,
        _ => None,
    });
    // the timeline's event follows the address too
    let event = Memo::new(move |_| match route.get() {
        Route::Spec(_, SpecTab::Timeline, item) => item,
        _ => None,
    });
    // the lifecycle strip over the requirements
    let strip = RwSignal::new(false);
    let link = move |to: SpecTab| Route::Spec(spec, to, None).path();
    view! {
        <Show when=move || name.with(Option::is_some) fallback=|| view! {
            <div class="empty">
                <p class="title">"No such spec"</p>
                <p>"It was deleted, or you cannot see it."</p>
                <a href=Route::Specs.path()>"All specs"</a>
            </div>
        }>
            <div class="specpage">
                <div class="bar">
                    <a class="crumb" href=Route::Specs.path()>"Requirements"</a>
                    <h1>{move || name.get().unwrap_or_default()}</h1>
                    <nav class="spectabs">
                        <a href=link(SpecTab::Requirements) class:active=move || tab.get() == SpecTab::Requirements>"Requirements"</a>
                        <a href=link(SpecTab::Timeline) class:active=move || tab.get() == SpecTab::Timeline>"Timeline"</a>
                        <a href=link(SpecTab::History) class:active=move || tab.get() == SpecTab::History>"History"</a>
                        <a href=link(SpecTab::Settings) class:active=move || tab.get() == SpecTab::Settings>"Settings"</a>
                    </nav>
                    <Show when=move || tab.get() == SpecTab::Requirements>
                        <button type="button" class="plain striptoggle" class:active=move || strip.get() title="Where the spec is in its lifecycle" on:click=move |_| strip.update(|s| *s = !*s)>"Lifecycle"</button>
                    </Show>
                </div>
                <Show when=move || strip.get() && tab.get() == SpecTab::Requirements>
                    <timeline::TimelineStrip spec=spec on_close=Callback::new(move |_| strip.set(false)) />
                </Show>
                {move || match tab.get() {
                    SpecTab::Requirements => view! { <columns::Columns spec=spec selected=item /> }.into_any(),
                    SpecTab::Settings => view! { <settings::SpecSettings spec=spec /> }.into_any(),
                    SpecTab::Timeline => view! { <timeline::TimelinePage spec=spec event=event /> }.into_any(),
                    SpecTab::History => view! { <history::SpecHistory spec=spec item=history_item.get() /> }.into_any(),
                }}
            </div>
        </Show>
    }
}
// }}}
