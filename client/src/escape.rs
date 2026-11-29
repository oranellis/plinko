//! The escape key closes whatever was opened last, and the return key is the page's, not the
//! last button clicked.

// modules {{{
use std::cell::{Cell, RefCell};

use leptos::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
// }}}

// state {{{
thread_local! {
    /// Last on top
    static OPEN: RefCell<Vec<(u32, Callback<()>)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u32> = const { Cell::new(0) };
}
// }}}

// helpers {{{
/// Call once for the whole app
pub fn listen() {
    let on_key = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|ev: web_sys::KeyboardEvent| {
        if ev.key() != "Escape" || ev.default_prevented() {
            return;
        }
        let top = OPEN.with(|open| open.borrow().last().map(|(_, close)| *close));
        if let Some(close) = top {
            ev.prevent_default();
            close.run(());
        }
    });
    if let Some(window) = web_sys::window() {
        let _ = window.add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
    }
    on_key.forget();
}

/// What shows or opens only under a hovering pointer
const HOVER_ONLY: &str = ".statusswitch, .box > header .actions-right, .facetile .untie";

/// Call once for the whole app. With no hover to show them, a touch's first tap on something
/// that shows on hover reveals it and its second chooses; a tap elsewhere hides it again. The
/// page is marked while touch is in use, so a hover a tap leaves behind opens nothing.
pub fn reveal_on_touch() {
    let document = || web_sys::window().and_then(|w| w.document());
    let on_press =
        Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
            let Some(document) = document() else {
                return;
            };
            let touch = ev.pointer_type() != "mouse";
            if let Some(root) = document.document_element() {
                let _ = root.class_list().toggle_with_force("touching", touch);
            }
            let target = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            let inside = target.and_then(|t| t.closest(".revealed").ok().flatten());
            let Ok(shown) = document.query_selector_all(".revealed") else {
                return;
            };
            for i in 0..shown.length() {
                let element = shown
                    .item(i)
                    .and_then(|n| n.dyn_into::<web_sys::Element>().ok());
                if let Some(element) = element.filter(|e| inside.as_ref() != Some(e)) {
                    let _ = element.class_list().remove_1("revealed");
                }
            }
        });
    let on_click =
        Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |ev: web_sys::MouseEvent| {
            let touching = document()
                .and_then(|d| d.document_element())
                .is_some_and(|r| r.class_list().contains("touching"));
            if !touching {
                return;
            }
            let target = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            let Some(hidden) = target.and_then(|t| t.closest(HOVER_ONLY).ok().flatten()) else {
                return;
            };
            // a screen with no hover at all shows these buttons always, so they need no tap
            // to reveal them; the switches' other choices are hidden however it is touched
            let shown = web_sys::window()
                .and_then(|w| w.match_media("(hover: none)").ok().flatten())
                .is_some_and(|m| m.matches());
            if shown && !hidden.class_list().contains("statusswitch") {
                return;
            }
            if hidden.class_list().contains("revealed") {
                // chosen, so it closes once the click has done its work
                let _ = web_sys::window().map(|w| {
                    let close = Closure::once_into_js(move || {
                        let _ = hidden.class_list().remove_1("revealed");
                    });
                    w.set_timeout_with_callback(close.unchecked_ref())
                });
                return;
            }
            ev.prevent_default();
            ev.stop_propagation();
            let _ = hidden.class_list().add_1("revealed");
        });
    if let Some(window) = web_sys::window() {
        let press = on_press.as_ref().unchecked_ref();
        let _ = window.add_event_listener_with_callback_and_bool("pointerdown", press, true);
        let click = on_click.as_ref().unchecked_ref();
        let _ = window.add_event_listener_with_callback_and_bool("click", click, true);
    }
    on_press.forget();
    on_click.forget();
}

/// Call once for the whole app. A button clicked with the pointer gives up focus first, so that
/// return goes to the page and a window that closes has nothing to hand focus back to. In a
/// window, focus goes to the window, whose keys are its own. A press from the keyboard (detail 0)
/// keeps focus where it is.
pub fn release_clicks() {
    let on_click =
        Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |ev: web_sys::MouseEvent| {
            if ev.detail() == 0 {
                return;
            }
            let target = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            let clicked = target.and_then(|t| t.closest("button, a").ok().flatten());
            let Some(clicked) = clicked.and_then(|c| c.dyn_into::<web_sys::HtmlElement>().ok())
            else {
                return;
            };
            let _ = clicked.blur();
            let window = clicked.closest(".modal").ok().flatten();
            if let Some(window) = window.and_then(|w| w.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = window.focus();
            }
        });
    if let Some(window) = web_sys::window() {
        let callback = on_click.as_ref().unchecked_ref();
        let _ = window.add_event_listener_with_callback_and_bool("click", callback, true);
    }
    on_click.forget();
}

/// While `active`, escape runs `close` unless something opened later is on top. `active` is
/// memoised so a change that keeps it true keeps its place in the stack.
pub fn on_escape(active: impl Fn() -> bool + Send + Sync + 'static, close: Callback<()>) {
    let active = Memo::new(move |_| active());
    Effect::new(move |_| {
        if active.get() {
            let id = NEXT.with(|n| {
                n.set(n.get() + 1);
                n.get()
            });
            OPEN.with(|open| open.borrow_mut().push((id, close)));
            on_cleanup(move || OPEN.with(|open| open.borrow_mut().retain(|(i, _)| *i != id)));
        }
    });
}
// }}}
