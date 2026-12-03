//! A requirement's blocks: its information, or what shows it complete. Each change sends the
//! whole list.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    requirements::block::{Block, BlockKind, Person, WebLink, Work},
};
use uuid::Uuid;

use crate::{
    spec::{markdown::DocumentEditor, work},
    ui::{Choice, Picker, use_sync},
};
// }}}

/// The kinds a block can be, by value and label
const KINDS: [(&str, &str); 4] = [
    ("people", "People"),
    ("links", "Links"),
    ("work", "Plan Work"),
    ("document", "Document"),
];

fn empty(kind: &str) -> BlockKind {
    match kind {
        "links" => BlockKind::Links(Vec::new()),
        "work" => BlockKind::Work(Vec::new()),
        "document" => BlockKind::Document(String::new()),
        _ => BlockKind::People(Vec::new()),
    }
}

// BlockList {{{
#[component]
pub fn BlockList(
    spec: ShortId,
    #[prop(into)] blocks: Signal<Vec<Block>>,
    on_change: Callback<Vec<Block>>,
    #[prop(into)] editable: Signal<bool>,
    /// What an empty list says
    empty_text: &'static str,
) -> impl IntoView {
    let adding = RwSignal::new(false);
    let change = move |id: Uuid, f: Box<dyn FnOnce(&mut Block)>| {
        let mut all = blocks.get_untracked();
        if let Some(block) = all.iter_mut().find(|b| b.id == id) {
            f(block);
        }
        on_change.run(all);
    };
    let add = move |kind: &str, label: &str| {
        adding.set(false);
        let mut all = blocks.get_untracked();
        all.push(Block {
            id: Uuid::new_v4(),
            name: label.to_string(),
            kind: empty(kind),
        });
        on_change.run(all);
    };
    let remove = move |id: Uuid| {
        let mut all = blocks.get_untracked();
        all.retain(|b| b.id != id);
        on_change.run(all);
    };
    view! {
        <div class="reqblocks">
            <Show when=move || blocks.with(Vec::is_empty)>
                <p class="small">{empty_text}</p>
            </Show>
            <For each=move || blocks.get() key=|b| crate::ui::hashed(b) children=move |block| {
                let id = block.id;
                let name = block.name.clone();
                view! {
                    <section class="reqblock">
                        <header>
                            <input
                                type="text"
                                class="blockname"
                                value=name
                                readonly=move || !editable.get()
                                on:change=move |ev| {
                                    let name = event_target_value(&ev);
                                    change(id, Box::new(move |b| b.name = name));
                                }
                            />
                            <Show when=move || editable.get()>
                                <button type="button" class="plain" title="Take the block out" on:click=move |_| remove(id)>"✕"</button>
                            </Show>
                        </header>
                        {match block.kind {
                            BlockKind::Links(links) => view! {
                                <LinksBlock links=links editable=editable on_change=Callback::new(move |l| change(id, Box::new(move |b| b.kind = BlockKind::Links(l)))) />
                            }.into_any(),
                            BlockKind::Document(text) => view! {
                                <DocumentEditor
                                    value=Signal::stored(text)
                                    readonly=Signal::derive(move || !editable.get())
                                    on_change=Callback::new(move |t| change(id, Box::new(move |b| b.kind = BlockKind::Document(t))))
                                />
                            }.into_any(),
                            BlockKind::People(people) => view! {
                                <PeopleBlock spec=spec people=people editable=editable on_change=Callback::new(move |p| change(id, Box::new(move |b| b.kind = BlockKind::People(p)))) />
                            }.into_any(),
                            BlockKind::Work(items) => view! {
                                <WorkBlock items=items editable=editable on_change=Callback::new(move |w| change(id, Box::new(move |b| b.kind = BlockKind::Work(w)))) />
                            }.into_any(),
                        }}
                    </section>
                }
            } />
            <Show when=move || editable.get()>
                <div class="addblock">
                    <button type="button" class="plain" on:click=move |_| adding.update(|a| *a = !*a)>"+ Add block"</button>
                    <Show when=move || adding.get()>
                        <ul class="blockmenu">
                            {KINDS.into_iter().map(|(kind, label)| view! {
                                <li><button type="button" on:click=move |_| add(kind, label)>{label}</button></li>
                            }).collect_view()}
                        </ul>
                    </Show>
                </div>
            </Show>
        </div>
    }
}
// }}}

