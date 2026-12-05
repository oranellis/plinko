//! A selected requirement's card, opened in place in the middle column: its owner, how it stands,
//! and a row of buttons for its history, what shows it complete, its data and its document. Its
//! pencil starts editing it, and the tick that takes the pencil's place saves what was changed.

// modules {{{
use leptos::prelude::*;
use plinko::requirements::{
    block::Block,
    spec::{Member, Rule, State},
};
use uuid::Uuid;

use crate::{
    icons::{Icon, IconKind},
    nav::{Route, SpecTab, navigate},
    spec::{
        blocks::BlockList,
        columns::{Cols, Making, SPEC_KEYS},
        markdown::DocumentEditor,
        rows::Stop,
    },
    ui::{KeyBadge, Modal, use_sync},
};
// }}}

/// Whether you change a requirement
pub fn use_edits(c: Cols, id: Uuid) -> Memo<bool> {
    use_edits_member(c, Member::Requirement(id))
}

/// Whether you change a requirement or a group
pub fn use_edits_member(c: Cols, member: Member) -> Memo<bool> {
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
                Some(t.edits_member(s, member, &me))
            })
            .unwrap_or(false)
    })
}

/// A window the card opens
#[derive(Clone, Copy, PartialEq, Eq)]
enum Window {
    Document,
    Data,
}

/// How a requirement stands, for the card
#[derive(Clone, PartialEq, Default)]
struct Standing {
    key: String,
    state: State,
    satisfied: bool,
    rule: &'static str,
    below: (usize, usize),
    parents: usize,
    baseline: Option<&'static str>,
}

