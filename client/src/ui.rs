//! Small components the pages share.

// modules {{{
use leptos::{html, prelude::*};

use crate::{
    icons::{Icon, IconKind},
    nav::Route,
    sync::{Link, Sync},
};
// }}}

// use_sync {{{
pub fn use_sync() -> Sync {
    expect_context::<Sync>()
}

/// Moves on at midnight while the page is open
pub fn use_today() -> Memo<chrono::NaiveDate> {
    let sync = use_sync();
    Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().map(|t| t.today()))
            .unwrap_or_default()
    })
}
// }}}

// Back {{{
#[component]
pub fn Back(to: Route) -> impl IntoView {
    view! {
        <div class="pagetop">
            <a class="toolbar-btn" href=to.path() title="Back" aria-label="Back">
                <Icon kind=IconKind::Back />
            </a>
        </div>
    }
}
// }}}

// IconButton {{{
#[component]
pub fn IconButton(
    kind: IconKind,
    #[prop(into)] label: String,
    on_click: Callback<()>,
    /// Left out of the tab order, for something that has keys for it
    #[prop(optional)]
    untabbed: bool,
) -> impl IntoView {
    view! {
        <button
            type="button"
            class="icon"
            title=label.clone()
            aria-label=label
            tabindex=untabbed.then_some("-1")
            on:click=move |_| on_click.run(())
        >
            <Icon kind=kind size=18 />
        </button>
    }
}
// }}}

// KeyLabel {{{
/// Where `key` is in `text`: at the start of a word if it is there, otherwise its first place
fn key_at(text: &str, key: char) -> Option<usize> {
    let same = |c: char| c.eq_ignore_ascii_case(&key);
    let mut first = None;
    let mut word_start = true;
    for (i, c) in text.char_indices() {
        if same(c) {
            if word_start {
                return Some(i);
            }
            first = first.or(Some(i));
        }
        word_start = c == ' ';
    }
    first
}

/// A label with the letter of its key picked out, shifting between blues at a pace and from a
/// point of its own while its key does something: while its scope, the nearest one above it
/// unless given, is on top, and while `lit` if given
#[component]
pub fn KeyLabel(
    #[prop(into)] text: String,
    key: char,
    #[prop(optional, into)] lit: Option<Signal<bool>>,
    #[prop(optional)] scope: Option<crate::keyscope::Scope>,
) -> impl IntoView {
    let scope = scope.unwrap_or_else(crate::keyscope::current);
    let lit = move || scope.lit() && lit.is_none_or(|l| l.get());
    let Some(at) = key_at(&text, key) else {
        return view! { <span>{text}</span> }.into_any();
    };
    let width = text[at..].chars().next().map_or(1, char::len_utf8);
    let (before, letter, after) = (
        text[..at].to_string(),
        text[at..at + width].to_string(),
        text[at + width..].to_string(),
    );
    let pace = 2.5 + js_sys::Math::random() * 1.5;
    let from = js_sys::Math::random() * pace;
    view! {
        <span>
            {before}
            <span class="keyletter" class:idle=move || !lit() style=format!("animation-duration:{pace:.2}s;animation-delay:-{from:.2}s")>{letter}</span>
            {after}
        </span>
    }
    .into_any()
}

/// The key of a control with no letter of its key in its label, in a box on its top right
/// corner, shown while ctrl is held on its own and its key does something, as `KeyLabel` lights
/// its letter. `key` is its name in `of`, the table that has it.
#[component]
pub fn KeyBadge(
    key: &'static str,
    of: &'static dyn crate::keyscope::Keyed,
    #[prop(optional, into)] lit: Option<Signal<bool>>,
    #[prop(optional)] scope: Option<crate::keyscope::Scope>,
) -> impl IntoView {
    debug_assert!(of.knows(key), "{:?} has no key {key:?}", of.name());
    let scope = scope.unwrap_or_else(crate::keyscope::current);
    let shown =
        move || crate::keyscope::badges_shown() && scope.lit() && lit.is_none_or(|l| l.get());
    let shown_as = match key {
        "enter" => "↵",
        "escape" => "esc",
        "delete" => "del",
        other => other,
    };
    let pace = 2.5 + js_sys::Math::random() * 1.5;
    let from = js_sys::Math::random() * pace;
    view! {
        <span class="keybadge" class:shown=shown aria-hidden="true">
            <span class="keyletter" style=format!("animation-duration:{pace:.2}s;animation-delay:-{from:.2}s")>{shown_as}</span>
        </span>
    }
}
// }}}

