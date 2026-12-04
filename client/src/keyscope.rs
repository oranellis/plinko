//! Who the keys are for. Whatever takes the keys pushes a scope while it is active, and a key
//! label is lit, and its key acts, only while its scope is on top. A text field with focus is
//! above them all, so no letter is lit while typing. Escape closes the topmost scope.

// modules {{{
use std::{
    cell::{Cell, RefCell},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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
    /// Whether ctrl, or cmd, has been held on its own long enough to show the key badges
    static BADGES: ArcRwSignal<bool> = ArcRwSignal::new(false);
    /// Bumped by every key, so a wait for ctrl alone ends when another key comes
    static PRESSES: Cell<u32> = const { Cell::new(0) };
}

/// How long ctrl is held alone before the badges show, so ctrl+k and the like do not flash them
const BADGE_WAIT_MS: i32 = 250;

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
    let follow = Closure::<dyn FnMut(web_sys::Event)>::new(|_: web_sys::Event| recheck_typing());
    if let Some(window) = web_sys::window() {
        // a text box removed while it has focus sends no focusout in Firefox, so a key or a
        // press checks again too
        for event in ["focusin", "focusout", "keydown", "pointerdown"] {
            let _ = window.add_event_listener_with_callback_and_bool(
                event,
                follow.as_ref().unchecked_ref(),
                true,
            );
        }
    }
    follow.forget();
    listen_ctrl();
}

/// Reads whether focus is in a text box once focus has moved, as it has not always yet when an
/// event that moves it comes
fn recheck_typing() {
    let typing = typing_signal();
    let _ = web_sys::window().map(|w| {
        let check = Closure::once_into_js(move || {
            let now = focus_types();
            if typing.get_untracked() != now {
                typing.set(now);
            }
        });
        w.set_timeout_with_callback(check.unchecked_ref())
    });
}

/// Holding ctrl alone shows the key badges, and ctrl+enter sends the form that has focus
fn listen_ctrl() {
    let badges = || BADGES.with(Clone::clone);
    let hide = move || {
        PRESSES.with(|p| p.set(p.get().wrapping_add(1)));
        badges().set(false);
    };
    let down =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if matches!(ev.key().as_str(), "Control" | "Meta") {
                if ev.repeat() {
                    return;
                }
                hide();
                let press = PRESSES.with(Cell::get);
                let show = Closure::once_into_js(move || {
                    if PRESSES.with(Cell::get) == press {
                        badges().set(true);
                    }
                });
                let _ = web_sys::window().map(|w| {
                    w.set_timeout_with_callback_and_timeout_and_arguments_0(
                        show.unchecked_ref(),
                        BADGE_WAIT_MS,
                    )
                });
                return;
            }
            hide();
            if ev.key() == "Enter" && (ev.ctrl_key() || ev.meta_key()) && send_form() {
                ev.prevent_default();
            }
        });
    let up =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if matches!(ev.key().as_str(), "Control" | "Meta") {
                hide();
            }
        });
    let blur = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| hide());
    if let Some(window) = web_sys::window() {
        let _ = window.add_event_listener_with_callback_and_bool(
            "keydown",
            down.as_ref().unchecked_ref(),
            true,
        );
        let _ = window.add_event_listener_with_callback("keyup", up.as_ref().unchecked_ref());
        let _ = window.add_event_listener_with_callback("blur", blur.as_ref().unchecked_ref());
    }
    down.forget();
    up.forget();
    blur.forget();
}

/// Sends the form focus is in, or else the one in the topmost window; returns whether there was one
fn send_form() -> bool {
    let within = document()
        .active_element()
        .and_then(|e| e.closest("form").ok().flatten());
    let form = within.or_else(|| {
        let windows = document().query_selector_all(".modal form").ok()?;
        windows
            .item(windows.length().checked_sub(1)?)?
            .dyn_into()
            .ok()
    });
    let Some(form) = form.and_then(|f| f.dyn_into::<web_sys::HtmlFormElement>().ok()) else {
        return false;
    };
    form.request_submit().is_ok()
}

/// Whether focus is in a text box. Untracked.
pub fn typing() -> bool {
    focus_types()
}

