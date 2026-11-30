//! Asks before leaving an edit with unsaved changes.

// modules {{{
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::{
    icons::{Icon, IconKind},
    ui::Modal,
};
// }}}

// constants {{{
/// Clicks inside these are part of the edit
const EDITING: &str = ".contextbar, .infopanel, .workerwin, .modal";
/// Controls that leave the edit alone, like the search or jumping to today
const KEEPS: &str = ".keeps, .helpbutton";
// }}}

type Then = Box<dyn FnOnce()>;

#[derive(Clone, Copy)]
pub struct Guard {
    dirty: RwSignal<bool>,
    open: RwSignal<bool>,
    asking: RwSignal<bool>,
    /// Run once the person has answered. Held here, as whatever asked may be gone by then.
    then: StoredValue<Option<Then>, LocalStorage>,
}

// impl Guard {{{
impl Guard {
    pub fn new() -> Self {
        Self {
            dirty: RwSignal::new(false),
            open: RwSignal::new(false),
            asking: RwSignal::new(false),
            then: StoredValue::new_local(None),
        }
    }

    pub fn then(&self, then: impl FnOnce() + 'static) {
        if self.dirty.get_untracked() {
            self.ask(Box::new(then));
        } else {
            then();
        }
    }

    fn ask(&self, then: Then) {
        self.then.set_value(Some(then));
        self.asking.set(true);
    }

    fn answered(&self) -> Option<Then> {
        self.asking.set(false);
        self.then.try_update_value(Option::take).flatten()
    }

    pub fn opened(&self) {
        self.dirty.set(false);
        self.open.set(true);
    }

    /// Fields can still report a change as they are torn down, which must not count.
    pub fn closed(&self) {
        self.open.try_set(false);
        self.dirty.try_set(false);
    }

    /// The edit was changed from outside the pane
    pub fn dirtied(&self) {
        if self.open.get_untracked() {
            self.dirty.set(true);
        }
    }

    /// While dirty, a click on a link or a button outside the edit asks first and is replayed
    /// once the changes are saved or dropped
    pub fn watch_clicks(self) {
        // capture, so this hears the click before its target does
        crate::ui::window_capture("click", move |ev: web_sys::MouseEvent| {
            if !self.dirty.try_get_untracked().unwrap_or(false) {
                return;
            }
            let target = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            // a link navigates away wherever it is, even inside the edit
            let control = target.and_then(|t| {
                let within = |at: &str| t.closest(at).ok().flatten().is_some();
                let control = t.closest("a[href], button").ok().flatten()?;
                let link = control.tag_name().eq_ignore_ascii_case("a");
                (link || !(within(EDITING) || within(KEEPS))).then_some(control)
            });
            let Some(control) = control.and_then(|c| c.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                return;
            };
            ev.prevent_default();
            ev.stop_propagation();
            self.ask(Box::new(move || control.click()));
        });
    }

    pub fn clean(&self) {
        self.dirty.try_set(false);
    }
}
// }}}

// Discards {{{
/// Makes escape discard inside the question, so pressing escape twice leaves without saving, and
/// enter save, the same key that saves an edit. It registers after the window, so its escape
/// takes precedence.
#[component]
fn Discards(discard: Callback<()>, save: Callback<()>) -> impl IntoView {
    let scope = crate::keyscope::Scope::new(crate::keyscope::Kind::Own, || true, discard);
    // captured so the name box underneath does not also save, except on one of the question's
    // buttons, where enter presses that button, and only while nothing is open over it
    crate::ui::window_capture("keydown", move |ev: web_sys::KeyboardEvent| {
        let on_button = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| t.closest(".modal button").ok().flatten().is_some());
        if ev.key() == "Enter" && !ev.is_composing() && !on_button && scope.is_top() {
            ev.prevent_default();
            ev.stop_propagation();
            save.run(());
        }
    });
}
// }}}

// ConfirmLeave {{{
/// Save, discard or stay. Enter saves, escape discards, a click outside stays. `on_save` says
/// whether it saved; a refused save stays in the edit.
#[component]
pub fn ConfirmLeave(guard: Guard, on_save: Callback<(), bool>) -> impl IntoView {
    let leave = move |save: bool| {
        if !guard.asking.get_untracked() {
            return;
        }
        let then = guard.answered();
        if save && !on_save.run(()) {
            return;
        }
        guard.clean();
        if let Some(then) = then {
            then();
        }
    };
    let stay = Callback::new(move |()| {
        guard.answered();
    });
    let choice = move |label: &'static str,
                       class: &'static str,
                       kind: IconKind,
                       on: Callback<()>| {
        view! {
            <button type="button" class=format!("ctx {class}") title=label aria-label=label on:click=move |_| on.run(())>
                <Icon kind=kind size=40 />
            </button>
        }
    };
    view! {
        <Show when=move || guard.asking.get()>
            <Modal title="Unsaved Changes" on_close=stay>
                <Discards discard=Callback::new(move |()| leave(false)) save=Callback::new(move |()| leave(true)) />
                <div class="choices">
                    {choice("Keep editing", "", IconKind::Pencil, stay)}
                    {choice("Save and close", "save", IconKind::Tick, Callback::new(move |()| leave(true)))}
                    {choice("Discard changes", "cancel", IconKind::Close, Callback::new(move |()| leave(false)))}
                </div>
            </Modal>
        </Show>
    }
}
// }}}
