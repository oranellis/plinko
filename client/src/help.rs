//! The keyboard help window.

// modules {{{
use leptos::prelude::*;

use crate::{
    edit_keys::{
        AFFINITY_KEYS, CHART_KEYS, DAY_KEYS, EDIT_KEYS, PICK_KEYS, SELECTED_KEYS, STATUS_EDITING,
        STATUS_KEYS, WORKER_KEYS,
    },
    home::HOME_KEYS,
    icons::{Icon, IconKind},
    keyscope::{Binding, Keyed, Table, doc},
    nav::Route,
    people::PEOPLE_KEYS,
    person::PERSON_KEYS,
    plan::{ADD_KEYS, LIST_KEYS, MOVING_KEYS, PLAN_KEYS, TAB_KEYS},
    plans::PLANS_KEYS,
    preferences::PREFERENCES_KEYS,
    rulecalendar::{HOURS_KEYS, WEEK_KEYS},
    settings::SETTINGS_KEYS,
    spec::{
        columns::{
            ADD_KEYS as SPEC_ADD_KEYS, LINK_KEYS, MOVE_KEYS, PICK_KEYS as SPEC_PICK_KEYS,
            SPEC_KEYS, STATE_KEYS,
        },
        settings::SPEC_SETTINGS_KEYS,
        timeline::{ADD_REVIEW_KEYS, EVENT_EDIT_KEYS, EVENT_KEYS},
    },
    specs::SPECS_KEYS,
    tenant::TENANT_KEYS,
    ui::{Modal, window_listener},
};
// }}}

// constants {{{