/// Whether the key badges show: ctrl held on its own. Tracked.
pub fn badges_shown() -> bool {
    BADGES.with(Clone::clone).get()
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
        let leave = move || {
            stack().update(|s| s.retain(|e| e.scope != scope));
            // closing often takes away the text box that had focus
            recheck_typing();
        };
        // an effect's first run comes even when its owner went first, and a push then would
        // stay on the stack for good
        let gone = Arc::new(AtomicBool::new(false));
        on_cleanup({
            let gone = gone.clone();
            move || {
                gone.store(true, Ordering::Relaxed);
                leave();
            }
        });
        let active = Memo::new(move |_| active());
        Effect::new(move |_| {
            if !gone.load(Ordering::Relaxed) && active.try_get().unwrap_or(false) {
                stack().update(|s| s.push(Entry { scope, kind, close }));
                on_cleanup(leave);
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

/// The scope the labels and keys below belong to. It reaches everything else made in the same
/// owner too, so a part of a page gives its scope to its labels instead.
pub fn provide(scope: Scope) {
    provide_context(scope);
}

/// The scope of the nearest window, menu or mode above, or the page
pub fn current() -> Scope {
    use_context::<Scope>().unwrap_or(PAGE)
}
// }}}

// Binding {{{
/// A row of keys, shown in the help with what it does, and acted on as `action` says when one
/// of them is pressed while its table, or one below that inherits it, is the one in use
pub struct Binding<C: 'static = ()> {
    pub keys: &'static [&'static str],
    /// Keys that do the same, mentioned in `about` rather than shown
    pub also: &'static [&'static str],
    pub about: &'static str,
    pub action: Action<C>,
    /// Whether the tables below this one have it too
    pub inherit: bool,
}

pub enum Action<C: 'static> {
    /// Told which key, by its name in `keys` or `also`; returns whether it used it
    Run(fn(&C, &str) -> bool),
    /// Only shown: something else handles it, such as escape
    Doc,
    /// Does nothing here, rather than what a table above has it do
    #[allow(dead_code, reason = "no table turns a key off yet")]
    Block,
}

/// A row the help shows, whose keys something else handles
pub const fn doc<C>(keys: &'static [&'static str], about: &'static str) -> Binding<C> {
    Binding {
        keys,
        also: &[],
        about,
        action: Action::Doc,
        inherit: false,
    }
}

/// A row that turns off what the tables above have its keys do
#[allow(dead_code, reason = "no table turns a key off yet")]
pub const fn block<C>(keys: &'static [&'static str], about: &'static str) -> Binding<C> {
    Binding {
        keys,
        also: &[],
        about,
        action: Action::Block,
        inherit: false,
    }
}

/// The keys of a mode, with those its parent passes down to it. A table with no parent has only
/// its own.
pub struct Table<C: 'static = ()> {
    /// What the help calls it
    pub name: &'static str,
    pub rows: &'static [Binding<C>],
    pub parent: Option<&'static Table<C>>,
    /// Ends its mode, before a key it inherits runs as it would in the table it comes from
    pub leave: Option<fn(&C)>,
}

/// A table of any kind, as the help and the key badges see it
pub trait Keyed: Sync {
    fn name(&self) -> &'static str;
    /// Whether one of its rows, its own or one passed down to it, has `key`
    fn knows(&'static self, key: &str) -> bool;
    /// Its own rows: their keys, and what they do
    fn own(&self) -> Vec<(Vec<&'static str>, &'static str)>;
    /// The keys each table above passes down to it, nearest first
    fn passed(&'static self) -> Vec<(&'static str, Vec<&'static str>)>;
}

impl<C> Keyed for Table<C> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn knows(&'static self, key: &str) -> bool {
        self.find(key).is_some()
    }

    fn own(&self) -> Vec<(Vec<&'static str>, &'static str)> {
        self.rows
            .iter()
            .map(|b| (b.keys.to_vec(), b.about))
            .collect()
    }

    fn passed(&'static self) -> Vec<(&'static str, Vec<&'static str>)> {
        self.inherited()
            .into_iter()
            .map(|(from, rows)| {
                (
                    from,
                    rows.iter().flat_map(|b| b.keys.iter().copied()).collect(),
                )
            })
            .collect()
    }
}

/// A row whose key presses the control marked with it, `data-key=key`, where it shows: in the
/// topmost window, or with none open on the page
pub const fn marked<C>(keys: &'static [&'static str], about: &'static str) -> Binding<C> {
    Binding {
        keys,
        also: &[],
        about,
        action: Action::Run(|_, key| press_marked(key)),
        inherit: false,
    }
}

