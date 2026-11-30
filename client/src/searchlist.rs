//! A search box over a list: what is typed, what matches it best first, and the one row the
//! arrows have marked, which stays in view.

// modules {{{
use leptos::{html, prelude::*};
// }}}

pub struct SearchList<T: Send + Sync + 'static> {
    pub typed: RwSignal<String>,
    pub at: RwSignal<usize>,
    pub shown: Memo<Vec<T>>,
    /// The list's element, which is scrolled to keep the marked row in view
    pub list: NodeRef<html::Ul>,
}

// every part is a handle, whatever it holds
impl<T: Send + Sync + 'static> Clone for SearchList<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for SearchList<T> {}

// impl SearchList {{{
impl<T: Clone + PartialEq + Send + Sync + 'static> SearchList<T> {
    /// `matches` gives what is offered for what is typed, best first
    pub fn new(matches: impl Fn(&str) -> Vec<T> + Send + Sync + 'static) -> Self {
        let typed = RwSignal::new(String::new());
        let at = RwSignal::new(0);
        let list = NodeRef::<html::Ul>::new();
        let shown = Memo::new(move |_| typed.with(|t| matches(t)));
        // a shorter list leaves the mark on its last row
        Effect::new(move |_| {
            let last = shown.with(Vec::len).saturating_sub(1);
            if at.get_untracked() > last {
                at.set(last);
            }
        });
        Effect::new(move |_| {
            at.track();
            request_animation_frame(move || {
                if let Some(list) = list.try_get_untracked().flatten() {
                    reveal(&list);
                }
            });
        });
        Self {
            typed,
            at,
            shown,
            list,
        }
    }

    /// For the search box's input
    pub fn input(self, ev: &leptos::ev::Event) {
        self.typed.set(event_target_value(ev));
        self.at.set(0);
    }

    pub fn reset(self) {
        self.typed.set(String::new());
        self.at.set(0);
    }

    pub fn is_at(self, row: usize) -> bool {
        self.at.get() == row
    }

    pub fn marked(self) -> Option<T> {
        self.shown
            .with_untracked(|s| s.get(self.at.get_untracked()).cloned())
    }

    /// ↑ and ↓ move the mark, and return picks the marked one. Returns whether it took the key.
    pub fn key(self, ev: &web_sys::KeyboardEvent, pick: impl FnOnce(T)) -> bool {
        // an input method's keys are its own while it composes
        if ev.is_composing() {
            return false;
        }
        let last = self.shown.with_untracked(Vec::len).saturating_sub(1);
        match ev.key().as_str() {
            "ArrowDown" => self.at.update(|a| *a = (*a + 1).min(last)),
            "ArrowUp" => self.at.update(|a| *a = a.saturating_sub(1)),
            "Enter" => {
                if let Some(item) = self.marked() {
                    pick(item);
                }
            }
            _ => return false,
        }
        ev.prevent_default();
        true
    }
}
// }}}

// reveal {{{
/// Scrolls `list` just enough to show its marked row
fn reveal(list: &web_sys::Element) {
    let Some(row) = list.query_selector(".at").ok().flatten() else {
        return;
    };
    let (r, l) = (
        row.get_bounding_client_rect(),
        list.get_bounding_client_rect(),
    );
    let top = list.scroll_top();
    if r.top() < l.top() {
        list.set_scroll_top(top - (l.top() - r.top()).ceil() as i32);
    } else if r.bottom() > l.bottom() {
        list.set_scroll_top(top + (r.bottom() - l.bottom()).ceil() as i32);
    }
}
// }}}