// LinksBlock {{{
#[component]
pub fn LinksBlock(
    links: Vec<WebLink>,
    #[prop(into)] editable: Signal<bool>,
    on_change: Callback<Vec<WebLink>>,
) -> impl IntoView {
    let all = StoredValue::new(links.clone());
    let set = move |at: usize, label: Option<String>, url: Option<String>| {
        let mut links = all.get_value();
        if let Some(link) = links.get_mut(at) {
            if let Some(label) = label {
                link.label = label;
            }
            if let Some(url) = url {
                link.url = url;
            }
        }
        on_change.run(links);
    };
    let label = RwSignal::new(String::new());
    let url = RwSignal::new(String::new());
    let add = move || {
        let (l, u) = (
            label.get_untracked(),
            url.get_untracked().trim().to_string(),
        );
        if u.is_empty() {
            return;
        }
        let u = if u.contains("://") {
            u
        } else {
            format!("https://{u}")
        };
        let mut links = all.get_value();
        links.push(WebLink {
            label: if l.trim().is_empty() { u.clone() } else { l },
            url: u,
        });
        on_change.run(links);
    };
    view! {
        <ul class="blockrows">
            {links.into_iter().enumerate().map(|(at, link)| {
                let href = link.url.clone();
                view! {
                    <li>
                        <Show when=move || editable.get() fallback={
                            let (href, label) = (href.clone(), link.label.clone());
                            move || view! { <a href=href.clone() target="_blank" rel="noopener noreferrer">{label.clone()}</a> }
                        }>
                            <input type="text" value=link.label.clone() on:change=move |ev| set(at, Some(event_target_value(&ev)), None) />
                            <input type="url" value=link.url.clone() on:change=move |ev| set(at, None, Some(event_target_value(&ev))) />
                            <a href=href.clone() target="_blank" rel="noopener noreferrer" title="Open">"↗"</a>
                            <button type="button" class="plain" title="Take out" on:click=move |_| {
                                let mut links = all.get_value();
                                links.remove(at);
                                on_change.run(links);
                            }>"✕"</button>
                        </Show>
                    </li>
                }
            }).collect_view()}
            <Show when=move || editable.get()>
                <li>
                    <input type="text" placeholder="Label" prop:value=move || label.get() on:input=move |ev| label.set(event_target_value(&ev)) />
                    <input type="url" placeholder="https://…" prop:value=move || url.get() on:input=move |ev| url.set(event_target_value(&ev))
                        on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); add(); } />
                    <button type="button" on:click=move |_| add()>"Add"</button>
                </li>
            </Show>
        </ul>
    }
}
// }}}