// Modal {{{
/// A sheet from the bottom on a phone
#[component]
pub fn Modal(
    #[prop(into)] title: Signal<String>,
    on_close: Callback<()>,
    #[prop(optional)] wide: bool,
    /// No title bar, for content with its own close button
    #[prop(optional)]
    bare: bool,
    children: Children,
) -> impl IntoView {
    let label = move || title.get();
    crate::keyscope::provide(crate::keyscope::Scope::new(
        crate::keyscope::Kind::Own,
        || true,
        on_close,
    ));
    // a press that starts in a field and is released over the backdrop must not close it
    let pressed_on_backdrop = StoredValue::new(false);
    let on_backdrop =
        |ev: &web_sys::Event| ev.target().is_some() && ev.target() == ev.current_target();
    // focus moves into the window, to the first box of its form if it has one, unless something
    // in it has it, and is restored on close
    let modal = NodeRef::<html::Div>::new();
    let focused = || web_sys::window()?.document()?.active_element();
    let focused_before = StoredValue::new_local(focused());
    Effect::new(move |_| {
        if modal.get().is_none() {
            return;
        }
        set_timeout(
            move || {
                let Some(Some(modal)) = modal.try_get_untracked() else {
                    return;
                };
                use wasm_bindgen::JsCast;
                // the window itself may have it already, from a key pressed as it opened
                let inside = focused()
                    .is_some_and(|f| modal.contains(Some(&f)) && !modal.is_same_node(Some(&f)));
                if !inside {
                    let first = modal
                        .query_selector(
                            "form input[type=text], form input[type=email], form textarea",
                        )
                        .ok()
                        .flatten()
                        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
                    let _ = first.map_or_else(|| modal.focus(), |first| first.focus());
                }
            },
            std::time::Duration::ZERO,
        );
    });
    // focus can still leave, as when what has it is taken away, so a key pressed outside the
    // topmost window brings it back in
    window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        let Some(Some(modal)) = modal.try_get_untracked() else {
            return;
        };
        let windows = document().query_selector_all(".modal").ok();
        let top = windows.and_then(|w| w.item(w.length().checked_sub(1)?));
        if !top.is_some_and(|t| modal.is_same_node(Some(&t)))
            || focused().is_some_and(|f| modal.contains(Some(&f)))
        {
            return;
        }
        if ev.key() == "Tab" {
            keep_focus_in(&modal, &ev);
        } else {
            let _ = modal.focus();
        }
    });
    on_cleanup(move || {
        use wasm_bindgen::JsCast;
        let back = focused_before.try_get_value().flatten();
        if let Some(back) = back.and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok())
            && back.is_connected()
        {
            let _ = back.focus();
        }
    });
    view! {
        <div
            class="backdrop"
            on:pointerdown=move |ev| pressed_on_backdrop.set_value(on_backdrop(&ev))
            on:click=move |ev| {
                if pressed_on_backdrop.get_value() && on_backdrop(&ev) {
                    on_close.run(());
                }
            }
        >
            <div
                class="modal"
                class:wide=wide
                class:bare=bare
                role="dialog"
                aria-modal="true"
                aria-label=label
                tabindex="-1"
                node_ref=modal
                on:click=|ev| ev.stop_propagation()
                on:keydown=move |ev| {
                    if let Some(modal) = modal.get_untracked() {
                        keep_focus_in(&modal, &ev);
                    }
                }
            >
                {(!bare).then(|| view! {
                    <header>
                        <h2>{move || title.get()}</h2>
                        <IconButton kind=IconKind::Close label="Close" on_click=on_close />
                    </header>
                })}
                <div class="body">{children()}</div>
            </div>
        </div>
    }
}
// }}}

