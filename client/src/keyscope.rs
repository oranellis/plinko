//! Who the keys are for. Whatever takes the keys pushes a scope while it is active, and a key
//! label is lit, and its key acts, only while its scope is on top. A text field with focus is
//! above them all, so no letter is lit while typing. Escape closes the topmost scope.

// modules {{{
use std::cell::{Cell, RefCell};

use leptos::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
// }}}

/// What a scope is, which decides whether the page's own keys still apply above it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A mode of the page, such as the workers card, whose keys the page's handlers give out
    Mode,
    /// A window, a menu or a list, whose keys are its own
    Own,
}

/// The page itself is the scope at the bottom
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scope(u32);

pub const PAGE: Scope = Scope(0);

// state {{{
thread_local! {
    /// Last on top. Reference counted, so no owner being cleaned up takes it away.
    static STACK: ArcRwSignal<Vec<Entry>> = ArcRwSignal::new(Vec::new());
    static TYPING: ArcRwSignal<bool> = ArcRwSignal::new(false);
    static NEXT: Cell<u32> = const { Cell::new(1) };
    static LISTENING: RefCell<bool> = const { RefCell::new(false) };
}

#[derive(Clone, Copy)]
struct Entry {
    scope: Scope,
    kind: Kind,
    close: Callback<()>,
}

fn stack() -> ArcRwSignal<Vec<Entry>> {
    STACK.with(Clone::clone)
}

fn typing_signal() -> ArcRwSignal<bool> {
    TYPING.with(Clone::clone)
}
// }}}

// typing {{{
/// Whether keys pressed on `element` are typed into it
fn types_into(element: &web_sys::Element) -> bool {
    if let Some(input) = element.dyn_ref::<web_sys::HtmlInputElement>() {
        return !matches!(
            input.type_().as_str(),
            "checkbox" | "radio" | "button" | "submit" | "reset" | "range" | "color" | "file"
        );
    }
    element
        .closest("textarea, select, [contenteditable=true]")
        .ok()
        .flatten()
        .is_some()
}

fn focus_types() -> bool {
    document().active_element().is_some_and(|e| types_into(&e))
}

/// Call once for the whole app: follows focus into and out of text fields
pub fn listen() {
    if LISTENING.with(|l| l.replace(true)) {
        return;
    }
    let follow = Closure::<dyn FnMut(web_sys::FocusEvent)>::new(|_: web_sys::FocusEvent| {
        // focus has not always moved yet when focus leaves, so it is read once it has
        let typing = typing_signal();
        let _ = web_sys::window().map(|w| {
            let check = Closure::once_into_js(move || typing.set(focus_types()));
            w.set_timeout_with_callback(check.unchecked_ref())
        });
    });
    if let Some(window) = web_sys::window() {
        for event in ["focusin", "focusout"] {
            let _ = window.add_event_listener_with_callback_and_bool(
                event,
                follow.as_ref().unchecked_ref(),
                true,
            );
        }
    }
    follow.forget();
}
// }}}

// impl Scope {{{
impl Scope {
    /// A scope of its own, on the stack while `active`, which escape ends with `close` while it
    /// is on top
    pub fn new(
        kind: Kind,
        active: impl Fn() -> bool + Send + Sync + 'static,
        close: Callback<()>,
    ) -> Self {
        let scope = Scope(NEXT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        }));
        let active = Memo::new(move |_| active());
        Effect::new(move |_| {
            if active.get() {
                let stack = stack();
                stack.update(|s| s.push(Entry { scope, kind, close }));
                on_cleanup(move || stack.update(|s| s.retain(|e| e.scope != scope)));
            }
        });
        scope
    }

    /// The page's keys act through its own modes too
    fn on_top_of(self, stack: &[Entry]) -> bool {
        match self == PAGE {
            true => stack.iter().all(|e| e.kind == Kind::Mode),
            false => stack.last().is_some_and(|e| e.scope == self),
        }
    }

    /// Whether its keys act now. Untracked, for key handlers.
    pub fn on_top(self) -> bool {
        !focus_types() && stack().with_untracked(|s| self.on_top_of(s))
    }

    /// Whether it is the topmost scope, typing or not. Untracked.
    pub fn is_top(self) -> bool {
        stack().with_untracked(|s| s.last().is_some_and(|e| e.scope == self))
    }

    /// Whether its labels are lit. Tracked.
    pub fn lit(self) -> bool {
        !typing_signal().get() && stack().with(|s| self.on_top_of(s))
    }
}
// }}}

