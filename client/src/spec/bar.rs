//! The bar over a spec's page: where edits go and what the spec is compared with, on the left, and
//! the timeline, the history and the settings as icons on the right.

// modules {{{
use leptos::prelude::*;
use uuid::Uuid;

use crate::{
    icons::{Icon, IconKind},
    nav::SpecTab,
    spec::{SpecUi, columns::SPEC_KEYS},
    ui::{Choice, KeyBadge, Picker, use_sync},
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
    let targets = Memo::new(move |_| {
        let mut all = vec![Choice::new(
            String::new(),
            "Ad Hoc, at once".to_string(),
            "",
        )];
        all.extend(
            events
                .get()
                .into_iter()
                .filter(|(_, _, done)| !done)
                .map(|(id, name, _)| Choice::new(id.to_string(), format!("Kept on {name}"), "")),
        );
        all
    });
    let compared = Memo::new(move |_| {
        let mut all = vec![Choice::new(String::new(), "Nothing".to_string(), "")];
        all.extend(events.get().into_iter().map(|(id, name, done)| {
            let label = match done {
                true => format!("{name}, as it left the spec"),
                false => format!("{name}, as it will leave it"),
            };
            Choice::new(id.to_string(), label, "")
        }));
        all
    });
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
    let parse = |v: String| v.parse::<Uuid>().ok();
    // the events are chosen from with the timeline in view, which stays up after
    let timeline = Callback::new(move |()| ui.timeline.set(true));
    view! {
        <div class="edittarget" class:on=move || ui.target.get().is_some() title=about>
            <span class="targeticon" title="Where edits go"><Icon kind=IconKind::Pencil size=16 /></span>
            <Picker
                value=Signal::derive(move || ui.target.get().map(|t| t.to_string()).unwrap_or_default())
                choices=targets
                on_change=Callback::new(move |v| ui.target.set(parse(v)))
                on_open=timeline
            />
            <Show when=move || events.with(|e| !e.is_empty())>
                <span class="targeticon" title="Compare with"><Icon kind=IconKind::Eye size=16 /></span>
                <Picker
                    value=Signal::derive(move || ui.compare.get().map(|t| t.to_string()).unwrap_or_default())
                    choices=compared
                    on_change=Callback::new(move |v| ui.compare.set(parse(v)))
                    on_open=timeline
                />
            </Show>
            {move || warned.get().map(|w| view! { <span class="small warn">{w}</span> })}
        </div>
    }
}
// }}}
