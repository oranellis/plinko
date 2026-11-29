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

/// Call once for the whole app. A button clicked with the pointer gives up focus first, so that
/// return goes to the page and a window that closes has nothing to hand focus back to. In a
/// window, focus goes to the window, whose keys are its own. A press from the keyboard (detail 0)
/// keeps focus where it is.
pub fn release_clicks() {
    let on_click = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(|ev: web_sys::MouseEvent| {
        if ev.detail() == 0 {
            return;
        }
        let target = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        let clicked = target.and_then(|t| t.closest("button, a").ok().flatten());
        let Some(clicked) = clicked.and_then(|c| c.dyn_into::<web_sys::HtmlElement>().ok()) else {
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
