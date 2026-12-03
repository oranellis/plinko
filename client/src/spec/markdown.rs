//! A requirement's documents, in Markdown: shown rendered, and edited a block at a time, as a
//! paragraph, a heading, a list or a table, with the whole text a toggle away.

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

/// `text` with the block at `range` replaced by `with`, kept apart from its neighbours by a
/// blank line; an empty `with` takes the block out
pub fn replace(text: &str, range: Range<usize>, with: &str) -> String {
    let before = text[..range.start].trim_end_matches(['\n', '\r', ' ']);
    let after = text[range.end..].trim_start_matches(['\n', '\r']);
    let with = with.trim_matches(['\n', '\r']);
    [before, with, after]
        .into_iter()
        .filter(|p| !p.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
// }}}

// tables {{{
/// The cells of a table block, the header first, or `None` if it is not one
pub fn table(block: &str) -> Option<Vec<Vec<String>>> {
    let lines: Vec<&str> = block.lines().collect();
    let divider = lines.get(1)?;
    let is_divider = divider.contains('-')
        && divider
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'));
    if !lines.first()?.contains('|') || !is_divider {
        return None;
    }
    let cells = |line: &str| -> Vec<String> {
        let line = line.trim();
        let line = line.strip_prefix('|').unwrap_or(line);
        let line = line.strip_suffix('|').unwrap_or(line);
        // a pipe after a backslash is in the cell
        let mut cells = vec![String::new()];
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if chars.peek() == Some(&'|') => {
                    chars.next();
                    if let Some(cell) = cells.last_mut() {
                        cell.push('|');
                    }
                }
                '|' => cells.push(String::new()),
                c => {
                    if let Some(cell) = cells.last_mut() {
                        cell.push(c);
                    }
                }
            }
        }
        cells.into_iter().map(|c| c.trim().to_string()).collect()
    };
    let mut rows = vec![cells(lines[0])];
    rows.extend(lines[2..].iter().map(|l| cells(l)));
    let width = rows.iter().map(Vec::len).max().unwrap_or(1);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    Some(rows)
}

/// A table's cells as Markdown
pub fn table_text(rows: &[Vec<String>]) -> String {
    let width = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let line = |row: &[String]| {
        let cells: Vec<String> = (0..width)
            .map(|i| row.get(i).map_or("", String::as_str).replace('|', "\\|"))
            .collect();
        format!("| {} |", cells.join(" | "))
    };
    let mut out = vec![line(rows.first().map_or(&[][..], Vec::as_slice))];
    out.push(format!("|{}", " --- |".repeat(width)));
    out.extend(rows.iter().skip(1).map(|r| line(r)));
    out.join("\n")
}
// }}}

