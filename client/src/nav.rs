//! Routes, kept in the URL hash (`#/plans/AbCdEfGh`) so links and the back button work. `#/plans`
//! alone is the chart as last shown.

// modules {{{
use leptos::prelude::*;
use plinko::common::short_id::ShortId;
use uuid::Uuid;
// }}}

/// What the chart shows: one plan, or every plan you are in
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Viewed {
    One(ShortId),
    All,
}

impl Viewed {
    /// The plan, while one plan is shown
    pub fn one(self) -> Option<ShortId> {
        match self {
            Viewed::One(plan) => Some(plan),
            Viewed::All => None,
        }
    }
}

/// The tabs of a spec's page
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpecTab {
    Requirements,
    /// An event's page, where it is decided and completed; without one, the timeline over the
    /// requirements
    Timeline,
    /// An event's settings and review set, or a new event's without an id
    EventEdit,
    History,
    Settings,
}

// impl SpecTab {{{
impl SpecTab {
    fn name(self) -> &'static str {
        match self {
            SpecTab::Requirements => "requirements",
            SpecTab::Timeline => "timeline",
            SpecTab::EventEdit => "event-edit",
            SpecTab::History => "history",
            SpecTab::Settings => "settings",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            SpecTab::Requirements,
            SpecTab::Timeline,
            SpecTab::EventEdit,
            SpecTab::History,
            SpecTab::Settings,
        ]
        .into_iter()
        .find(|t| t.name() == text)
    }
}
// }}}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanTab {
    Gantt,
    List,
    Settings,
}

// impl PlanTab {{{
impl PlanTab {
    fn name(self) -> &'static str {
        match self {
            PlanTab::Gantt => "gantt",
            PlanTab::List => "list",
            PlanTab::Settings => "settings",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [PlanTab::Gantt, PlanTab::List, PlanTab::Settings]
            .into_iter()
            .find(|t| t.name() == text)
    }
}
// }}}