// ConfirmDelete {{{
/// Asks before deleting `what`: return or the bin deletes it, and escape, the cross or a click
/// outside keeps it
#[component]
pub fn ConfirmDelete(
    #[prop(into)] what: String,
    on_delete: Callback<()>,
    on_keep: Callback<()>,
) -> impl IntoView {
    view! {
        <Modal title=format!("Delete {what}?") on_close=on_keep>
            <ReturnDoes run=on_delete />
            <div class="choices">
                <button type="button" class="ctx" title="Keep it" aria-label="Keep it" on:click=move |_| on_keep.run(())>
                    <Icon kind=IconKind::Close size=40 />
                </button>
                <button type="button" class="ctx cancel" title="Delete it" aria-label="Delete it" on:click=move |_| on_delete.run(())>
                    <Icon kind=IconKind::Bin size=48 />
                </button>
            </div>
        </Modal>
    }
}

/// Return runs `run` while the window it is in is on top, unless a button in it has focus and
/// takes return itself
#[component]
pub fn ReturnDoes(run: Callback<()>) -> impl IntoView {
    use wasm_bindgen::JsCast;
    let scope = crate::keyscope::current();
    window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        let on_button = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|t| t.closest(".modal button").ok().flatten().is_some());
        if ev.key() == "Enter" && !ev.default_prevented() && !on_button && scope.on_top() {
            ev.prevent_default();
            run.run(());
        }
    });
}
// }}}

// focus {{{
/// Focuses what `node` refers to whenever it is drawn
pub fn focus_when_drawn<E>(node: NodeRef<E>)
where
    E: leptos::tachys::html::element::ElementType,
    E::Output: wasm_bindgen::JsCast + Clone + Send + std::marker::Sync + 'static,
{
    Effect::new(move |_| {
        if let Some(element) = node.get() {
            focus_element(&element);
        }
    });
}

/// Focuses what `node` refers to now, if it is drawn
pub fn focus<E>(node: NodeRef<E>)
where
    E: leptos::tachys::html::element::ElementType,
    E::Output: wasm_bindgen::JsCast + Clone + Send + std::marker::Sync + 'static,
{
    if let Some(element) = node.get_untracked() {
        focus_element(&element);
    }
}

/// Focuses what `selector` finds once the change under way is drawn, for a key whose change
/// draws again what had focus, such as a card that moves to another list
pub fn focus_once_drawn(selector: String) {
    set_timeout(
        move || {
            if let Some(element) = document().query_selector(&selector).ok().flatten() {
                focus_element(&element);
            }
        },
        std::time::Duration::from_millis(150),
    );
}

fn focus_element(element: &impl wasm_bindgen::JsCast) {
    if let Some(element) = element.dyn_ref::<web_sys::HtmlElement>() {
        let _ = element.focus();
    }
}
// }}}

// keep_focus_in {{{
/// Tab past either end of a window comes back round to its other end, so the page behind it
/// never has focus while it is open
fn keep_focus_in(window: &web_sys::HtmlElement, ev: &web_sys::KeyboardEvent) {
    use wasm_bindgen::JsCast;
    if ev.key() != "Tab" || ev.default_prevented() {
        return;
    }
    let Ok(found) = window.query_selector_all(
        "button:not([disabled]), a[href], input:not([disabled]), select:not([disabled]), \
         textarea:not([disabled]), [tabindex]:not([tabindex='-1'])",
    ) else {
        return;
    };
    let stops: Vec<web_sys::HtmlElement> = (0..found.length())
        .filter_map(|i| found.item(i)?.dyn_into::<web_sys::HtmlElement>().ok())
        .filter(|e| {
            let r = e.get_bounding_client_rect();
            e.tab_index() >= 0 && r.width() > 0.0 && r.height() > 0.0
        })
        .filter(|e| !e.is_same_node(Some(window)))
        .collect();
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        ev.prevent_default();
        return;
    };
    let active = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.active_element());
    let on = |e: &web_sys::HtmlElement| active.as_ref().is_some_and(|a| e.is_same_node(Some(a)));
    let outside = !stops.iter().any(on);
    let wrap_to = match ev.shift_key() {
        true if on(first) || outside => Some(last),
        false if on(last) || outside => Some(first),
        _ => None,
    };
    if let Some(to) = wrap_to {
        ev.prevent_default();
        let _ = to.focus();
    }
}
// }}}