/// The mode box at the top left of the chart: its icon and its tone class
type Shown = Option<(IconKind, &'static str)>;
/// The rows a section shows: a table's own and those passed down to it, only those passed down
/// (for a mode whose own keys another table shows), or rows only shown
enum Keys {
    Doc(&'static [Binding]),
    Table(&'static dyn Keyed),
    Inherited(&'static dyn Keyed),
}

/// A row of the help: the keys, and what they do or, for those passed down, where from
type Row = (Vec<&'static str>, String);

impl Keys {
    fn rows(&self) -> Vec<Row> {
        let own = |t: &'static dyn Keyed| -> Vec<Row> {
            t.own()
                .into_iter()
                .map(|(keys, about)| (keys, about.to_string()))
                .collect()
        };
        let passed = |t: &'static dyn Keyed| -> Vec<Row> {
            t.passed()
                .into_iter()
                .map(|(from, keys)| (keys, format!("As in {from}, ending this first")))
                .collect()
        };
        match *self {
            Keys::Doc(rows) => rows
                .iter()
                .map(|b| (b.keys.to_vec(), b.about.to_string()))
                .collect(),
            Keys::Table(t) => own(t).into_iter().chain(passed(t)).collect(),
            Keys::Inherited(t) => passed(t),
        }
    }
}

/// The keys of every page, shown in the help and on the badges of buttons such as the help's
pub static ANYWHERE: Table = Table {
    name: "Anywhere",
    rows: &[
        doc(
            &["ctrl", "k"],
            "Go to a page or a plan, from anywhere, even a text box",
        ),
        doc(&["?"], "This help, open at the page's own keys"),
        doc(
            &["escape"],
            "Close the window or menu on top, or end what is being done",
        ),
        doc(
            &["ctrl"],
            "Held on its own: show the keys of buttons with no letter of their key in their name",
        ),
        doc(
            &["ctrl", "enter"],
            "Send the form being filled in, even from a text box",
        ),
        doc(
            &["↑", "↓", "←", "→"],
            "Move between the cards or rows of a list, as k j h l do where the page has no other use for them",
        ),
    ],
    parent: None,
    leave: None,
};

type Mode = (Shown, &'static str, &'static [Keys]);
type Heading = (&'static str, &'static [Mode]);
type Page = (&'static str, &'static [Heading]);

const PAGES: &[Page] = &[
    (
        "Anywhere",
        &[(
            "Every page",
            &[(None, "Anywhere", &[Keys::Table(&ANYWHERE)])],
        )],
    ),
    (
        "Home",
        &[("Home", &[(None, "On the page", &[Keys::Table(&HOME_KEYS)])])],
    ),
    (
        "People",
        &[(
            "People",
            &[
                (None, "On the page", &[Keys::Table(&PEOPLE_KEYS)]),
                (
                    Some((IconKind::Person, "")),
                    "In a person's window",
                    &[Keys::Table(&PERSON_KEYS)],
                ),
            ],
        )],
    ),
    (
        "Requirements",
        &[
            (
                "The specs",
                &[(None, "On the page", &[Keys::Table(&SPECS_KEYS)])],
            ),
            (
                "A spec",
                &[
                    (None, "In the columns", &[Keys::Table(&SPEC_KEYS)]),
                    (None, "After a, to add", &[Keys::Table(&SPEC_ADD_KEYS)]),
                    (
                        None,
                        "After s, to set the state",
                        &[Keys::Table(&STATE_KEYS)],
                    ),
                    (None, "Moving, after m", &[Keys::Table(&MOVE_KEYS)]),
                    (
                        None,
                        "Picking links, after p or c",
                        &[Keys::Table(&LINK_KEYS)],
                    ),
                    (None, "In its settings", &[Keys::Table(&SPEC_SETTINGS_KEYS)]),
                ],
            ),
            (
                "Its timeline",
                &[
                    (None, "On an event's page", &[Keys::Table(&EVENT_KEYS)]),
                    (
                        None,
                        "Making or changing an event",
                        &[Keys::Table(&EVENT_EDIT_KEYS)],
                    ),
                    (
                        None,
                        "Adding to its review set",
                        &[Keys::Table(&ADD_REVIEW_KEYS)],
                    ),
                    (
                        None,
                        "Picking on the board for it",
                        &[Keys::Table(&SPEC_PICK_KEYS)],
                    ),
                ],
            ),
        ],
    ),
    (
        "Plan view",
        &[
            (
                "Anywhere",
                &[(None, "Anywhere in the plan view", &[Keys::Table(&TAB_KEYS)])],
            ),
            (
                "The plans",
                &[(
                    Some((IconKind::Menu, "")),
                    "With the plans open",
                    &[Keys::Table(&PLANS_KEYS)],
                )],
            ),
            (
                "Gantt",
                &[
                    (
                        None,
                        "Anywhere on the chart",
                        &[Keys::Table(&PLAN_KEYS), Keys::Table(&CHART_KEYS)],
                    ),
                    (
                        None,
                        "With an item selected",
                        &[Keys::Table(&SELECTED_KEYS)],
                    ),
                    (
                        Some((IconKind::Pencil, "")),
                        "Creating or editing",
                        &[Keys::Table(&EDIT_KEYS)],
                    ),
                    (
                        Some((IconKind::Plus, "")),
                        "Choosing what to add",
                        &[Keys::Table(&ADD_KEYS)],
                    ),
                    (
                        Some((IconKind::Circle, "before")),
                        "Picking what it waits for, what waits for it, or its group",
                        &[Keys::Table(&PICK_KEYS)],
                    ),
                    (
                        Some((IconKind::Timer, "day")),
                        "With its day taken hold of",
                        &[Keys::Table(&DAY_KEYS)],
                    ),
                    (
                        Some((IconKind::Move, "")),
                        "Moving its days",
                        &[Keys::Table(&MOVING_KEYS)],
                    ),
                    (
                        Some((IconKind::Play, "")),
                        "With the statuses listed",
                        &[Keys::Table(&STATUS_KEYS), Keys::Inherited(&STATUS_EDITING)],
                    ),
                    (
                        Some((IconKind::Person, "")),
                        "On the workers",
                        &[Keys::Table(&WORKER_KEYS)],
                    ),
                    (
                        Some((IconKind::Placeholder, "")),
                        "With a worker's kinds listed",
                        &[Keys::Table(&crate::editor::KIND_KEYS)],
                    ),
                    (None, "On the affinities", &[Keys::Table(&AFFINITY_KEYS)]),
                    (
                        None,
                        "Typing its name",
                        &[Keys::Doc(&[
                            doc(
                                &["enter", "tab"],
                                "Keep the name, and go back to the keys of the edit",
                            ),
                            doc(
                                &["escape"],
                                "Put back the name it had, and go back to the keys of the edit",
                            ),
                        ])],
                    ),
                    (
                        None,
                        "In the search",
                        &[Keys::Doc(&[
                            doc(&["↑", "↓"], "Move down the list"),
                            doc(
                                &["enter"],
                                "Select it and show it, or while picking, pick it",
                            ),
                            doc(&["escape"], "Close it"),
                        ])],
                    ),
                    (
                        None,
                        "Adding a collection",
                        &[Keys::Doc(&[
                            doc(&["↑", "↓"], "Move down the groups or the tags"),
                            doc(
                                &["enter"],
                                "Pick the group or the best tag; with no tag typed, use the collection",
                            ),
                            doc(&["tab"], "Go between the two searches"),
                            doc(
                                &["backspace"],
                                "At the start of the tag search, drop the tag before it",
                            ),
                            doc(&["ctrl", "enter"], "Use the collection"),
                            doc(&["escape"], "Close it"),
                        ])],
                    ),
                    (
                        None,
                        "In a question",
                        &[Keys::Doc(&[
                            doc(&["enter"], "Yes: save, or delete"),
                            doc(
                                &["escape"],
                                "Unsaved changes: discard them. Deleting: keep it",
                            ),
                        ])],
                    ),
                ],
            ),
            ("List", &[(None, "On the list", &[Keys::Table(&LIST_KEYS)])]),
            (
                "Settings",
                &[(
                    Some((IconKind::Settings, "")),
                    "With the plan's settings open",
                    &[Keys::Table(&SETTINGS_KEYS)],
                )],
            ),
        ],
    ),
    (
        "Settings",
        &[
            (
                "Your settings",
                &[(None, "Preferences", &[Keys::Table(&PREFERENCES_KEYS)])],
            ),
            (
                "The tenant's",
                &[(None, "Tenant Settings", &[Keys::Table(&TENANT_KEYS)])],
            ),
            (
                "Hours",
                &[
                    (None, "In a window of hours", &[Keys::Table(&HOURS_KEYS)]),
                    (None, "Setting a week", &[Keys::Table(&WEEK_KEYS)]),
                ],
            ),
        ],
    ),
];
// }}}

// HelpButton {{{
/// `?` also opens it, unless typing into a field
#[component]
pub fn HelpButton() -> impl IntoView {
    let open = RwSignal::new(false);
    window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        if ev.key() == "?" && crate::keyscope::page_keys() && !ev.default_prevented() {
            ev.prevent_default();
            open.try_set(true);
        }
    });
    view! {
        <button
            type="button"
            class="plain helpbutton"
            title="Help"
            aria-label="Help"
            on:click=move |_| open.set(true)
        >
            <Icon kind=IconKind::Help size=24 />
            <crate::ui::KeyBadge key="?" of=&ANYWHERE />
        </button>
        <Show when=move || open.get()>
            <HelpWindow on_close=Callback::new(move |()| open.set(false)) />
        </Show>
    }
}
// }}}

/// The tab of the page `route` is on
fn page_of(route: Route) -> usize {
    let title = match route {
        Route::Home => "Home",
        Route::People => "People",
        Route::Preferences | Route::Tenant => "Settings",
        Route::Plans | Route::Plan(..) => "Plan view",
        Route::Specs | Route::Spec(..) => "Requirements",
    };
    PAGES.iter().position(|(t, _)| *t == title).unwrap_or(0)
}

// HelpWindow {{{
#[component]
fn HelpWindow(on_close: Callback<()>) -> impl IntoView {
    let route = expect_context::<RwSignal<Route>>().get_untracked();
    let page = RwSignal::new(page_of(route));
    view! {
        <Modal title="Help" on_close=on_close wide=true>
            <div class="help">
                <nav class="helptabs">
                    {PAGES.iter().enumerate().map(|(i, (title, _))| view! {
                        <button type="button" class:active=move || page.get() == i on:click=move |_| page.set(i)>
                            {*title}
                        </button>
                    }).collect_view()}
                </nav>
                <div class="helppage" tabindex="0">
                    {move || PAGES[page.get()].1.iter().map(|(heading, modes)| view! {
                        <h3>{*heading}</h3>
                        {modes.iter().map(|(shown, mode, keys)| view! {
                            <h4>
                                {shown.map(|(icon, tone)| view! {
                                    <span class=format!("modebox {tone}")><Icon kind=icon size=16 /></span>
                                })}
                                {*mode}
                            </h4>
                            <table class="keys">
                                {keys.iter().flat_map(Keys::rows).map(|(pressed, about)| view! {
                                    <tr>
                                        <td>{pressed.into_iter().map(|k| view! { <kbd>{k}</kbd> }).collect_view()}</td>
                                        <td>{about}</td>
                                    </tr>
                                }).collect_view()}
                            </table>
                        }).collect_view()}
                    }).collect_view()}
                </div>
            </div>
        </Modal>
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    /// A row's keys as presses: each key on its own, or all of them as one with ctrl
    fn presses(keys: &[&str]) -> Vec<String> {
        match keys.first() {
            Some(&"ctrl") if keys.len() > 1 => vec![keys.join("+")],
            _ => keys.iter().map(|k| (*k).to_string()).collect(),
        }
    }

    #[test]
    fn the_keys_of_any_tab_are_no_tab_s_own() {
        let tables: [&'static dyn Keyed; 6] = [
            &CHART_KEYS,
            &SELECTED_KEYS,
            &EDIT_KEYS,
            &PLAN_KEYS,
            &LIST_KEYS,
            &SETTINGS_KEYS,
        ];
        for (keys, _) in TAB_KEYS.own() {
            for key in keys {
                for table in tables {
                    let theirs = table.own().into_iter().flat_map(|(keys, _)| keys);
                    assert!(
                        !theirs.into_iter().any(|k| k == key),
                        "{key:?} is {:?}'s too",
                        table.name()
                    );
                }
            }
        }
    }

    #[test]
    fn no_table_the_help_shows_gives_a_key_two_rows() {
        for (_, headings) in PAGES {
            for (_, modes) in *headings {
                for (_, mode, keys) in *modes {
                    for keys in *keys {
                        let Keys::Table(table) = keys else { continue };
                        let mut seen = Vec::new();
                        for (row, _) in table.own() {
                            for press in presses(&row) {
                                assert!(
                                    !seen.contains(&press),
                                    "{mode}: {:?} has {press:?} twice",
                                    table.name()
                                );
                                seen.push(press);
                            }
                        }
                    }
                }
            }
        }
    }
}
// }}}