// PlanTab supporting types {{{
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Plans,
    /// The `Uuid` is the item open in the editor
    Plan(Viewed, PlanTab, Option<Uuid>),
    People,
    Preferences,
    /// The tenant's own settings, for admins
    Tenant,
    Specs,
    /// The `Uuid` is the item selected
    Spec(ShortId, SpecTab, Option<Uuid>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Availability {
    User(Uuid),
    Plan(ShortId),
    /// What new users and new plans start with
    Default,
}

/// An item to show once its plan's chart opens, set from another page
#[derive(Clone, Copy)]
pub struct Reveal(pub RwSignal<Option<(ShortId, Uuid)>>);
// }}}

// impl Route {{{
impl Route {
    pub fn path(&self) -> String {
        match self {
            Route::Home => "#/".to_string(),
            Route::Plans => "#/plans".to_string(),
            Route::Plan(viewed, tab, open) => {
                let viewed = match viewed {
                    Viewed::One(plan) => plan.to_string(),
                    Viewed::All => "all".to_string(),
                };
                let tab = match tab {
                    PlanTab::Gantt => String::new(),
                    other => format!("/{}", other.name()),
                };
                let open = open.map(|id| format!("/{id}")).unwrap_or_default();
                format!("#/plans/{viewed}{tab}{open}")
            }
            Route::Specs => "#/specs".to_string(),
            Route::Spec(spec, tab, item) => {
                let tab = match tab {
                    SpecTab::Requirements => String::new(),
                    other => format!("/{}", other.name()),
                };
                let item = item.map(|id| format!("/{id}")).unwrap_or_default();
                format!("#/specs/{spec}{tab}{item}")
            }
            Route::People => "#/people".to_string(),
            Route::Preferences => "#/preferences".to_string(),
            Route::Tenant => "#/tenant".to_string(),
        }
    }

    pub fn parse(hash: &str) -> Self {
        let path = hash.trim_start_matches('#').trim_matches('/');
        let parts: Vec<&str> = path.split('/').collect();
        // the tab, which the chart leaves out, then the item open
        let plan = |viewed: Viewed, rest: &[&str]| {
            let tab = rest.first().and_then(|t| PlanTab::parse(t));
            let rest = if tab.is_some() { &rest[1..] } else { rest };
            let open = rest.first().and_then(|id| Uuid::parse_str(id).ok());
            Route::Plan(viewed, tab.unwrap_or(PlanTab::Gantt), open)
        };
        match parts.as_slice() {
            ["plans"] => Route::Plans,
            ["plans", "all", rest @ ..] => plan(Viewed::All, rest),
            // `plan` is how a plan's address began before
            ["plans" | "plan", id, rest @ ..] => match ShortId::from_str_checked(id) {
                Ok(id) => plan(Viewed::One(id), rest),
                Err(_) => Route::Home,
            },
            ["specs"] => Route::Specs,
            ["specs", id, rest @ ..] => match ShortId::from_str_checked(id) {
                Ok(id) => {
                    let tab = rest.first().and_then(|t| SpecTab::parse(t));
                    let rest = if tab.is_some() { &rest[1..] } else { rest };
                    let item = rest.first().and_then(|i| Uuid::parse_str(i).ok());
                    Route::Spec(id, tab.unwrap_or(SpecTab::Requirements), item)
                }
                Err(_) => Route::Specs,
            },
            ["people"] => Route::People,
            ["preferences"] => Route::Preferences,
            ["tenant"] => Route::Tenant,
            _ => Route::Home,
        }
    }
}
// }}}

// the chart's place {{{
/// Whether the plan switcher is open over the chart
#[derive(Clone, Copy)]
pub struct Switcher(pub RwSignal<bool>);

/// The day at the chart's left edge and how wide a day is, kept as the chart goes from plan to
/// plan so the view stays where it was
#[derive(Clone, Copy)]
pub struct ChartPlace(pub StoredValue<Option<(chrono::NaiveDate, f64)>>);

const VIEWED: &str = "plinko.viewed";

/// What the chart showed last in this browser, if it has shown anything
pub fn last_viewed() -> Option<Viewed> {
    let storage = web_sys::window()?.local_storage().ok()??;
    match storage.get_item(VIEWED).ok()??.as_str() {
        "all" => Some(Viewed::All),
        id => ShortId::from_str_checked(id).ok().map(Viewed::One),
    }
}

pub fn remember_viewed(viewed: Viewed) {
    let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    if let Some(storage) = storage {
        let text = match viewed {
            Viewed::One(plan) => plan.to_string(),
            Viewed::All => "all".to_string(),
        };
        let _ = storage.set_item(VIEWED, &text);
    }
}
// }}}

// helpers {{{
/// In place of the address, so the back button skips it
pub fn replace(route: Route) {
    if let Some(window) = web_sys::window() {
        let _ = window.location().replace(&route.path());
    }
}

pub fn navigate(route: Route) {
    if let Some(window) = web_sys::window() {
        let _ = window.location().set_hash(&route.path());
    }
}

pub fn use_route() -> RwSignal<Route> {
    let read = || {
        let hash = web_sys::window().and_then(|w| w.location().hash().ok());
        Route::parse(&hash.unwrap_or_default())
    };
    let route = RwSignal::new(read());
    crate::ui::window_listener("hashchange", move |_: web_sys::Event| route.set(read()));
    route
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_survive_the_address() {
        let plan = ShortId::from_str_checked("AbCdEfGh").unwrap();
        let item = Uuid::from_u128(7);
        for route in [
            Route::Home,
            Route::Plans,
            Route::Plan(Viewed::All, PlanTab::Gantt, None),
            Route::Plan(Viewed::All, PlanTab::Gantt, Some(item)),
            Route::Plan(Viewed::One(plan), PlanTab::List, None),
            Route::Plan(Viewed::One(plan), PlanTab::Gantt, Some(item)),
            Route::Plan(Viewed::One(plan), PlanTab::Settings, None),
            Route::People,
            Route::Preferences,
            Route::Tenant,
            Route::Specs,
            Route::Spec(plan, SpecTab::Requirements, None),
            Route::Spec(plan, SpecTab::Requirements, Some(item)),
            Route::Spec(plan, SpecTab::Settings, None),
            Route::Spec(plan, SpecTab::History, Some(item)),
            Route::Spec(plan, SpecTab::Timeline, Some(item)),
            Route::Spec(plan, SpecTab::EventEdit, Some(item)),
            Route::Spec(plan, SpecTab::EventEdit, None),
        ] {
            assert_eq!(Route::parse(&route.path()), route);
        }
    }

    #[test]
    fn an_address_from_before_finds_the_same_plan() {
        let plan = ShortId::from_str_checked("AbCdEfGh").unwrap();
        let item = Uuid::from_u128(7);
        assert_eq!(
            Route::parse(&format!("#/plan/{plan}/gantt/{item}")),
            Route::Plan(Viewed::One(plan), PlanTab::Gantt, Some(item))
        );
        assert_eq!(
            Route::parse(&format!("#/plan/{plan}/settings")),
            Route::Plan(Viewed::One(plan), PlanTab::Settings, None)
        );
    }

    #[test]
    fn nonsense_goes_home() {
        assert_eq!(Route::parse(""), Route::Home);
        assert_eq!(Route::parse("#/plan/short"), Route::Home);
        assert_eq!(Route::parse("#/nowhere/at/all"), Route::Home);
    }
}
// }}}
