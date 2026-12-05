//! One spec: its requirements in three columns, its history, and its settings.

// modules {{{
use leptos::prelude::*;
use plinko::common::short_id::ShortId;
use plinko::requirements::timeline::ReviewKind;
use uuid::Uuid;

use crate::{
    nav::{Route, SpecTab},
    ui::use_sync,
};

pub mod bar;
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

// SpecUi {{{
/// What the parts of a spec's page share: where edits go, what the spec is compared with, and
/// whether the timeline is open over the page
#[derive(Clone, Copy)]
pub struct SpecUi {
    pub spec: ShortId,
    /// The page's address, kept here as keys act outside any owner whose context has it
    route: RwSignal<Route>,
    sync: crate::sync::Sync,
    /// The event edits go to, Ad Hoc for none
    pub target: RwSignal<Option<Uuid>>,
    /// The event the spec is compared with
    pub compare: RwSignal<Option<Uuid>>,
    pub timeline: RwSignal<bool>,
    /// An event being made or changed, kept while its review set is picked on the board
    pub draft: RwSignal<Option<timeline::EventDraft>>,
    /// What the board is picking for the review set of the event in the draft
    pub picking: RwSignal<Option<timeline::PickFor>>,
    /// Which of where edits go and what the spec is compared with is chosen on the timeline
    pub choosing: RwSignal<Option<timeline::Choose>>,
}

impl SpecUi {
    /// Brings up the timeline to choose on it, or puts it back as it was for the same again
    pub fn choose(self, what: timeline::Choose) {
        match self.choosing.get_untracked() == Some(what) {
            true => self.choosing.set(None),
            false => {
                self.choosing.set(Some(what));
                self.timeline.set(true);
            }
        }
    }

    /// Takes an event, or `None` for Ad Hoc or nothing, for what is being chosen. The timeline
    /// stays up, marking it.
    pub fn chose(self, what: timeline::Choose, event: Option<Uuid>) {
        match what {
            timeline::Choose::Target => self.target.set(event),
            timeline::Choose::Compare => self.compare.set(event),
        }
        self.choosing.set(None);
    }

    pub fn toggle_timeline(self) -> bool {
        self.timeline.update(|t| *t = !*t);
        true
    }

    fn go(self, tab: SpecTab, item: Option<Uuid>) {
        crate::nav::navigate(Route::Spec(self.spec, tab, item));
    }

    /// Opens an event's page, where it is decided and completed
    pub fn open_event(self, id: Uuid) {
        self.timeline.set(false);
        self.go(SpecTab::Timeline, Some(id));
    }

    /// Starts changing an event, or making one for `None`; `from_page` returns to its page after
    pub fn edit_event(self, id: Option<Uuid>, from_page: bool) {
        self.timeline.set(false);
        self.picking.set(None);
        let draft = self.sync.tenant.with_untracked(|t| {
            let spec = t.as_ref()?.specs().get(&self.spec)?;
            timeline::EventDraft::of(spec, id)
        });
        self.draft
            .set(draft.map(|d| timeline::EventDraft { from_page, ..d }));
        self.go(SpecTab::EventEdit, id);
    }

    /// Goes to the board to pick what the draft's review set checks or baselines
    pub fn pick(self, kind: timeline::PickFor) {
        self.picking.set(Some(kind));
        self.go(SpecTab::Requirements, None);
    }

    /// Adds what was picked on the board to the draft, and goes back to it
    pub fn picked(self, kind: ReviewKind) {
        self.draft.update(|d| {
            if let Some(d) = d {
                d.add(kind);
            }
        });
        self.stop_picking();
    }

    /// Goes back to the draft without picking anything
    pub fn stop_picking(self) {
        self.picking.set(None);
        let id = self.draft.with_untracked(|d| d.as_ref().and_then(|d| d.id));
        self.go(SpecTab::EventEdit, id);
    }

