//! Completing a requirement: what shows it is done, and then the state.

// modules {{{
use leptos::prelude::*;
use plinko::requirements::{spec::State, update::SpecUpdate};
use uuid::Uuid;

use crate::spec::columns::Cols;
// }}}

// CompleteWindow {{{
#[component]
pub fn CompleteWindow(requirement: Uuid, on_close: Callback<()>) -> impl IntoView {
    let c = expect_context::<Cols>();
    let key = c
        .data
        .with_untracked(|d| {
            d.as_ref()?
                .requirements()
                .get(&requirement)
                .map(|r| r.key().to_string())
        })
        .unwrap_or_default();
    let complete = Callback::new(move |()| {
        c.send(SpecUpdate::State(requirement, State::Completed));
        on_close.run(());
    });
    view! {
        <crate::ui::Modal title=format!("Complete {key}") on_close=on_close>
            <crate::ui::ReturnDoes run=complete />
            <p>"Completing it takes effect at once, whatever is being edited."</p>
            <div class="choices">
                <button type="button" on:click=move |_| on_close.run(())>"Keep Open"</button>
                <button type="button" class="primary" on:click=move |_| complete.run(())>"Complete"</button>
            </div>
        </crate::ui::Modal>
    }
}
// }}}