/// Clicks the button marked with `key`, or puts focus in the box marked with it or labelled by
/// a label marked with it; returns whether one showed
fn press_marked(key: &str) -> bool {
    let windows = document().query_selector_all(".modal").ok();
    let top = windows.and_then(|w| w.item(w.length().checked_sub(1)?));
    let root: web_sys::Element = match top.and_then(|t| t.dyn_into().ok()) {
        Some(window) => window,
        None => match document().body() {
            Some(body) => body.into(),
            None => return false,
        },
    };
    let Ok(found) = root.query_selector_all(&format!("[data-key=\"{key}\"]")) else {
        return false;
    };
    let shown = (0..found.length())
        .filter_map(|i| found.item(i)?.dyn_into::<web_sys::HtmlElement>().ok())
        .find(|e| e.offset_parent().is_some() && !e.has_attribute("disabled"));
    let Some(control) = shown else {
        return false;
    };
    match control.tag_name().as_str() {
        "LABEL" => {
            let inside = control
                .query_selector("input, select, textarea, button")
                .ok()
                .flatten()
                .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
            if let Some(inside) = inside {
                let _ = inside.focus();
            }
        }
        "INPUT" | "SELECT" | "TEXTAREA" => {
            let _ = control.focus();
        }
        _ => control.click(),
    }
    true
}

/// Gives the keys to `table`, the one in use now, while the scope this is made in is on top: for
/// a page, while nothing but its own modes is above it, and for a window, while it is the topmost
pub fn listen_page<C: 'static>(on: C, table: impl Fn(&C) -> Option<&'static Table<C>> + 'static) {
    let scope = current();
    crate::ui::window_capture("keydown", move |ev: web_sys::KeyboardEvent| {
        let Some(name) = scope_key(&ev, scope, true) else {
            return;
        };
        let Some(t) = table(&on) else {
            return;
        };
        // a key held down goes on only where it moves as an arrow does
        if ev.repeat() && !is_arrow(&name) && !t.steps(&name) {
            return;
        }
        if t.run(&on, &name) {
            ev.prevent_default();
        }
    });
}