// helpers {{{
/// Whether the page's handlers get the keys: nothing but its own modes above it, and no typing
pub fn page_keys() -> bool {
    PAGE.on_top()
}

/// Closes the topmost scope; returns whether there was one
pub fn escape() -> bool {
    let close = stack().with_untracked(|s| s.last().map(|e| e.close));
    if let Some(close) = close {
        close.run(());
    }
    close.is_some()
}

/// The scope the labels and keys below belong to
pub fn provide(scope: Scope) {
    provide_context(scope);
}

/// The scope of the nearest window, menu or mode above, or the page
pub fn current() -> Scope {
    use_context::<Scope>().unwrap_or(PAGE)
}
// }}}

// Binding {{{
/// A row of keys, shown in the help with what it does and, given `run`, run on `C` when one
/// of them is pressed while its table is the one in use. `run` is told which key, by its name in
/// `keys` or `also`, and returns whether it used it.
pub struct Binding<C: 'static = ()> {
    pub keys: &'static [&'static str],
    /// Keys that do the same, mentioned in `about` rather than shown
    pub also: &'static [&'static str],
    pub about: &'static str,
    pub run: Option<fn(&C, &str) -> bool>,
}

/// A row the help shows, whose keys something else handles
pub const fn doc<C>(keys: &'static [&'static str], about: &'static str) -> Binding<C> {
    Binding {
        keys,
        also: &[],
        about,
        run: None,
    }
}

/// The name a key goes by in the tables
pub fn key_name(key: &str) -> String {
    match key {
        "ArrowUp" => "↑".to_string(),
        "ArrowDown" => "↓".to_string(),
        "ArrowLeft" => "←".to_string(),
        "ArrowRight" => "→".to_string(),
        other => other.to_lowercase(),
    }
}

/// The name of the key pressed, if it is the page's: not typed, not held down but for the arrows,
/// not held with a modifier (those are the browser's) but for ctrl+enter, not a letter held with
/// shift (the chart's), and not one a focused button takes itself
pub fn page_key(ev: &web_sys::KeyboardEvent) -> Option<String> {
    if ev.default_prevented() || !page_keys() {
        return None;
    }
    let name = key_name(&ev.key());
    let arrow = name.starts_with(['↑', '↓', '←', '→']);
    if ev.repeat() && !arrow {
        return None;
    }
    let letter = name.chars().count() == 1 && !arrow;
    let saving = name == "enter" && !ev.alt_key();
    if (ev.ctrl_key() || ev.meta_key() || ev.alt_key()) && (letter || !saving) {
        return None;
    }
    // shift makes some layouts' symbols, such as the search's slash
    let alphabetic = letter && name.chars().all(char::is_alphabetic);
    let on_button = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|t| {
            let within = |what: &str| t.closest(what).ok().flatten().is_some();
            within("a, [role=slider]") || within("button") && !within(".contextbar")
        });
    match (alphabetic && ev.shift_key()) || (!letter && on_button) {
        true => None,
        false => Some(name),
    }
}

/// Runs the row `key` is in, if it has something to run; returns whether it was used
pub fn run<C>(table: &[Binding<C>], on: &C, key: &str) -> bool {
    table
        .iter()
        .find(|b| b.keys.contains(&key) || b.also.contains(&key))
        .and_then(|b| b.run)
        .is_some_and(|run| run(on, key))
}
// }}}