// Field {{{
#[component]
pub fn Field(
    #[prop(into)] label: Signal<String>,
    /// The key that puts focus in it, a letter of its label, which `keyscope::marked` acts on
    #[prop(optional)]
    key: Option<char>,
    children: Children,
) -> impl IntoView {
    view! {
        <label class="field" data-key=key.map(|k| k.to_ascii_lowercase().to_string())>
            <span>{move || match key {
                Some(key) => view! { <KeyLabel text=label.get() key=key /> }.into_any(),
                None => label.get().into_any(),
            }}</span>
            {children()}
        </label>
    }
}
// }}}

// Block {{{
/// For controls a `<label>` cannot wrap
#[component]
pub fn Block(
    #[prop(into)] label: String,
    #[prop(optional, into)] hint: String,
    children: Children,
) -> impl IntoView {
    view! {
        <div class="field">
            <span title=hint>{label}</span>
            {children()}
        </div>
    }
}
// }}}

// Choice {{{
/// `tone` is a CSS class that colours it: `start` or `target`
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub tone: &'static str,
}

impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>, tone: &'static str) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            tone,
        }
    }
}
// }}}

// Popover {{{
/// Whether a popover is open, and the button it hangs from. While open it has the keys and
/// escape closes it.
#[derive(Clone, Copy)]
pub struct PopoverState {
    pub open: RwSignal<bool>,
    pub button: NodeRef<html::Button>,
    /// Left, top, and the button's width
    at: RwSignal<(f64, f64, f64)>,
    /// Whether closing by a pick or escape gives focus back to the button
    refocus: bool,
}

impl PopoverState {
    pub fn new(refocus: bool) -> Self {
        let state = Self {
            open: RwSignal::new(false),
            button: NodeRef::new(),
            at: RwSignal::new((0.0, 0.0, 0.0)),
            refocus,
        };
        let open = state.open;
        crate::keyscope::Scope::new(
            crate::keyscope::Kind::Own,
            move || open.get(),
            Callback::new(move |()| state.close()),
        );
        state
    }

    /// Under its button, moved to stay inside the window when its `size` is known
    pub fn show(self, size: Option<(f64, f64)>) {
        if let Some(b) = self.button.get_untracked() {
            let r = b.get_bounding_client_rect();
            let (mut x, mut y) = (r.left(), r.bottom() + 2.0);
            if let (Some((w, h)), Some(window)) = (size, web_sys::window()) {
                let inner = |v: Result<wasm_bindgen::JsValue, _>| v.ok().and_then(|v| v.as_f64());
                let width = inner(window.inner_width()).unwrap_or(1280.0);
                let height = inner(window.inner_height()).unwrap_or(800.0);
                x = x.min(width - w).max(4.0);
                y = y.min(height - h).max(4.0);
            }
            self.at.set((x, y, r.width()));
        }
        self.open.set(true);
    }

    /// By a pick or escape
    pub fn close(self) {
        self.open.set(false);
        if self.refocus
            && let Some(b) = self.button.get_untracked()
        {
            let _ = b.focus();
        }
    }
}

/// Shown under its button while open, over a backdrop that a click on closes it without a pick
#[component]
pub fn Popover(
    state: PopoverState,
    #[prop(optional)] class: &'static str,
    /// As wide as its button
    #[prop(optional)]
    button_wide: bool,
    children: ChildrenFn,
) -> impl IntoView {
    let children = StoredValue::new(children);
    view! {
        <Show when=move || state.open.get()>
            <div class="picker-backdrop" on:click=move |ev| { ev.prevent_default(); state.open.set(false); }></div>
            <div
                class=format!("popover {class}")
                // it can sit inside a label, which would press the button again
                on:click=|ev| ev.prevent_default()
                style=move || {
                    let (x, y, w) = state.at.get();
                    if button_wide { format!("left:{x}px;top:{y}px;width:{w}px") } else { format!("left:{x}px;top:{y}px") }
                }
            >
                {children.read_value()()}
            </div>
        </Show>
    }
}
// }}}