/// A row a key finds, and the modes to leave before it runs, innermost first
type Found<C> = (&'static Binding<C>, Vec<fn(&C)>);

impl<C> Table<C> {
    /// The row `key` finds and the modes to leave first: this table's own row, else the nearest
    /// row above that is passed down. A row above that is not passed down keeps its key from
    /// the tables below.
    fn find(&'static self, key: &str) -> Option<Found<C>> {
        let mut leaving = Vec::new();
        let mut table = Some(self);
        let mut own = true;
        while let Some(t) = table {
            let row = t
                .rows
                .iter()
                .find(|b| b.keys.contains(&key) || b.also.contains(&key));
            if let Some(row) = row {
                return (own || row.inherit).then_some((row, leaving));
            }
            leaving.extend(t.leave);
            own = false;
            table = t.parent;
        }
        None
    }

    /// Whether `key` moves as an arrow does here, its row having an arrow too, so that holding it
    /// down repeats it
    pub fn steps(&'static self, key: &str) -> bool {
        self.find(key)
            .is_some_and(|(row, _)| row.keys.iter().any(|k| is_arrow(k)))
    }

    /// Acts on `key` as the table says; returns whether it was used, which a blocked key is
    pub fn run(&'static self, on: &C, key: &str) -> bool {
        let Some((row, leaving)) = self.find(key) else {
            return false;
        };
        match row.action {
            Action::Run(run) => {
                for leave in leaving {
                    leave(on);
                }
                run(on, key)
            }
            Action::Doc => false,
            Action::Block => true,
        }
    }

    /// What each table above passes down to this one, nearest first, leaving out the keys a
    /// nearer table has its own row for
    pub fn inherited(&'static self) -> Vec<(&'static str, Vec<&'static Binding<C>>)> {
        let mut taken: Vec<&str> = self
            .rows
            .iter()
            .flat_map(|b| b.keys.iter().copied())
            .collect();
        let mut out = Vec::new();
        let mut table = self.parent;
        while let Some(t) = table {
            let passed: Vec<_> = t
                .rows
                .iter()
                .filter(|b| b.inherit && !b.keys.iter().any(|k| taken.contains(k)))
                .collect();
            taken.extend(t.rows.iter().flat_map(|b| b.keys.iter().copied()));
            if !passed.is_empty() {
                out.push((t.name, passed));
            }
            table = t.parent;
        }
        out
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
    scope_key(ev, PAGE, false)
}

fn is_arrow(name: &str) -> bool {
    name.starts_with(['↑', '↓', '←', '→'])
}

/// As `page_key`, for the keys of `scope`; `held` lets a key held down through, for the caller to
/// judge
fn scope_key(ev: &web_sys::KeyboardEvent, scope: Scope, held: bool) -> Option<String> {
    if ev.default_prevented() || !scope.on_top() {
        return None;
    }
    let name = key_name(&ev.key());
    let arrow = is_arrow(&name);
    if ev.repeat() && !arrow && !held {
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

// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// What ran, in order
    type Log = RefCell<Vec<&'static str>>;

    const fn row(
        keys: &'static [&'static str],
        inherit: bool,
        run: fn(&Log, &str) -> bool,
    ) -> Binding<Log> {
        Binding {
            keys,
            also: &[],
            about: "",
            action: Action::Run(run),
            inherit,
        }
    }

    static TOP: Table<Log> = Table {
        name: "top",
        rows: &[
            row(&["a"], true, |l, _| {
                l.borrow_mut().push("top a");
                true
            }),
            row(&["b"], false, |l, _| {
                l.borrow_mut().push("top b");
                true
            }),
            row(&["x"], true, |l, _| {
                l.borrow_mut().push("top x");
                true
            }),
        ],
        parent: None,
        leave: None,
    };

    static MIDDLE: Table<Log> = Table {
        name: "middle",
        rows: &[row(&["c"], true, |l, _| {
            l.borrow_mut().push("middle c");
            true
        })],
        parent: Some(&TOP),
        leave: Some(|l| l.borrow_mut().push("leave middle")),
    };

    static CHILD: Table<Log> = Table {
        name: "child",
        rows: &[
            row(&["c"], false, |l, _| {
                l.borrow_mut().push("child c");
                true
            }),
            block(&["x"], ""),
        ],
        parent: Some(&MIDDLE),
        leave: Some(|l| l.borrow_mut().push("leave child")),
    };

    fn press(table: &'static Table<Log>, key: &str) -> (bool, Vec<&'static str>) {
        let log = Log::default();
        let used = table.run(&log, key);
        (used, log.into_inner())
    }

    #[test]
    fn a_key_passed_down_runs_where_it_comes_from_after_leaving_the_modes_below() {
        // its own row wins over the one above
        assert_eq!(press(&CHILD, "c"), (true, vec!["child c"]));
        // passed down two tables: both modes end first, innermost first
        assert_eq!(
            press(&CHILD, "a"),
            (true, vec!["leave child", "leave middle", "top a"])
        );
        // not passed down, nothing below has it
        assert_eq!(press(&CHILD, "b"), (false, vec![]));
        assert_eq!(press(&TOP, "b"), (true, vec!["top b"]));
        // blocked: used, and nothing runs
        assert_eq!(press(&CHILD, "x"), (true, vec![]));
        assert_eq!(press(&MIDDLE, "x"), (true, vec!["leave middle", "top x"]));
    }

    #[test]
    fn the_help_lists_what_each_table_above_passes_down_and_nothing_overridden() {
        let names = |t: &'static Table<Log>| -> Vec<(&str, Vec<&str>)> {
            t.inherited()
                .into_iter()
                .map(|(from, rows)| {
                    (
                        from,
                        rows.iter().flat_map(|b| b.keys.iter().copied()).collect(),
                    )
                })
                .collect()
        };
        assert_eq!(names(&CHILD), vec![("top", vec!["a"])]);
        assert_eq!(names(&MIDDLE), vec![("top", vec!["a", "x"])]);
    }
}
// }}}