// DocumentEditor {{{
/// Rendered, a block at a time: a click on one edits its text, or its cells for a table, and
/// leaving it puts it back. The toolbar formats what is selected in the block being edited.
#[component]
pub fn DocumentEditor(
    #[prop(into)] value: Signal<String>,
    on_change: Callback<String>,
    /// Shown, but not changed
    #[prop(optional, into)]
    readonly: Signal<bool>,
) -> impl IntoView {
    let raw = RwSignal::new(false);
    // the block being edited, by its place among the blocks, and its text as typed
    let editing = RwSignal::new(None::<usize>);
    let typed = RwSignal::new(String::new());
    let area = NodeRef::<leptos::html::Textarea>::new();
    let ranges = Memo::new(move |_| value.with(|v| blocks(v)));
    let commit = move || {
        let Some(at) = editing.get_untracked() else {
            return;
        };
        editing.set(None);
        let text = value.get_untracked();
        let now = typed.get_untracked();
        let changed = match ranges.with_untracked(|r| r.get(at).cloned()) {
            Some(range) => replace(&text, range, &now),
            // a new block at the end
            None if now.trim().is_empty() => return,
            None => replace(&text, text.len()..text.len(), &now),
        };
        if changed != text {
            on_change.run(changed);
        }
    };
    let open = move |at: usize| {
        if readonly.get_untracked() {
            return;
        }
        commit();
        let text = value
            .with_untracked(|v| {
                ranges.with_untracked(|r| r.get(at).map(|r| v[r.clone()].to_string()))
            })
            .unwrap_or_default();
        typed.set(text);
        editing.set(Some(at));
    };
    let format = move |before: &str, after: &str, line: bool| {
        let Some(area) = area.get_untracked() else {
            return;
        };
        let text = typed.get_untracked();
        let start = area.selection_start().ok().flatten().unwrap_or(0) as usize;
        let end = area.selection_end().ok().flatten().unwrap_or(0) as usize;
        // the selection counts utf-16 units
        let byte = |units: usize| {
            let mut count = 0;
            for (i, c) in text.char_indices() {
                if count >= units {
                    return i;
                }
                count += c.len_utf16();
            }
            text.len()
        };
        let (start, end) = (byte(start), byte(end));
        let changed = match line {
            // at the start of each line selected
            true => {
                let from = text[..start].rfind('\n').map_or(0, |i| i + 1);
                let lines: Vec<String> = text[from..end.max(from)]
                    .split('\n')
                    .map(|l| format!("{before}{l}"))
                    .collect();
                let lines = if lines.is_empty() {
                    vec![before.to_string()]
                } else {
                    lines
                };
                format!(
                    "{}{}{}",
                    &text[..from],
                    lines.join("\n"),
                    &text[end.max(from)..]
                )
            }
            false => format!(
                "{}{before}{}{after}{}",
                &text[..start],
                &text[start..end],
                &text[end..]
            ),
        };
        typed.set(changed);
        let _ = area.focus();
    };
    let add = move || {
        if readonly.get_untracked() {
            return;
        }
        commit();
        typed.set(String::new());
        editing.set(Some(usize::MAX));
    };
    view! {
        <div class="doceditor" class:readonly=move || readonly.get()>
            <div class="doctools">
                <Show when=move || editing.get().is_some() && !raw.get()>
                    <button type="button" class="plain" title="Bold" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("**", "**", false)><b>"B"</b></button>
                    <button type="button" class="plain" title="Italic" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("_", "_", false)><i>"I"</i></button>
                    <button type="button" class="plain" title="Code" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("`", "`", false)>"<>"</button>
                    <button type="button" class="plain" title="Link" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("[", "](https://)", false)>"Link"</button>
                    <button type="button" class="plain" title="Heading" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("## ", "", true)>"H"</button>
                    <button type="button" class="plain" title="List" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("- ", "", true)>"•"</button>
                    <button type="button" class="plain" title="Numbered list" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("1. ", "", true)>"1."</button>
                    <button type="button" class="plain" title="Quote" on:mousedown=|ev| ev.prevent_default() on:click=move |_| format("> ", "", true)>"❝"</button>
                    <button type="button" class="plain" title="Table" on:mousedown=|ev| ev.prevent_default() on:click=move |_| {
                        typed.set(table_text(&[vec!["Column".to_string(), "Column".to_string()], vec![String::new(), String::new()]]));
                    }>"Table"</button>
                </Show>
                <span class="spacer"></span>
                <button type="button" class="plain" class:on=move || raw.get() title="The whole document as Markdown" on:click=move |_| {
                    commit();
                    raw.update(|r| *r = !*r);
                }>"Markdown"</button>
            </div>
            <Show when=move || !raw.get() fallback=move || view! {
                <textarea
                    class="docraw"
                    readonly=move || readonly.get()
                    prop:value=move || value.get()
                    on:change=move |ev| on_change.run(event_target_value(&ev))
                ></textarea>
            }>
                <div class="docblocks">
                    {move || {
                        let text = value.get();
                        ranges.get().into_iter().enumerate().map(|(at, range)| {
                            let source = text[range].to_string();
                            view! {
                                <Show when=move || editing.get() == Some(at) fallback={
                                    let source = source.clone();
                                    move || view! {
                                        <div class="docblock" on:click=move |ev| {
                                            // a link is followed, not edited
                                            use wasm_bindgen::JsCast;
                                            let on_link = ev.target()
                                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                                .is_some_and(|e| e.closest("a").ok().flatten().is_some());
                                            if !on_link {
                                                open(at);
                                            }
                                        } inner_html=html(&source)></div>
                                    }
                                }>
                                    <BlockText typed=typed area=area on_done=Callback::new(move |()| commit()) />
                                </Show>
                            }
                        }).collect_view()
                    }}
                    <Show when=move || editing.get() == Some(usize::MAX)>
                        <BlockText typed=typed area=area on_done=Callback::new(move |()| commit()) />
                    </Show>
                    <Show when=move || !readonly.get() && editing.get() != Some(usize::MAX)>
                        <button type="button" class="plain docadd" on:click=move |_| add()>
                            {move || if ranges.with(Vec::is_empty) { "+ Write more about it, in Markdown" } else { "+ Add a paragraph" }}
                        </button>
                    </Show>
                </div>
            </Show>
        </div>
    }
}

