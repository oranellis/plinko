//! A requirement's document, in Markdown: shown rendered, and edited.

// modules {{{
use leptos::prelude::*;
// }}}

// Rendered {{{
/// The document as text, a paragraph to each block
#[component]
pub fn Rendered(#[prop(into)] text: Signal<String>) -> impl IntoView {
    view! {
        <div class="markdown">
            {move || text.get().split("\n\n").map(|p| view! { <p>{p.to_string()}</p> }).collect_view()}
        </div>
    }
}
// }}}

// DocumentEditor {{{
#[component]
pub fn DocumentEditor(
    #[prop(into)] value: Signal<String>,
    on_change: Callback<String>,
) -> impl IntoView {
    view! {
        <textarea
            class="document"
            rows="4"
            placeholder="More about it, in Markdown (optional)"
            prop:value=move || value.get()
            on:input=move |ev| on_change.run(event_target_value(&ev))
        ></textarea>
    }
}
// }}}
