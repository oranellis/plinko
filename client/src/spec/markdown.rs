//! A requirement's documents, in Markdown: shown rendered, and written as plain text.

// modules {{{
use std::ops::Range;

use leptos::prelude::*;
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag};
// }}}

// parsing {{{
fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Where each top level block of `text` is: a paragraph, a heading, a list, a table, a quote or
/// a block of code. What is between them, blank lines, belongs to none.
pub fn blocks(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        match event {
            Event::Start(_) => {
                if depth == 0 {
                    start = range.start;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    found.push(start..range.end);
                }
            }
            // a rule or raw html on its own line
            _ if depth == 0 => found.push(range),
            _ => {}
        }
    }
    // a block ends where its text does, without the line break after it
    for range in &mut found {
        while range.end > range.start && text[..range.end].ends_with(['\n', '\r']) {
            range.end -= 1;
        }
    }
    found
}

/// Only addresses on the web, mail and places on the page are followed
fn safe_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    match lower.split_once(':') {
        Some((scheme, _)) if !scheme.contains(['/', '?', '#']) => {
            matches!(scheme, "http" | "https" | "mailto")
        }
        _ => true,
    }
}

/// The text as html, with any html in it shown as text and only safe links followed
pub fn html(text: &str) -> String {
    let events = Parser::new_ext(text, options()).map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) if !safe_url(&dest_url) => Event::Start(Tag::Link {
            link_type,
            dest_url: CowStr::Borrowed("#"),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) if !safe_url(&dest_url) => Event::Start(Tag::Image {
            link_type,
            dest_url: CowStr::Borrowed(""),
            title,
            id,
        }),
        other => other,
    });
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events);
    out
}
// }}}

// DocumentEditor {{{
/// Rendered from its Markdown, and written as plain text: a click on it opens the text, and
/// leaving the text shows it rendered again
#[component]
pub fn DocumentEditor(
    #[prop(into)] value: Signal<String>,
    on_change: Callback<String>,
    /// Shown, but not changed
    #[prop(optional, into)]
    readonly: Signal<bool>,
) -> impl IntoView {
    let editing = RwSignal::new(false);
    let typed = RwSignal::new(String::new());
    let area = NodeRef::<leptos::html::Textarea>::new();
    let done = move || {
        if !editing.try_get_untracked().unwrap_or(false) {
            return;
        }
        editing.try_set(false);
        let Some(now) = typed.try_get_untracked() else {
            return;
        };
        if value.try_with_untracked(|v| *v != now).unwrap_or(false) {
            on_change.run(now);
        }
    };
    // a window closed while the text is open keeps what was written in it
    on_cleanup(done);
    let open = move || {
        if readonly.get_untracked() || editing.get_untracked() {
            return;
        }
        typed.set(value.get_untracked());
        editing.set(true);
    };
    // as tall as what is written, with room to go on
    let rows = move || {
        typed
            .with(|t| t.lines().count() + 2)
            .clamp(6, 40)
            .to_string()
    };
    view! {
        <div class="doceditor" class:readonly=move || readonly.get()>
            <Show when=move || editing.get() fallback=move || view! {
                <Show when=move || value.with(|v| !v.trim().is_empty()) fallback=move || view! {
                    <Show when=move || !readonly.get()>
                        <button type="button" class="plain docadd" on:click=move |_| open()>"+ Write about it, in Markdown"</button>
                    </Show>
                }>
                    <div class="docblock docview" title=move || if readonly.get() { "" } else { "Click to edit it" } on:click=move |ev| {
                        // a link is followed, not edited
                        use wasm_bindgen::JsCast;
                        let on_link = ev.target()
                            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                            .is_some_and(|e| e.closest("a").ok().flatten().is_some());
                        if !on_link {
                            open();
                        }
                    } inner_html=move || html(&value.get())></div>
                </Show>
            }>
                <DocText typed=typed area=area rows=Signal::derive(rows) on_done=Callback::new(move |()| done()) />
                <p class="small dochint">"Markdown: **bold**, _italic_, # heading, - list. Escape, ctrl+enter or a click outside shows it."</p>
            </Show>
        </div>
    }
}

/// The document's text while it is written
#[component]
fn DocText(
    typed: RwSignal<String>,
    area: NodeRef<leptos::html::Textarea>,
    rows: Signal<String>,
    on_done: Callback<()>,
) -> impl IntoView {
    crate::ui::focus_when_drawn(area);
    view! {
        <textarea
            node_ref=area
            class="docarea"
            rows=rows
            prop:value=move || typed.get()
            on:input=move |ev| typed.set(event_target_value(&ev))
            on:blur=move |_| { let _ = on_done.try_run(()); }
            on:keydown=move |ev| {
                // ctrl+enter, or escape, shows it rendered; escape goes no further
                if (ev.key() == "Enter" && ev.ctrl_key()) || ev.key() == "Escape" {
                    ev.prevent_default();
                    ev.stop_propagation();
                    let _ = on_done.try_run(());
                }
            }
        ></textarea>
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_splits_into_its_top_level_blocks() {
        let text = "# Title\n\nA paragraph\nover two lines.\n\n- one\n- two\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let found: Vec<&str> = blocks(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(
            found,
            vec![
                "# Title",
                "A paragraph\nover two lines.",
                "- one\n- two",
                "| a | b |\n| --- | --- |\n| 1 | 2 |"
            ]
        );
    }

    #[test]
    fn html_and_unsafe_links_in_a_document_are_shown_as_text() {
        let out = html("<script>alert(1)</script>\n\n[x](javascript:alert(1)) [y](https://e.com)");
        assert!(!out.contains("<script"));
        assert!(out.contains("&lt;script&gt;"));
        assert!(out.contains("href=\"#\""));
        assert!(out.contains("href=\"https://e.com\""));
    }
}
// }}}