// Picker {{{
/// A button that opens a searchable list of `choices`
#[component]
pub fn Picker(
    #[prop(into)] value: Signal<String>,
    #[prop(into)] choices: Signal<Vec<Choice>>,
    on_change: Callback<String>,
    #[prop(optional, into)] placeholder: String,
    /// A request for the list of one of several rows to open, and this one's row. It opens
    /// when asked for, and takes the request so that no other row, or later one, sees it.
    #[prop(optional)]
    opener: Option<(RwSignal<Option<usize>>, usize)>,
    /// Open as soon as it is made
    #[prop(optional)]
    open_now: bool,
    /// Told when the list closes, picked from or not
    #[prop(optional)]
    on_close: Option<Callback<()>>,
    /// Told when the list opens
    #[prop(optional)]
    on_open: Option<Callback<()>>,
) -> impl IntoView {
    let state = PopoverState::new(false);
    let open = state.open;
    if let Some(on_close) = on_close {
        Effect::new(move |was: Option<bool>| {
            let now = open.get();
            if was == Some(true) && !now {
                on_close.run(());
            }
            now
        });
    }
    let found = crate::searchlist::SearchList::new(move |typed| {
        choices.with(|all| crate::fuzzy::ranked(typed, all, |c| &c.label))
    });
    let search = NodeRef::<html::Input>::new();
    focus_when_drawn(search);
    let current = Memo::new(move |_| {
        let v = value.get();
        choices.with(|all| all.iter().find(|c| c.value == v).cloned())
    });
    let show = move || {
        found.reset();
        state.show(None);
        if let Some(on_open) = on_open {
            on_open.run(());
        }
    };
    if let Some((asked, row)) = opener {
        Effect::new(move |_| {
            if asked.get() == Some(row) {
                asked.set(None);
                show();
            }
        });
    }
    if open_now {
        Effect::new(move |_| show());
    }
    let take = move |value: String| {
        state.close();
        on_change.run(value);
    };
    view! {
        <button type="button" class="picker" node_ref=state.button on:click=move |_| show()>
            {move || match current.get() {
                Some(c) => view! { <span class=c.tone>{c.label}</span> }.into_any(),
                None => view! { <span class="muted">{placeholder.clone()}</span> }.into_any(),
            }}
            <span class="chevron">"▾"</span>
        </button>
        <Popover state=state button_wide=true>
                <input
                    class="search"
                    node_ref=search
                    placeholder="Search…"
                    prop:value=move || found.typed.get()
                    on:input=move |ev| found.input(&ev)
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" {
                            // so it does not close what is under it too
                            ev.prevent_default();
                            state.close();
                        } else if found.key(&ev, |c| take(c.value)) {
                            ev.stop_propagation();
                        }
                    }
                />
                <ul node_ref=found.list>
                    <For each=move || found.shown.get().into_iter().enumerate() key=|(i, c)| (*i, c.value.clone()) children=move |(i, c)| {
                        let pick = c.value.clone();
                        view! {
                            <li><button
                                type="button"
                                class=c.tone
                                class:at=move || found.is_at(i)
                                on:click=move |_| take(pick.clone())
                                on:pointerenter=move |_| found.at.set(i)
                            >{c.label}</button></li>
                        }
                    } />
                    <Show when=move || found.shown.with(Vec::is_empty)><li class="none">"No results"</li></Show>
                </ul>
        </Popover>
    }
}
// }}}

// Hours {{{
// Toggle {{{
/// On or off, flipped by a click anywhere on it, or by space, return or the arrows
#[component]
pub fn Toggle(
    #[prop(into)] on: Signal<bool>,
    on_change: Callback<bool>,
    #[prop(into)] label: String,
    /// Left out of the tab order, for a list the arrows move through
    #[prop(optional)]
    untabbed: bool,
    /// The key that flips it, shown on it while ctrl is held, from the table that has it
    #[prop(optional)]
    key: Option<(&'static str, &'static dyn crate::keyscope::Keyed)>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            data-key=key.map(|(k, _)| k)
            class="toggle"
            class:on=move || on.get()
            role="switch"
            aria-checked=move || on.get().to_string()
            aria-label=label.clone()
            title=label
            tabindex=untabbed.then_some("-1")
            on:click=move |_| on_change.run(!on.get_untracked())
            on:keydown=move |ev| {
                let to = match ev.key().as_str() {
                    "ArrowLeft" => Some(false),
                    "ArrowRight" => Some(true),
                    _ => None,
                };
                if let Some(to) = to {
                    ev.prevent_default();
                    ev.stop_propagation();
                    on_change.run(to);
                }
            }
        >
            <span class="knob"></span>
            {key.map(|(key, of)| view! { <KeyBadge key=key of=of /> })}
        </button>
    }
}
// }}}