    /// Leaves the draft, for the event's page or the board
    pub fn leave_draft(self, saved: Option<Uuid>) {
        let from_page = self
            .draft
            .with_untracked(|d| d.as_ref().is_some_and(|d| d.from_page));
        self.draft.set(None);
        match saved {
            Some(id) if from_page => self.go(SpecTab::Timeline, Some(id)),
            _ => {
                self.go(SpecTab::Requirements, None);
                self.timeline.set(true);
            }
        }
    }

    /// Goes to a tab, or back to the requirements from it
    pub fn toggle_tab(self, to: SpecTab) -> bool {
        let here = matches!(self.route.get_untracked(), Route::Spec(_, tab, _) if tab == to);
        self.timeline.set(false);
        crate::nav::navigate(match here {
            true => Route::Spec(self.spec, SpecTab::Requirements, None),
            false => Route::Spec(self.spec, to, None),
        });
        true
    }
}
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
    let ui = SpecUi {
        spec,
        route,
        sync,
        target: RwSignal::new(None),
        compare: RwSignal::new(None),
        timeline: RwSignal::new(false),
        draft: RwSignal::new(None),
        picking: RwSignal::new(None),
        choosing: RwSignal::new(None),
    };
    provide_context(ui);
    // an event that is gone, or completed, is no longer a target, and one gone is not compared
    Effect::new(move |_| {
        let (target, compare) = (ui.target.get(), ui.compare.get());
        sync.tenant.with(|t| {
            let Some(s) = t.as_ref().and_then(|t| t.specs().get(&spec)) else {
                return;
            };
            if target.is_some_and(|e| s.event(e).is_none_or(|e| e.completed().is_some())) {
                ui.target.set(None);
            }
            if compare.is_some_and(|e| s.event(e).is_none()) {
                ui.compare.set(None);
            }
        });
    });
    // nothing is chosen on the timeline once it is gone
    Effect::new(move |_| {
        if !ui.timeline.get() {
            ui.choosing.set(None);
        }
    });
    // the timeline's own address opens it over the requirements
    Effect::new(move |_| {
        if let Route::Spec(_, SpecTab::Timeline, None) = route.get() {
            ui.timeline.set(true);
            crate::nav::replace(Route::Spec(spec, SpecTab::Requirements, None));
        }
    });
    // the item in the address only when the page is first drawn: the columns keep it after
    let item = match route.get_untracked() {
        Route::Spec(_, _, item) => item,
        _ => None,
    };
    // the history and the events follow the address
    let routed = move |of: SpecTab| {
        Memo::new(move |_| match route.get() {
            Route::Spec(_, tab, item) if tab == of => item,
            _ => None,
        })
    };
    let history_item = routed(SpecTab::History);
    let event = routed(SpecTab::Timeline);
    let edited = routed(SpecTab::EventEdit);
    view! {
        <Show when=move || name.with(Option::is_some) fallback=|| view! {
            <div class="empty">
                <p class="title">"No such spec"</p>
                <p>"It was deleted, or you cannot see it."</p>
                <a href=Route::Specs.path()>"All specs"</a>
            </div>
        }>
            <div class="specpage">
                <bar::SpecBar tab=tab />
                <Show when=move || ui.timeline.get() && ui.picking.get().is_none()>
                    <timeline::TimelinePopover />
                </Show>
                {move || match tab.get() {
                    SpecTab::Requirements | SpecTab::Timeline if event.get().is_none() => {
                        view! { <columns::Columns spec=spec selected=item /> }.into_any()
                    }
                    SpecTab::Timeline => {
                        let id = event.get().unwrap_or_default();
                        view! { <timeline::EventPage spec=spec id=id /> }.into_any()
                    }
                    SpecTab::Requirements => ().into_any(),
                    SpecTab::EventEdit => view! { <timeline::EventEditor spec=spec id=edited.get() /> }.into_any(),
                    SpecTab::Settings => view! { <settings::SpecSettings spec=spec /> }.into_any(),
                    SpecTab::History => view! { <history::SpecHistory spec=spec item=history_item.get() /> }.into_any(),
                }}
            </div>
        </Show>
    }
}
// }}}
