//! The keyboard help window.

// modules {{{
use leptos::prelude::*;

use crate::{
    edit_keys::{
        AFFINITY_KEYS, CHART_KEYS, DAY_KEYS, EDIT_KEYS, EditKeys, PICK_KEYS, SELECTED_KEYS,
        STATUS_KEYS, WORKER_KEYS,
    },
    icons::{Icon, IconKind},
    keyscope::{Binding, doc},
    plan::{ADD_KEYS, MOVING_KEYS, PLAN_KEYS, PlanKeys},
    ui::{Modal, window_listener},
};
// }}}

// constants {{{

/// The mode box at the top left of the chart: its icon and its tone class
type Shown = Option<(IconKind, &'static str)>;
/// The tables a section shows, each run by what it is for, or only shown
enum Keys {
    Doc(&'static [Binding]),
    Edit(&'static [Binding<EditKeys>]),
    Plan(&'static [Binding<PlanKeys>]),
}

impl Keys {
    fn rows(&self) -> Vec<(&'static [&'static str], &'static str)> {
        fn of<C>(table: &'static [Binding<C>]) -> Vec<(&'static [&'static str], &'static str)> {
            table.iter().map(|b| (b.keys, b.about)).collect()
        }
        match self {
            Keys::Doc(t) => of(t),
            Keys::Edit(t) => of(t),
            Keys::Plan(t) => of(t),
        }
    }
}

type Mode = (Shown, &'static str, &'static [Keys]);
type Heading = (&'static str, &'static [Mode]);
type Page = (&'static str, &'static [Heading]);

const PAGES: &[Page] = &[(
    "Plan view",
    &[(
        "Gantt",
        &[
            (
                None,
                "Anywhere on the chart",
                &[Keys::Plan(PLAN_KEYS), Keys::Edit(CHART_KEYS)],
            ),
            (None, "With an item selected", &[Keys::Edit(SELECTED_KEYS)]),
            (
                Some((IconKind::Pencil, "")),
                "Creating or editing",
                &[Keys::Edit(EDIT_KEYS)],
            ),
            (
                Some((IconKind::Plus, "")),
                "Choosing what to add",
                &[Keys::Plan(ADD_KEYS)],
            ),
            (
                Some((IconKind::Circle, "before")),
                "Picking what it waits for, what waits for it, or its group",
                &[Keys::Edit(PICK_KEYS)],
            ),
            (
                Some((IconKind::Timer, "day")),
                "With its day taken hold of",
                &[Keys::Edit(DAY_KEYS)],
            ),
            (
                Some((IconKind::Move, "")),
                "Moving its days",
                &[Keys::Plan(MOVING_KEYS)],
            ),
            (
                Some((IconKind::Play, "")),
                "With the statuses listed",
                &[Keys::Edit(STATUS_KEYS)],
            ),
            (
                Some((IconKind::Person, "")),
                "On the workers",
                &[Keys::Edit(WORKER_KEYS)],
            ),
            (None, "On the affinities", &[Keys::Edit(AFFINITY_KEYS)]),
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
    )],
)];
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
        </button>
        <Show when=move || open.get()>
            <HelpWindow on_close=Callback::new(move |()| open.set(false)) />
        </Show>
    }
}
// }}}

// HelpWindow {{{
#[component]
fn HelpWindow(on_close: Callback<()>) -> impl IntoView {
    let page = RwSignal::new(0usize);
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
                                        <td>{pressed.iter().map(|k| view! { <kbd>{*k}</kbd> }).collect_view()}</td>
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