/// A level out of `max`: a thin cell for zero, then one cell per step, lit from the left. One
/// tab stop, whose arrows, home and end, or a digit, set it. With a `max` of one it is a toggle.
#[component]
pub fn Hours(
    #[prop(into)] value: Signal<i64>,
    on_change: Callback<u8>,
    #[prop(default = 8)] max: u8,
) -> impl IntoView {
    if max == 1 {
        return view! {
            <Toggle
                on=Signal::derive(move || value.get() > 0)
                on_change=Callback::new(move |on: bool| on_change.run(u8::from(on)))
                label="Allowed"
            />
        }
        .into_any();
    }
    let on_key = move |ev: web_sys::KeyboardEvent| {
        let now = value.get_untracked().clamp(0, i64::from(max)) as u8;
        let key = ev.key();
        let to = match key.as_str() {
            "ArrowLeft" | "ArrowDown" => Some(now.saturating_sub(1)),
            "ArrowRight" | "ArrowUp" => Some((now + 1).min(max)),
            "Home" => Some(0),
            "End" => Some(max),
            digit => digit.parse::<u8>().ok().filter(|d| *d <= max),
        };
        if let Some(to) = to {
            ev.prevent_default();
            ev.stop_propagation();
            on_change.run(to);
        }
    };
    view! {
        <div
            class="hours"
            role="slider"
            tabindex="0"
            aria-label="Hours"
            aria-valuemin="0"
            aria-valuemax=max.to_string()
            aria-valuenow=move || value.get().to_string()
            on:keydown=on_key
        >
            <button
                type="button"
                class="cell none"
                tabindex="-1"
                class:lit=move || value.get() == 0
                title=format!("0/{max}")
                on:click=move |_| on_change.run(0)
            ></button>
            {(1..=max)
                .map(|n| {
                    let lit = move || value.get() >= i64::from(n);
                    view! {
                        <button
                            type="button"
                            class="cell"
                            tabindex="-1"
                            class:lit=lit
                            title=format!("{n}/{max}")
                            on:click=move |_| on_change.run(n)
                        ></button>
                    }
                })
                .collect_view()}
            <span class="small">{move || format!("{}/{max}", value.get())}</span>
        </div>
    }
    .into_any()
}
// }}}