/// The text of the block being edited, or a grid of cells for a table
#[component]
fn BlockText(
    typed: RwSignal<String>,
    area: NodeRef<leptos::html::Textarea>,
    on_done: Callback<()>,
) -> impl IntoView {
    let cells = Memo::new(move |_| typed.with(|t| table(t)));
    crate::ui::focus_when_drawn(area);
    view! {
        <div class="docedit">
            {move || match cells.get() {
                Some(rows) => {
                    let width = rows.first().map_or(1, Vec::len);
                    let set = move |r: usize, c: usize, v: String| {
                        let mut rows = typed.with_untracked(|t| table(t)).unwrap_or_default();
                        if let Some(cell) = rows.get_mut(r).and_then(|row| row.get_mut(c)) {
                            *cell = v;
                        }
                        typed.set(table_text(&rows));
                    };
                    let grow = move |row: bool| {
                        let mut rows = typed.with_untracked(|t| table(t)).unwrap_or_default();
                        match row {
                            true => rows.push(vec![String::new(); width]),
                            false => rows.iter_mut().for_each(|r| r.push(String::new())),
                        }
                        typed.set(table_text(&rows));
                    };
                    view! {
                        <table class="docgrid">
                            {rows.into_iter().enumerate().map(|(r, row)| view! {
                                <tr>
                                    {row.into_iter().enumerate().map(|(c, cell)| view! {
                                        <td><input type="text" class:head=r == 0 value=cell on:change=move |ev| set(r, c, event_target_value(&ev)) /></td>
                                    }).collect_view()}
                                </tr>
                            }).collect_view()}
                        </table>
                        <div class="row">
                            <button type="button" class="plain" on:click=move |_| grow(true)>"+ Row"</button>
                            <button type="button" class="plain" on:click=move |_| grow(false)>"+ Column"</button>
                            <button type="button" class="primary" on:click=move |_| { let _ = on_done.try_run(()); }>"Done"</button>
                        </div>
                    }
                    .into_any()
                }
                None => view! {
                    <textarea
                        node_ref=area
                        class="docarea"
                        rows="3"
                        prop:value=move || typed.get()
                        on:input=move |ev| typed.set(event_target_value(&ev))
                        on:blur=move |_| { let _ = on_done.try_run(()); }
                        on:keydown=move |ev| {
                            // ctrl+enter, or escape, puts the block back; escape goes no further
                            if (ev.key() == "Enter" && ev.ctrl_key()) || ev.key() == "Escape" {
                                ev.prevent_default();
                                ev.stop_propagation();
                                { let _ = on_done.try_run(()); };
                            }
                        }
                    ></textarea>
                }
                .into_any(),
            }}
        </div>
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
    fn a_block_is_replaced_or_taken_out_keeping_a_blank_line_between() {
        let text = "One\n\nTwo\n\nThree";
        let ranges = blocks(text);
        assert_eq!(replace(text, ranges[1].clone(), "2"), "One\n\n2\n\nThree");
        assert_eq!(replace(text, ranges[1].clone(), ""), "One\n\nThree");
        assert_eq!(
            replace(text, text.len()..text.len(), "Four"),
            "One\n\nTwo\n\nThree\n\nFour"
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

    #[test]
    fn a_table_goes_to_cells_and_back() {
        let rows = table("| a | b |\n| --- | --- |\n| 1 | 2 \\| 3 |").unwrap();
        assert_eq!(rows, vec![vec!["a", "b"], vec!["1", "2 | 3"]]);
        assert_eq!(table(&table_text(&rows)).unwrap(), rows);
        assert!(table("not | a table").is_none());
    }
}
// }}}
