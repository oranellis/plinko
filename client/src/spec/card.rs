//! A selected requirement's details, opened in place in the middle column: its owner, its
//! document and its blocks, and whether it is satisfied.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::crud::Crud,
    requirements::{
        block::Block,
        spec::{Member, Rule, State},
        update::{RequirementPatch, SpecUpdate},
    },
};
use uuid::Uuid;

use crate::{
    spec::{blocks::BlockList, columns::Cols, markdown::DocumentEditor},
    ui::{Choice, Picker, use_sync},
};
// }}}

/// Whether you change a requirement
pub fn use_edits(c: Cols, id: Uuid) -> Memo<bool> {
    let sync = use_sync();
    Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
        let Some(me) = me else {
            return false;
        };
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let s = t.specs().get(&c.spec)?;
                Some(t.edits_member(s, Member::Requirement(id), &me))
            })
            .unwrap_or(false)
    })
}

fn patch(c: Cols, id: Uuid, f: impl FnOnce(&mut RequirementPatch)) {
    let mut patch = RequirementPatch {
        id,
        ..Default::default()
    };
    f(&mut patch);
    c.send(SpecUpdate::Requirement(Crud::Update(patch)));
}

// Details {{{
#[component]
pub fn Details(id: Uuid) -> impl IntoView {
    let c = expect_context::<Cols>();
    let sync = use_sync();
    let edits = use_edits(c, id);
    let read = move |f: &dyn Fn(&plinko::requirements::spec::Requirement) -> String| {
        c.data
            .with(|d| d.as_ref()?.requirements().get(&id).map(f))
            .unwrap_or_default()
    };
    let document = Memo::new(move |_| read(&|r| r.document().to_string()));
    let info = Memo::new(move |_| {
        c.data
            .with(|d| {
                d.as_ref()?
                    .requirements()
                    .get(&id)
                    .map(|r| r.info().to_vec())
            })
            .unwrap_or_default()
    });
    let owner = Memo::new(move |_| {
        c.data
            .with(|d| d.as_ref()?.requirements().get(&id)?.owner())
            .map(|o| o.to_string())
            .unwrap_or_default()
    });
    let people = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let s = t.specs().get(&c.spec)?;
                let mut found: Vec<Choice> = t
                    .users()
                    .iter()
                    .filter(|(id, _)| t.sees_spec(s, id))
                    .map(|(id, u)| Choice::new(id.to_string(), u.name(), ""))
                    .collect();
                found.sort_by(|a, b| a.label.cmp(&b.label));
                found.insert(0, Choice::new("", "Placeholder", "muted"));
                Some(found)
            })
            .unwrap_or_default()
    });
    let satisfied = move || {
        let s = c.satisfaction.with(|s| s.get(&id).copied())?;
        let state = c
            .data
            .with(|d| d.as_ref()?.requirements().get(&id).map(|r| r.state()))?;
        let rule = match s.rule {
            Rule::Own => "by itself",
            Rule::Below => "by what it links down to",
            Rule::Both => "by itself and what it links down to",
        };
        let (done, all) = s.below;
        let below = match all {
            0 => "it links down to nothing".to_string(),
            n => format!("{done} of the {n} below satisfied"),
        };
        let state = match state {
            State::Open => "Open",
            State::Completed => "Completed",
            State::Dropped => "Dropped",
        };
        let yes = if s.satisfied {
            "Satisfied"
        } else {
            "Not satisfied"
        };
        Some(format!("{state}. {yes} {rule}; {below}."))
    };
    view! {
        <div class="reqdetails" on:click=|ev| ev.stop_propagation() on:dblclick=|ev| ev.stop_propagation()>
            <p class="small">{satisfied}</p>
            <div class="reqfacts">
                <span class="small">"Owner"</span>
                <Show when=move || edits.get() fallback=move || view! {
                    <span>{move || people.with(|p| p.iter().find(|c| c.value == owner.get()).map(|c| c.label.clone())).unwrap_or_else(|| "Placeholder".to_string())}</span>
                }>
                    <Picker
                        value=owner
                        choices=people
                        on_change=Callback::new(move |v: String| patch(c, id, |p| p.owner = Some(v.parse().ok())))
                    />
                </Show>
            </div>
            <DocumentEditor
                value=document
                readonly=Signal::derive(move || !edits.get())
                on_change=Callback::new(move |text: String| patch(c, id, |p| p.document = Some(text)))
            />
            <BlockList
                spec=c.spec
                blocks=info
                editable=edits
                empty_text=""
                on_change=Callback::new(move |blocks: Vec<Block>| patch(c, id, |p| p.info = Some(blocks)))
            />
            <div class="row">
                <button type="button" class="plain" on:click=move |_| c.completing.set(Some(id))>"What shows it complete…"</button>
                <a class="plain" href=crate::nav::Route::Spec(c.spec, crate::nav::SpecTab::History, Some(id)).path()>"History"</a>
            </div>
        </div>
    }
}
// }}}