// List {{{
#[component]
pub fn List(
    #[prop(into)] label: String,
    #[prop(into)] empty: String,
    #[prop(into)] add: String,
    #[prop(into)] count: Signal<usize>,
    on_add: Callback<()>,
    /// The key that adds one, picked out in the add button's words
    #[prop(optional)]
    add_key: Option<char>,
    /// The key that puts the keys on the list, picked out in its label
    #[prop(optional)]
    label_key: Option<char>,
    /// While the add buttons' keys do something, when that is not always
    #[prop(optional, into)]
    keys_lit: Option<Signal<bool>>,
    /// A second add button: its words, key, title and action
    #[prop(optional)]
    also: Option<(&'static str, char, &'static str, Callback<()>)>,
    /// An icon button beside the add buttons
    #[prop(optional)]
    extra: Option<(IconKind, &'static str, Callback<()>)>,
    children: Children,
) -> impl IntoView {
    view! {
        <div class="field">
            {match label_key {
                // the key that brings the keys here is the page's
                Some(key) => view! { <KeyLabel text=label.clone() key=key scope=crate::keyscope::PAGE /> }.into_any(),
                None => view! { <span>{label.clone()}</span> }.into_any(),
            }}
            <div class="list">
                <Show when=move || count.get() == 0>
                    <p class="none">{empty.clone()}</p>
                </Show>
                {children()}
            </div>
            <div class="adds">
                <button type="button" class="add" on:click=move |_| on_add.run(())>
                    "+ "
                    {match add_key {
                        Some(key) => view! { <KeyLabel text=add.clone() key=key lit=keys_lit.unwrap_or(Signal::stored(true)) /> }.into_any(),
                        None => add.clone().into_any(),
                    }}
                </button>
                {also.map(|(words, key, title, on_click)| view! {
                    <button type="button" class="add" title=title on:click=move |_| on_click.run(())>
                        <KeyLabel text=words key=key lit=keys_lit.unwrap_or(Signal::stored(true)) />
                    </button>
                })}
                {extra.map(|(kind, label, on_click)| view! { <IconButton kind=kind label=label on_click=on_click /> })}
            </div>
        </div>
    }
}
// }}}

// Actions {{{
#[component]
pub fn Actions(
    on_cancel: Callback<()>,
    #[prop(optional)] on_delete: Option<Callback<()>>,
) -> impl IntoView {
    view! {
        <div class="actions">
            {on_delete.map(|d| view! { <button type="button" class="danger" on:click=move |_| d.run(())>"Delete"</button> })}
            <span class="grow"></span>
            <button type="button" on:click=move |_| on_cancel.run(())>"Cancel"</button>
            <button type="submit" class="primary">"Save"</button>
        </div>
    }
}
// }}}

// Text {{{
#[component]
pub fn Text(
    #[prop(into)] value: Signal<String>,
    on_input: Callback<String>,
    #[prop(optional, into)] placeholder: String,
    #[prop(optional, into)] kind: String,
) -> impl IntoView {
    let kind = if kind.is_empty() {
        "text".to_string()
    } else {
        kind
    };
    view! {
        <input
            type=kind
            placeholder=placeholder
            prop:value=move || value.get()
            on:input=move |ev| on_input.run(event_target_value(&ev))
        />
    }
}
// }}}

// Number {{{
#[component]
pub fn Number(
    #[prop(into)] value: Signal<i64>,
    on_input: Callback<i64>,
    #[prop(optional)] min: Option<i64>,
    #[prop(optional)] max: Option<i64>,
) -> impl IntoView {
    view! {
        <input
            type="number"
            inputmode="numeric"
            min=min.map(|m| m.to_string())
            max=max.map(|m| m.to_string())
            prop:value=move || value.get().to_string()
            on:input=move |ev| {
                if let Ok(n) = event_target_value(&ev).trim().parse::<i64>() {
                    on_input.run(n);
                }
            }
        />
    }
}
// }}}

// Segmented {{{
/// One of a few options side by side, the chosen one lit. `options` are (value, label) pairs.
#[component]
pub fn Segmented(
    #[prop(into)] value: Signal<String>,
    options: Vec<(&'static str, &'static str)>,
    on_change: Callback<String>,
) -> impl IntoView {
    view! {
        <div class="segmented" role="radiogroup">
            {options.into_iter().map(|(option, label)| view! {
                <button
                    type="button"
                    role="radio"
                    class:on=move || value.get() == option
                    aria-checked=move || (value.get() == option).to_string()
                    on:click=move |_| on_change.run(option.to_string())
                >
                    {label}
                </button>
            }).collect_view()}
        </div>
    }
}
// }}}

// Select {{{
/// `options` are (value, label) pairs
#[component]
pub fn Select(
    #[prop(into)] value: Signal<String>,
    options: Signal<Vec<(String, String)>>,
    on_change: Callback<String>,
) -> impl IntoView {
    view! {
        <select on:change=move |ev| on_change.run(event_target_value(&ev)) prop:value=move || value.get()>
            {move || {
                let current = value.get();
                options
                    .get()
                    .into_iter()
                    .map(|(v, label)| {
                        let selected = v == current;
                        view! { <option value=v selected=selected>{label}</option> }
                    })
                    .collect_view()
            }}
        </select>
    }
}
// }}}

// options {{{
// }}}

// Status {{{
#[component]
pub fn Status() -> impl IntoView {
    let sync = use_sync();
    view! {
        <span class="status" class:warn=move || sync.link.get() != Link::Live>
            {move || match sync.link.get() {
                Link::Connecting => "Connecting…",
                Link::Down => "Offline, reconnecting…",
                Link::Outdated => "Out of date, reload the page",
                Link::Live if sync.recalculating() => "Recalculating…",
                Link::Live => "Up to date",
            }}
        </span>
    }
}
// }}}

// let_go_of_focus {{{
/// For a press whose default is prevented, which would otherwise leave focus, and an open text
/// box, where it was
pub fn let_go_of_focus() {
    use wasm_bindgen::JsCast;
    let focused = document()
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(focused) = focused {
        let _ = focused.blur();
    }
}
// }}}

// window_listener {{{
/// Removed when the current owner is cleaned up
/// The arrow keys, and h j k l unless the page's own keys took them, move focus between the
/// elements `selector` finds, to the nearest one that way on the screen, a step across counting
/// double; with none of them focused, to the first. Only while the scope this is made in is on
/// top, so not while typing or with a window over it.
pub fn arrows_between(selector: &'static str) {
    use wasm_bindgen::JsCast;
    let scope = crate::keyscope::current();
    window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        let (dx, dy) = match ev.key().as_str() {
            "ArrowLeft" | "h" => (-1.0, 0.0),
            "ArrowRight" | "l" => (1.0, 0.0),
            "ArrowUp" | "k" => (0.0, -1.0),
            "ArrowDown" | "j" => (0.0, 1.0),
            _ => return,
        };
        if ev.default_prevented()
            || ev.ctrl_key()
            || ev.meta_key()
            || ev.alt_key()
            || ev.shift_key()
        {
            return;
        }
        if !scope.on_top() {
            return;
        }
        let Ok(found) = document().query_selector_all(selector) else {
            return;
        };
        let all: Vec<web_sys::HtmlElement> = (0..found.length())
            .filter_map(|i| found.item(i)?.dyn_into::<web_sys::HtmlElement>().ok())
            .collect();
        let active = document().active_element();
        let here = active.as_ref().and_then(|a| {
            all.iter()
                .find(|e| a.is_same_node(Some(e)) || e.contains(Some(a)))
        });
        let centre = |e: &web_sys::HtmlElement| {
            let r = e.get_bounding_client_rect();
            (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0)
        };
        let to = match here {
            None => all.first(),
            Some(here) => {
                let (x, y) = centre(here);
                all.iter()
                    .filter(|e| !e.is_same_node(Some(here)))
                    .filter_map(|e| {
                        let (ex, ey) = centre(e);
                        let along = (ex - x) * dx + (ey - y) * dy;
                        let across = ((ex - x) * dy).abs() + ((ey - y) * dx).abs();
                        (along > 1.0).then_some((along + 2.0 * across, e))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, e)| e)
            }
        };
        if let Some(to) = to {
            ev.prevent_default();
            let _ = to.focus();
        }
    });
}

