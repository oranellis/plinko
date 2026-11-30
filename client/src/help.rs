//! The keyboard help window.

// modules {{{
use leptos::prelude::*;

use crate::{
    edit_keys::{AFFINITY_KEYS, STATUS_KEYS, WORKER_KEYS},
    icons::{Icon, IconKind},
    keyscope::{Binding, doc},
    ui::{Modal, window_listener},
};
// }}}

// constants {{{
type Keys = &'static [Binding];
/// The mode box at the top left of the chart: its icon and its tone class
type Shown = Option<(IconKind, &'static str)>;
type Mode = (Shown, &'static str, Keys);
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
                &[
                    doc(
                        &["a"],
                        "Add an item: then t task, m milestone, g group, b buffer, d delay",
                    ),
                    doc(&["/"], "Search the plan"),
                    doc(
                        &["↑", "↓", "←", "→"],
                        "Select the nearest item that way, or with nothing selected the first",
                    ),
                    doc(&["t"], "Jump to today"),
                    doc(
                        &["v"],
                        "View options: then l list, m my items, s split by person",
                    ),
                    doc(
                        &["shift"],
                        "Hold to show the handles of the item the pointer is near",
                    ),
                    doc(&["?"], "This help"),
                    doc(
                        &["ctrl", "k"],
                        "Go to a page or plan, from anywhere in the app",
                    ),
                ],
            ),
            (
                None,
                "With an item selected",
                &[
                    doc(&["e"], "Edit it"),
                    doc(
                        &["s"],
                        "List its statuses (a task), or pin or unpin its start (a buffer)",
                    ),
                    doc(&["d"], "Pick what it waits for, with clicks or the search"),
                    doc(&["f"], "Pick what waits for it"),
                    doc(
                        &["g"],
                        "Pick its group: click a group, or nothing for the top level",
                    ),
                    doc(&["c"], "Edit it and take hold of the day it is held to"),
                    doc(&["m"], "Move its days, then s its start, e its end"),
                    doc(&["delete"], "Delete it, after asking, as backspace does"),
                    doc(&["escape"], "End a pick"),
                ],
            ),
            (
                Some((IconKind::Pencil, "")),
                "Creating or editing",
                &[
                    doc(&["n"], "Type in its name, at the end"),
                    doc(&["tab"], "Leave the name for these keys"),
                    doc(&["l"], "Type its days"),
                    doc(&["m"], "Move its days, then s its start, e its end"),
                    doc(&["w"], "Put the keys on its workers (a task)"),
                    doc(
                        &["d", "f", "g"],
                        "Pick what it waits for, what waits for it, or its group",
                    ),
                    doc(
                        &["c"],
                        "Take hold of its day, holding it first; again goes round start, end and none",
                    ),
                    doc(
                        &["s"],
                        "List its statuses (a task), or pin or unpin its start (a buffer)",
                    ),
                    doc(&["enter"], "Save it"),
                    doc(
                        &["escape"],
                        "End a pick, then leave it, asking first when there are changes",
                    ),
                    doc(&["delete"], "Delete it, after asking, as backspace does"),
                ],
            ),
            (
                Some((IconKind::Plus, "")),
                "Choosing what to add",
                &[
                    doc(
                        &["t", "m", "g", "b", "d"],
                        "A task, milestone, group, buffer or delay",
                    ),
                    doc(&["escape"], "Add nothing"),
                ],
            ),
            (
                Some((IconKind::Circle, "before")),
                "Picking what it waits for, what waits for it, or its group",
                &[
                    doc(
                        &["click"],
                        "Link it, or take the link away; a group puts it in it",
                    ),
                    doc(&["/"], "Search for one to pick, enter picking it"),
                    doc(&["t"], "Picking its group, the top level"),
                    doc(&["escape"], "Stop picking, as a click on nothing does"),
                ],
            ),
            (
                Some((IconKind::Timer, "day")),
                "With its day taken hold of",
                &[
                    doc(
                        &["←", "→"],
                        "Move the day a day either way, as h and l do, or move the pointer",
                    ),
                    doc(&["enter"], "Put it there, as a click on a day does"),
                    doc(
                        &["e", "f", "d"],
                        "Hold it no earlier, exactly, or no later (a deadline)",
                    ),
                    doc(&["c"], "Go round holding its start, its end, or nothing"),
                    doc(&["escape"], "Leave it where it was"),
                ],
            ),
            (
                Some((IconKind::Move, "")),
                "Moving its days",
                &[
                    doc(&["←", "→"], "A day either way, as h and l do"),
                    doc(
                        &["s", "e"],
                        "Its start, or its end, which for one not started is how long it lasts",
                    ),
                    doc(&["m"], "All of its days, for a task that has started"),
                    doc(&["enter"], "Stop, as escape does"),
                ],
            ),
            (
                Some((IconKind::Play, "")),
                "With the statuses listed",
                STATUS_KEYS,
            ),
            (Some((IconKind::Person, "")), "On the workers", WORKER_KEYS),
            (None, "On the affinities", AFFINITY_KEYS),
            (
                None,
                "In the search",
                &[
                    doc(&["↑", "↓"], "Move down the list"),
                    doc(
                        &["enter"],
                        "Select it and show it, or while picking, pick it",
                    ),
                    doc(&["escape"], "Close it"),
                ],
            ),
            (
                None,
                "Adding a collection",
                &[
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
                ],
            ),
            (
                None,
                "In a question",
                &[
                    doc(&["enter"], "Yes: save, or delete"),
                    doc(
                        &["escape"],
                        "Unsaved changes: discard them. Deleting: keep it",
                    ),
                ],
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
                                {keys.iter().map(|b| view! {
                                    <tr>
                                        <td>{b.keys.iter().map(|k| view! { <kbd>{*k}</kbd> }).collect_view()}</td>
                                        <td>{b.about}</td>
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
