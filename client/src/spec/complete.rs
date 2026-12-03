//! What shows a requirement complete, which changes at once, outside of any edit target, and
//! completing it, dropping it or opening it again.

// modules {{{
use leptos::prelude::*;
use plinko::requirements::{
    block::{self, Block},
    spec::State,
    update::SpecUpdate,
};
use uuid::Uuid;

use crate::spec::{
    blocks::{BlockList, WorkList},
    card::use_edits,
    columns::Cols,
};
// }}}

// CompleteWindow {{{
#[component]
pub fn CompleteWindow(requirement: Uuid, on_close: Callback<()>) -> impl IntoView {
    let c = expect_context::<Cols>();
    let edits = use_edits(c, requirement);
    let found = move |f: &dyn Fn(&plinko::requirements::spec::Requirement) -> Vec<Block>| {
        c.data
            .with(|d| d.as_ref()?.requirements().get(&requirement).map(f))
            .unwrap_or_default()
    };
    let evidence = Memo::new(move |_| found(&|r| r.evidence().to_vec()));
    let info = Memo::new(move |_| found(&|r| r.info().to_vec()));
    let planned = Memo::new(move |_| info.with(|i| block::work(i).collect::<Vec<_>>()));
    let state = Memo::new(move |_| {
        c.data
            .with(|d| {
                d.as_ref()?
                    .requirements()
                    .get(&requirement)
                    .map(|r| r.state())
            })
            .unwrap_or_default()
    });
    let title = c
        .data
        .with_untracked(|d| {
            let r = d.as_ref()?.requirements().get(&requirement)?;
            Some(format!("{} {}", r.key(), r.statement()))
        })
        .unwrap_or_default();
    let set = move |to: State| {
        c.send(SpecUpdate::State(requirement, to));
        on_close.run(());
    };
    view! {
        <crate::ui::Modal title=title on_close=on_close wide=true>
            <div class="completewindow">
                <p class="small">
                    "What is here changes at once, whatever is being edited, as completing a "
                    "requirement is not the same as satisfying it."
                </p>
                <Show when=move || planned.with(|p| !p.is_empty())>
                    <h3>"Planned Work"</h3>
                    {move || view! { <WorkList items=planned.get() /> }}
                </Show>
                <h3>"What Shows It Complete"</h3>
                <BlockList
                    spec=c.spec
                    blocks=evidence
                    editable=edits
                    empty_text="Nothing yet: add the people who signed it off, the work that did it, links to results, or notes."
                    on_change=Callback::new(move |blocks: Vec<Block>| c.send(SpecUpdate::Evidence(requirement, blocks)))
                />
                <div class="choices">
                    <button type="button" on:click=move |_| on_close.run(())>"Close"</button>
                    <Show when=move || edits.get()>
                        <Show when=move || state.get() != State::Dropped>
                            <button type="button" on:click=move |_| set(State::Dropped)>"Drop"</button>
                        </Show>
                        <Show when=move || state.get() != State::Open>
                            <button type="button" on:click=move |_| set(State::Open)>"Open Again"</button>
                        </Show>
                        <Show when=move || state.get() != State::Completed>
                            <button type="button" class="primary" on:click=move |_| set(State::Completed)>"Complete"</button>
                        </Show>
                    </Show>
                </div>
            </div>
        </crate::ui::Modal>
    }
}
// }}}