pub fn window_listener<E>(event: &'static str, handler: impl FnMut(E) + 'static)
where
    E: wasm_bindgen::convert::FromWasmAbi + 'static,
{
    listen(event, false, handler);
}

pub fn window_capture<E>(event: &'static str, handler: impl FnMut(E) + 'static)
where
    E: wasm_bindgen::convert::FromWasmAbi + 'static,
{
    listen(event, true, handler);
}

fn listen<E>(event: &'static str, capture: bool, handler: impl FnMut(E) + 'static)
where
    E: wasm_bindgen::convert::FromWasmAbi + 'static,
{
    use wasm_bindgen::{JsCast, closure::Closure};
    let Some(window) = web_sys::window() else {
        return;
    };
    let closure = Closure::<dyn FnMut(E)>::new(handler);
    let heard = closure.as_ref().unchecked_ref();
    let _ = window.add_event_listener_with_callback_and_bool(event, heard, capture);
    let closure = StoredValue::new_local(closure);
    // the window is not Send, so it is looked up again
    on_cleanup(move || {
        if let Some(window) = web_sys::window() {
            closure.try_with_value(|c| {
                let heard = c.as_ref().unchecked_ref();
                let _ = window.remove_event_listener_with_callback_and_bool(event, heard, capture);
            });
        }
    });
}
// }}}

// hashed {{{
/// A list key that changes whenever anything in the entry does, so it is redrawn
pub fn hashed<T: std::hash::Hash>(item: &T) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    item.hash(&mut hasher);
    hasher.finish()
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_picked_out_at_the_start_of_a_word_before_anywhere_else() {
        assert_eq!(key_at("Split by person", 's'), Some(0));
        assert_eq!(key_at("Split by person", 'p'), Some(9));
        assert_eq!(key_at("My items", 'i'), Some(3));
        assert_eq!(key_at("Milestone", 'e'), Some(3));
        assert_eq!(key_at("Add Worker", 'a'), Some(0));
        assert_eq!(key_at("Delay", 'x'), None);
    }
}
// }}}
