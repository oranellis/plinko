//! A selected requirement's details, opened in place in the middle column.

// modules {{{
use leptos::prelude::*;
use plinko::requirements::spec::Member;
use uuid::Uuid;

use crate::spec::columns::Cols;
// }}}

// Details {{{
#[component]
pub fn Details(id: Uuid) -> impl IntoView {
    let c = expect_context::<Cols>();
    let sync = crate::ui::use_sync();
    let document = Memo::new(move |_| {
        c.data
            .with(|d| {
                d.as_ref()?
                    .requirements()
                    .get(&id)
                    .map(|r| r.document().to_string())
            })
            .unwrap_or_default()
    });
    let owner = Memo::new(move |_| {
        let owner = c
            .data
            .with(|d| d.as_ref()?.requirements().get(&id)?.owner())?;
        sync.tenant.with(|t| {
            t.as_ref()?
                .users()
                .get(&owner)
                .map(|u| u.name().to_string())
        })
    });
    let links = Memo::new(move |_| {
        c.data
            .with(|d| {
                let d = d.as_ref()?;
                let name = |m: Member| match m {
                    Member::Requirement(r) => d.requirements().get(&r).map(|r| r.key().to_string()),
                    Member::Group(g) => d.groups().get(&g).map(|g| format!("{} (group)", g.name())),
                };
                let up: Vec<String> = d
                    .parents_of(Member::Requirement(id))
                    .into_iter()
                    .filter_map(|p| name(Member::Requirement(p)))
                    .collect();
                let down: Vec<String> = d
                    .requirements()
                    .get(&id)?
                    .links()
                    .iter()
                    .filter_map(|m| name(*m))
                    .collect();
                Some((up, down))
            })
            .unwrap_or_default()
    });
    view! {
        <div class="reqdetails" on:click=|ev| ev.stop_propagation()>
            <Show when=move || document.with(|d| !d.is_empty())>
                <crate::spec::markdown::Rendered text=document />
            </Show>
            <dl class="reqfacts">
                <dt>"Owner"</dt>
                <dd>{move || owner.get().unwrap_or_else(|| "Nobody yet".to_string())}</dd>
                <dt>"Parents"</dt>
                <dd>{move || links.with(|l| if l.0.is_empty() { "None".to_string() } else { l.0.join(", ") })}</dd>
                <dt>"Children"</dt>
                <dd>{move || links.with(|l| if l.1.is_empty() { "None".to_string() } else { l.1.join(", ") })}</dd>
            </dl>
        </div>
    }
}
// }}}