// Details {{{
#[component]
pub fn Details(id: Uuid) -> impl IntoView {
    let c = expect_context::<Cols>();
    let sync = use_sync();
    let edits = use_edits(c, id);
    let editing = Memo::new(move |_| c.making.get() == Some(Making::Requirement(id)));
    let window = RwSignal::new(None::<Window>);
    let choosing_owner = RwSignal::new(false);
    let saved = move |f: &dyn Fn(&plinko::requirements::spec::Requirement) -> Option<String>| {
        c.data
            .with(|d| d.as_ref()?.requirements().get(&id).and_then(f))
    };
    // while editing, what is shown is the draft
    let document = Memo::new(move |_| match editing.get() {
        true => c.text.with(|t| t.document.clone()),
        false => saved(&|r| Some(r.document().to_string())).unwrap_or_default(),
    });
    let info = Memo::new(move |_| match editing.get() {
        true => c.text.with(|t| t.info.clone()),
        false => c
            .data
            .with(|d| {
                d.as_ref()?
                    .requirements()
                    .get(&id)
                    .map(|r| r.info().to_vec())
            })
            .unwrap_or_default(),
    });
    let owner = Memo::new(move |_| match editing.get() {
        true => c.text.with(|t| t.owner),
        false => c
            .data
            .with(|d| d.as_ref()?.requirements().get(&id)?.owner()),
    });
    let people = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let s = t.specs().get(&c.spec)?;
                let mut found: Vec<(Uuid, String)> = t
                    .users()
                    .iter()
                    .filter(|(id, _)| t.sees_spec(s, id))
                    .map(|(id, u)| (*id, u.name().to_string()))
                    .collect();
                found.sort_by(|a, b| a.1.cmp(&b.1));
                Some(found)
            })
            .unwrap_or_default()
    });
    let owner_name = move || {
        let owner = owner.get()?;
        Some(
            people
                .with(|p| p.iter().find(|p| p.0 == owner).map(|p| p.1.clone()))
                .unwrap_or_else(|| "Someone who no longer sees the spec".to_string()),
        )
    };
    let standing = Memo::new(move |_| {
        let s = c.satisfaction.with(|s| s.get(&id).copied());
        c.data
            .with(|d| {
                let d = d.as_ref()?;
                let r = d.requirements().get(&id)?;
                let baseline = d.baselined(id).map(|base| {
                    let changed =
                        base.statement() != r.statement() || base.document() != r.document();
                    match (changed, d.locks_member(Member::Requirement(id))) {
                        (true, _) => "Changed since",
                        (false, true) => "Locked",
                        (false, false) => "Kept",
                    }
                });
                Some(Standing {
                    key: r.key().to_string(),
                    state: r.state(),
                    satisfied: s.is_some_and(|s| s.satisfied),
                    rule: match s.map(|s| s.rule) {
                        Some(Rule::Below) => "by what it links down to",
                        Some(Rule::Both) => "by itself and what is below",
                        _ => "by itself",
                    },
                    below: s.map(|s| s.below).unwrap_or_default(),
                    parents: d.parents_of(Member::Requirement(id)).len(),
                    baseline,
                })
            })
            .unwrap_or_default()
    });
    let preview = move || {
        document.with(|d| {
            d.lines()
                .map(|l| l.trim_start_matches(['#', ' ', '-', '*', '>']))
                .find(|l| !l.trim().is_empty())
                // shown as plain text, without the marks of emphasis
                .map(|l| l.replace(['*', '`'], ""))
        })
    };
    let start = move || {
        c.highlight.set(Some(Stop::Requirement(id)));
        c.selected.set(Some(Member::Requirement(id)));
        c.edit();
    };
    let save = move || c.save(false);
    let cancel = move || {
        c.asking.set(true);
        c.leave();
    };
    let button = |kind: IconKind, label: &'static str, on: Box<dyn Fn() + Send + Sync>| {
        view! {
            <button type="button" class="ctx" title=label aria-label=label on:click=move |_| on()>
                <Icon kind=kind size=20 />
            </button>
        }
    };
    let key = move || standing.with(|s| s.key.clone());
    view! {
        <div class="reqcard" class:editing=editing on:click=|ev| ev.stop_propagation()>
            <div class="cardmain">
                <div class="cardowner">
                    <button
                        type="button"
                        class="ownerbtn"
                        class:open=move || choosing_owner.get()
                        disabled=move || !editing.get()
                        title=move || match owner_name() {
                            Some(name) => format!("Owned by {name}"),
                            None => "No owner yet".to_string(),
                        }
                        on:click=move |_| choosing_owner.update(|o| *o = !*o)
                    >
                        {move || match owner.get() {
                            Some(who) => view! { <crate::person::Face id=who name=Signal::derive(move || owner_name().unwrap_or_default()) size=34 /> }.into_any(),
                            None => view! { <span class="noowner"><Icon kind=IconKind::Placeholder size=30 /></span> }.into_any(),
                        }}
                    </button>
                    <span class="small ownername">{move || owner_name().unwrap_or_else(|| "No owner".to_string())}</span>
                    <Show when=move || choosing_owner.get() && editing.get()>
                        <ul class="ownermenu" role="listbox">
                            <li>
                                <button type="button" class="plain" on:click=move |_| { c.text.update(|t| t.owner = None); choosing_owner.set(false); }>
                                    <Icon kind=IconKind::Placeholder size=22 />
                                    "No owner"
                                </button>
                            </li>
                            {move || people.get().into_iter().map(|(who, name)| {
                                let label = name.clone();
                                view! {
                                    <li class:on=move || owner.get() == Some(who)>
                                        <button type="button" class="plain" on:click=move |_| { c.text.update(|t| t.owner = Some(who)); choosing_owner.set(false); }>
                                            <crate::person::Face id=who name=label.clone() size=22 />
                                            {name}
                                        </button>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    </Show>
                </div>
                <dl class="cardfacts">
                    <div>
                        <dt>"State"</dt>
                        <dd class=move || match standing.with(|s| s.state) {
                            State::Open => "",
                            State::Completed => "ok",
                            State::Dropped => "muted",
                        }>{move || match standing.with(|s| s.state) {
                            State::Open => "Open",
                            State::Completed => "Completed",
                            State::Dropped => "Dropped",
                        }}</dd>
                    </div>
                    <div title=move || format!("Satisfied {}", standing.with(|s| s.rule))>
                        <dt>"Satisfied"</dt>
                        <dd class:ok=move || standing.with(|s| s.satisfied)>
                            {move || if standing.with(|s| s.satisfied) { "Yes" } else { "Not yet" }}
                            <span class="small">{move || format!(" {}", standing.with(|s| s.rule))}</span>
                        </dd>
                    </div>
                    <div title="Parents above; and the children satisfied, of all it links down to">
                        <dt>"Links"</dt>
                        <dd>{move || standing.with(|s| format!("↑{}  ↓{} of {}", s.parents, s.below.0, s.below.1))}</dd>
                    </div>
                    <div>
                        <dt>"Baseline"</dt>
                        <dd>{move || standing.with(|s| match s.baseline {
                            Some(how) => format!("❄ {how}"),
                            None => "None".to_string(),
                        })}</dd>
                    </div>
                </dl>
            </div>
            <button type="button" class="plain cardpreview" title="Its document" on:click=move |_| window.set(Some(Window::Document))>
                {move || preview().unwrap_or_else(|| "No document".to_string())}
            </button>
            <div class="cardbtns">
                <Show when=move || editing.get()>
                    <span class="small cardhint">"Enter saves; escape leaves"</span>
                </Show>
                {button(IconKind::History, "Its history", Box::new(move || navigate(Route::Spec(c.spec, SpecTab::History, Some(id)))))}
                {button(IconKind::Complete, "What shows it complete", Box::new(move || c.completing.set(Some(id))))}
                <button type="button" class="ctx" title="Its data" aria-label="Its data" on:click=move |_| window.set(Some(Window::Data))>
                    <Icon kind=IconKind::Data size=20 />
                    <Show when=move || info.with(|i| !i.is_empty())>
                        <span class="ctxcount">{move || info.with(Vec::len)}</span>
                    </Show>
                </button>
                {button(IconKind::Document, "Its document", Box::new(move || window.set(Some(Window::Document))))}
                <Show when=move || edits.get()>
                    <Show when=move || editing.get() fallback=move || view! {
                        <button type="button" class="ctx" title="Edit it" aria-label="Edit it" on:click=move |_| start()>
                            <Icon kind=IconKind::Pencil size=20 />
                            <KeyBadge key="e" of=&SPEC_KEYS />
                        </button>
                    }>
                        <button type="button" class="ctx" title="Leave it as it was" aria-label="Cancel" on:click=move |_| cancel()>
                            <Icon kind=IconKind::Close size=18 />
                        </button>
                        <button type="button" class="ctx save" title="Save" aria-label="Save" on:click=move |_| save()>
                            <Icon kind=IconKind::Tick size=22 />
                        </button>
                    </Show>
                </Show>
            </div>
            {move || window.get().map(|w| {
                let close = Callback::new(move |()| window.set(None));
                match w {
                    Window::Document => view! {
                        <Modal title=Signal::derive(move || format!("{} Document", key())) on_close=close wide=true>
                            <div class="docwin">
                                <DocumentEditor
                                    value=document
                                    readonly=Signal::derive(move || !editing.get())
                                    on_change=Callback::new(move |text: String| c.text.update(|t| t.document = text))
                                />
                                <p class="small">{move || match (editing.get(), edits.get()) {
                                    (true, _) => "Saved with the requirement, by its tick",
                                    (false, true) => "Edit the requirement to change it",
                                    (false, false) => "Shown only: you do not edit this requirement",
                                }}</p>
                            </div>
                        </Modal>
                    }.into_any(),
                    Window::Data => view! {
                        <Modal title=Signal::derive(move || format!("{} Data", key())) on_close=close wide=true>
                            <div class="datawin">
                                <BlockList
                                    spec=c.spec
                                    blocks=info
                                    editable=editing
                                    empty_text="No data yet"
                                    on_change=Callback::new(move |blocks: Vec<Block>| c.text.update(|t| t.info = blocks))
                                />
                                <p class="small">{move || match (editing.get(), edits.get()) {
                                    (true, _) => "Saved with the requirement, by its tick",
                                    (false, true) => "Edit the requirement to change it",
                                    (false, false) => "Shown only: you do not edit this requirement",
                                }}</p>
                            </div>
                        </Modal>
                    }.into_any(),
                }
            })}
        </div>
    }
}
// }}}

// GroupCard {{{
/// A selected group's card, under its head: its name, how it is satisfied and its editors, all
/// shown only until its pencil starts editing it, and saved by the tick that takes its place
#[component]
pub fn GroupCard(id: Uuid) -> impl IntoView {
    use crate::spec::settings::{BinEditor, GROUP_RULES, rule_of, rule_value};
    use plinko::requirements::spec::Overrides;
    use plinko::requirements::update::Scope;
    let c = expect_context::<Cols>();
    let member = Member::Group(id);
    let edits = use_edits_member(c, member);
    let editing = Memo::new(move |_| c.making.get() == Some(Making::Group(id)));
    let rules = Memo::new(move |_| match editing.get() {
        true => c.text.with(|t| t.rules),
        false => c
            .data
            .with(|d| d.as_ref()?.groups().get(&id).map(|g| g.rules()))
            .unwrap_or_default(),
    });
    let level_rule = Memo::new(move |_| {
        c.data
            .with(|d| {
                let d = d.as_ref()?;
                let level = d.level(d.groups().get(&id)?.place().level)?;
                Some(level.rules().satisfaction)
            })
            .unwrap_or(Rule::Own)
    });
    let said = |rule: Rule| match rule {
        Rule::Own => "by itself",
        Rule::Below => "by what it links down to",
        Rule::Both => "by itself and what is below",
    };
    let name = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if editing.get()
            && let Some(input) = name.get()
        {
            let _ = input.focus();
            input.select();
        }
    });
    let start = move || {
        c.highlight.set(Some(Stop::Group(id)));
        c.selected.set(Some(member));
        c.edit();
    };
    let save = move || c.save(false);
    let cancel = move || {
        c.asking.set(true);
        c.leave();
    };
    view! {
        <div class="reqcard groupcard" class:editing=editing on:click=|ev| ev.stop_propagation()>
            <Show when=move || editing.get()>
                <input
                    type="text"
                    class="groupnameedit"
                    node_ref=name
                    placeholder="The group's name"
                    prop:value=move || c.text.with(|t| t.statement.clone())
                    on:input=move |ev| {
                        let value = event_target_value(&ev);
                        c.text.update(|t| t.statement = value);
                    }
                    on:keydown=move |ev| if ev.key() == "Enter" {
                        ev.prevent_default();
                        save();
                    }
                />
            </Show>
            <dl class="cardfacts">
                <div>
                    <dt>"Satisfied"</dt>
                    <dd>
                        <Show when=move || editing.get() fallback=move || view! {
                            {move || match rules.get().satisfaction {
                                Some(rule) => format!("Its own: {}", said(rule)),
                                None => format!("As its level: {}", said(level_rule.get())),
                            }}
                        }>
                            <crate::ui::Segmented
                                value=Signal::derive(move || rules.get().satisfaction.map_or("level", rule_value).to_string())
                                options=GROUP_RULES.to_vec()
                                on_change=Callback::new(move |v: String| {
                                    let satisfaction = (v != "level").then(|| rule_of(&v));
                                    c.text.update(|t| t.rules = Overrides { satisfaction, ..t.rules });
                                })
                            />
                        </Show>
                    </dd>
                </div>
            </dl>
            <BinEditor spec=c.spec scope=Scope::Group(id) editors=true greyed=Signal::derive(move || !editing.get()) label="Editors of the group" />
            <div class="cardbtns">
                <Show when=move || editing.get()>
                    <span class="small cardhint">"Editors change at once; the tick saves the rest"</span>
                </Show>
                <Show when=move || edits.get()>
                    <Show when=move || editing.get() fallback=move || view! {
                        <button type="button" class="ctx" title="Edit it" aria-label="Edit it" on:click=move |_| start()>
                            <Icon kind=IconKind::Pencil size=20 />
                            <KeyBadge key="e" of=&SPEC_KEYS />
                        </button>
                    }>
                        <button type="button" class="ctx" title="Leave it as it was" aria-label="Cancel" on:click=move |_| cancel()>
                            <Icon kind=IconKind::Close size=18 />
                        </button>
                        <button type="button" class="ctx save" title="Save" aria-label="Save" on:click=move |_| save()>
                            <Icon kind=IconKind::Tick size=22 />
                        </button>
                    </Show>
                </Show>
            </div>
        </div>
    }
}
// }}}