// PeopleBlock {{{
#[component]
fn PeopleBlock(
    spec: ShortId,
    people: Vec<Person>,
    #[prop(into)] editable: Signal<bool>,
    on_change: Callback<Vec<Person>>,
) -> impl IntoView {
    let sync = use_sync();
    let all = StoredValue::new(people.clone());
    // everyone who sees the spec, and the placeholder
    let choices = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let s = t.specs().get(&spec)?;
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
    // the tenant's, then the spec's own
    let descriptors = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let mut found: Vec<String> = t.descriptors().iter().cloned().collect();
                if let Some(s) = t.specs().get(&spec) {
                    found.extend(
                        s.descriptors()
                            .iter()
                            .filter(|d| !t.descriptors().contains(*d))
                            .cloned(),
                    );
                }
                Some(found)
            })
            .unwrap_or_default()
    });
    let list = format!("descriptors-{}", Uuid::new_v4());
    let set = move |at: usize, who: Option<Option<Uuid>>, descriptor: Option<String>| {
        let mut people = all.get_value();
        match people.get_mut(at) {
            Some(person) => {
                if let Some(who) = who {
                    person.who = who;
                }
                if let Some(descriptor) = descriptor {
                    person.descriptor = descriptor.trim().to_string();
                }
            }
            None => people.push(Person {
                who: who.flatten(),
                descriptor: descriptor.unwrap_or_default(),
            }),
        }
        on_change.run(people);
    };
    let name = move |who: Option<Uuid>| {
        who.and_then(|id| {
            sync.tenant
                .with_untracked(|t| t.as_ref()?.users().get(&id).map(|u| u.name().to_string()))
        })
        .unwrap_or_else(|| "Placeholder".to_string())
    };
    let count = people.len();
    view! {
        <datalist id=list.clone()>
            {move || descriptors.get().into_iter().map(|d| view! { <option value=d></option> }).collect_view()}
        </datalist>
        <ul class="blockrows">
            {people.into_iter().enumerate().map(|(at, person)| {
                let list = list.clone();
                view! {
                    <li>
                        <Show when=move || editable.get() fallback={
                            let (who, descriptor) = (person.who, person.descriptor.clone());
                            move || view! {
                                <span>{name(who)}</span>
                                <span class="chip">{descriptor.clone()}</span>
                            }
                        }>
                            <Picker
                                value=Signal::stored(person.who.map(|w| w.to_string()).unwrap_or_default())
                                choices=choices
                                on_change=Callback::new(move |v: String| set(at, Some(v.parse().ok()), None))
                            />
                            <input type="text" list=list.clone() placeholder="What they are to it" value=person.descriptor.clone()
                                on:change=move |ev| set(at, None, Some(event_target_value(&ev))) />
                            <button type="button" class="plain" title="Take out" on:click=move |_| {
                                let mut people = all.get_value();
                                people.remove(at);
                                on_change.run(people);
                            }>"✕"</button>
                        </Show>
                    </li>
                }
            }).collect_view()}
            <Show when=move || editable.get()>
                <li>
                    <Picker
                        value=Signal::stored("-".to_string())
                        choices=choices
                        placeholder="+ Add someone"
                        on_change=Callback::new(move |v: String| set(count, Some(v.parse().ok()), None))
                    />
                </li>
            </Show>
        </ul>
    }
}
// }}}

// WorkBlock {{{
#[component]
fn WorkBlock(
    items: Vec<Work>,
    #[prop(into)] editable: Signal<bool>,
    on_change: Callback<Vec<Work>>,
) -> impl IntoView {
    let sync = use_sync();
    let all = StoredValue::new(items.clone());
    let choices = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().map(work::choices))
            .unwrap_or_default()
    });
    let remove = Callback::new(move |at: usize| {
        let mut items = all.get_value();
        items.remove(at);
        on_change.run(items);
    });
    view! {
        <WorkList items=items remove=Signal::derive(move || editable.get().then_some(remove)) />
        <Show when=move || editable.get()>
            <Picker
                value=Signal::stored(String::new())
                choices=choices
                placeholder="+ Add an item of a plan"
                on_change=Callback::new(move |v: String| {
                    if let Some(w) = work::parse(&v) {
                        let mut items = all.get_value();
                        if !items.contains(&w) {
                            items.push(w);
                            on_change.run(items);
                        }
                    }
                })
            />
        </Show>
    }
}

/// Items of work with how each stands; those in plans you do not see show without one
#[component]
pub fn WorkList(
    items: Vec<Work>,
    /// Takes the item at a place out, while it can be
    #[prop(optional, into)]
    remove: Signal<Option<Callback<usize>>>,
) -> impl IntoView {
    let sync = use_sync();
    let states = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                Some(
                    items
                        .iter()
                        .map(|w| work::state(t, *w))
                        .enumerate()
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default()
    });
    view! {
        <ul class="worklist">
            <For each=move || states.get() key=|s| s.clone() children=move |(at, s)| {
                let href = crate::nav::Route::Plan(crate::nav::Viewed::One(s.work.plan), crate::nav::PlanTab::Gantt, Some(s.work.node)).path();
                let seen = s.status.is_some();
                view! {
                    <li class:done=s.done>
                        <span class="workdot"></span>
                        {match seen {
                            true => view! { <a href=href>{s.name.clone()}</a> }.into_any(),
                            false => view! { <span class="muted">{s.name.clone()}</span> }.into_any(),
                        }}
                        <span class="small">{s.plan.clone()}</span>
                        <span class="workstatus">{s.status.clone().unwrap_or_default()}</span>
                        {move || remove.get().map(|remove| view! {
                            <button type="button" class="plain" title="Take out" on:click=move |_| remove.run(at)>"✕"</button>
                        })}
                    </li>
                }
            } />
        </ul>
    }
}
// }}}
