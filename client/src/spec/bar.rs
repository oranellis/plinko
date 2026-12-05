//! The bar over a spec's page: where edits go and what the spec is compared with, on the left, and
//! the timeline, the history and the settings as icons on the right.

// modules {{{
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    icons::{Icon, IconKind},
    nav::SpecTab,
    spec::{
        SpecUi,
        columns::SPEC_KEYS,
        timeline::{AD_HOC, Choose, NOTHING},
    },
    ui::{KeyBadge, use_sync},
};
// }}}

// SpecBar {{{
#[component]
pub fn SpecBar(tab: Memo<SpecTab>) -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let board = move || tab.get() == SpecTab::Requirements;
    let icon = move |kind: IconKind,
                     label: &'static str,
                     key: &'static str,
                     on: Memo<bool>,
                     act: Callback<()>| {
        view! {
            <button type="button" class="iconbtn" class:active=move || on.get() title=label aria-label=label on:click=move |_| act.run(())>
                <Icon kind=kind size=22 />
                {move || board().then(|| view! { <KeyBadge key=key of=&SPEC_KEYS /> })}
            </button>
        }
    };
    let timeline_on = Memo::new(move |_| ui.timeline.get());
    let on_tab = move |of: SpecTab| Memo::new(move |_| tab.get() == of);
    view! {
        <div class="bar specbar">
            <Show when=board>
                <EditTarget />
            </Show>
            <div class="specicons">
                {icon(IconKind::Timeline, "Timeline", "t", timeline_on, Callback::new(move |()| { ui.toggle_timeline(); }))}
                {icon(IconKind::History, "History", "i", on_tab(SpecTab::History), Callback::new(move |()| { ui.toggle_tab(SpecTab::History); }))}
                {icon(IconKind::Settings, "Settings", ",", on_tab(SpecTab::Settings), Callback::new(move |()| { ui.toggle_tab(SpecTab::Settings); }))}
            </div>
        </div>
    }
}
// }}}

// EditTarget {{{
/// Where edits go, Ad Hoc or an upcoming event, and what the spec is compared with
#[component]
fn EditTarget() -> impl IntoView {
    let ui = expect_context::<SpecUi>();
    let sync = use_sync();
    let spec = ui.spec;
    let events = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let s = t.as_ref()?.specs().get(&spec)?;
                Some(
                    s.events()
                        .iter()
                        .map(|e| (e.id(), e.name().to_string(), e.completed().is_some()))
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default()
    });
    let name = move |id: Option<Uuid>| {
        let id = id?;
        events.with(|e| e.iter().find(|e| e.0 == id).map(|e| (e.1.clone(), e.2)))
    };
    let target_label = move || match name(ui.target.get()) {
        Some((name, _)) => format!("Kept on {name}"),
        None => AD_HOC.to_string(),
    };
    let compare_label = move || match name(ui.compare.get()) {
        Some((name, true)) => format!("{name}, as it left the spec"),
        Some((name, false)) => format!("{name}, as it will leave it"),
        None => NOTHING.to_string(),
    };
    // the targeted event's changes that others have met, and those that can no longer be made
    let warned = Memo::new(move |_| {
        let target = ui.target.get()?;
        sync.tenant.with(|t| {
            let s = t.as_ref()?.specs().get(&spec)?;
            let own: Vec<Uuid> = s.event(target)?.staged().iter().map(|c| c.id).collect();
            let ahead = s.projected(Some(target));
            let met = ahead.met.iter().filter(|(id, _)| own.contains(id)).count();
            let lost = ahead.lost.iter().filter(|id| own.contains(id)).count();
            let mut said = Vec::new();
            if met > 0 {
                said.push(format!("{met} of its changes met by later ones"));
            }
            if lost > 0 {
                said.push(format!("{lost} can no longer be made"));
            }
            (!said.is_empty()).then(|| format!("⚠ {}", said.join(", ")))
        })
    });
    let about = move || match (ui.target.get(), ui.compare.get()) {
        (_, Some(_)) => "Added green, changed blue, removed struck through",
        (Some(_), None) => "Shown as it will be once that event is completed",
        (None, None) => "Edits are made at once; target an event to keep them for its review",
    };
    // each is chosen on the timeline, which comes up for it
    let chooser = move |what: Choose, label: Box<dyn Fn() -> String + Send + Sync>| {
        view! {
            <button type="button" class="picker" class:choosing=move || ui.choosing.get() == Some(what) on:click=move |_| ui.choose(what)>
                <span>{move || label()}</span>
                <span class="chevron">"▾"</span>
            </button>
        }
    };
    view! {
        <div class="edittarget" class:on=move || ui.target.get().is_some() title=about>
            <span class="targeticon" title="Where edits go"><Icon kind=IconKind::Pencil size=16 /></span>
            {chooser(Choose::Target, Box::new(target_label))}
            <Show when=move || events.with(|e| !e.is_empty())>
                <span class="targeticon" title="Compare with"><Icon kind=IconKind::Eye size=16 /></span>
                {chooser(Choose::Compare, Box::new(compare_label))}
            </Show>
            {move || warned.get().map(|w| view! { <span class="small warn">{w}</span> })}
        </div>
    }
}
// }}}
