//! Picking workers by collection: a group, or everyone, and the tags each of them must have.

// modules {{{
use leptos::{html, prelude::*};
use plinko::{
    common::short_id::ShortId, multitenancy::tenant::Tenant, planner::items::task::Collection,
};
use uuid::Uuid;

use crate::{fuzzy, ui::use_sync};
// }}}

#[derive(Clone, Debug, PartialEq)]
struct GroupRow {
    /// `None` for everyone in the plan
    id: Option<Uuid>,
    name: String,
    depth: usize,
}

// rows {{{
/// Everyone, then the groups any of the plan's people are in, each under its parent
fn group_rows(t: &Tenant, plan: ShortId) -> Vec<GroupRow> {
    let mut rows = vec![GroupRow {
        id: None,
        name: "Everyone".to_string(),
        depth: 0,
    }];
    let Some(p) = t.plans().get(&plan) else {
        return rows;
    };
    let used = |g: Uuid| t.group_members(g).iter().any(|u| p.users().contains_key(u));
    let children = |parent: Option<Uuid>| {
        let mut found: Vec<(Uuid, String)> = t
            .user_groups()
            .iter()
            .filter(|(id, g)| g.parent() == parent && used(**id))
            .map(|(id, g)| (*id, g.name().to_string()))
            .collect();
        found.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        found
    };
    // a group nobody in the plan is in has no such subgroups either
    let mut pending: Vec<(Uuid, String, usize)> = children(None)
        .into_iter()
        .rev()
        .map(|(id, name)| (id, name, 1))
        .collect();
    while let Some((id, name, depth)) = pending.pop() {
        rows.push(GroupRow {
            id: Some(id),
            name,
            depth,
        });
        let below = children(Some(id)).into_iter().rev();
        pending.extend(below.map(|(id, name)| (id, name, depth + 1)));
    }
    rows
}

/// Best match first, or all of them in order with nothing typed
fn ranked<T: Clone>(typed: &str, all: &[T], name: impl Fn(&T) -> &str) -> Vec<T> {
    if typed.trim().is_empty() {
        return all.to_vec();
    }
    let mut scored: Vec<(i32, usize, T)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, item)| Some((fuzzy::score(typed, name(item))?, i, item.clone())))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, item)| item).collect()
}
// }}}

/// The cursor is at the start of the field's text, with nothing selected
fn at_start(ev: &web_sys::KeyboardEvent) -> bool {
    use wasm_bindgen::JsCast;
    let input = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok());
    input.is_some_and(|i| {
        i.selection_start().ok().flatten() == Some(0) && i.selection_end().ok().flatten() == Some(0)
    })
}

// CollectionWindow {{{
/// Picks a group, or everyone, and tags, showing who in the plan they come to as they change
#[component]
pub fn CollectionWindow(
    plan: ShortId,
    start: Option<Collection>,
    on_pick: Callback<Collection>,
    on_close: Callback<()>,
) -> impl IntoView {
    let sync = use_sync();
    let group = RwSignal::new(start.as_ref().and_then(|c| c.group));
    let tags = RwSignal::new(start.map(|c| c.tags).unwrap_or_default());
    let (group_text, tag_text) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (group_at, tag_at) = (RwSignal::new(0usize), RwSignal::new(0usize));
    let tag_box = NodeRef::<html::Input>::new();
    let group_box = NodeRef::<html::Input>::new();
    let all_groups = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().map(|t| group_rows(t, plan)))
            .unwrap_or_default()
    });
    let groups = Memo::new(move |_| {
        let typed = group_text.get();
        all_groups.with(|all| ranked(&typed, all, |g| &g.name))
    });
    // the tags someone in the plan has, less those picked
    let all_tags = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let p = t.plans().get(&plan)?;
                let held = |tag: &Uuid| {
                    p.users()
                        .keys()
                        .any(|u| t.users().get(u).is_some_and(|u| u.tags().contains(tag)))
                };
                let mut found: Vec<(Uuid, String)> = t
                    .tags()
                    .iter()
                    .filter(|(id, _)| held(id))
                    .map(|(id, tag)| (*id, tag.name().to_string()))
                    .collect();
                found.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
                Some(found)
            })
            .unwrap_or_default()
    });
    let offered = Memo::new(move |_| {
        let typed = tag_text.get();
        let picked = tags.get();
        let open: Vec<(Uuid, String)> = all_tags.with(|all| {
            all.iter()
                .filter(|(id, _)| !picked.contains(id))
                .cloned()
                .collect()
        });
        ranked(&typed, &open, |t| &t.1)
    });
    let chosen = Memo::new(move |_| Collection::new(group.get(), tags.get()));
    let members = Memo::new(move |_| {
        let collection = chosen.get();
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let found = t.collection_members(t.plans().get(&plan)?, &collection);
                let named = |id: Uuid| {
                    (
                        id,
                        t.users()
                            .get(&id)
                            .map_or("Someone", |u| u.name())
                            .to_string(),
                    )
                };
                Some(found.into_iter().map(named).collect::<Vec<_>>())
            })
            .unwrap_or_default()
    });
    let tag_name = move |id: Uuid| {
        sync.tenant
            .with(|t| Some(t.as_ref()?.tags().get(&id)?.name().to_string()))
            .unwrap_or_default()
    };
    let done = move || {
        if members.with(|m| !m.is_empty()) {
            on_pick.run(chosen.get_untracked());
        }
    };
    let pick_group = move |id: Option<Uuid>| {
        group.set(id);
        group_text.set(String::new());
        group_at.set(0);
        if let Some(input) = tag_box.get_untracked() {
            let _ = input.focus();
        }
    };
    let add_tag = move |id: Uuid| {
        tags.update(|t| t.push(id));
        tag_text.set(String::new());
        tag_at.set(0);
        if let Some(input) = tag_box.get_untracked() {
            let _ = input.focus();
        }
    };
    // arrows move through a list, which ends at its last row
    let step = |at: RwSignal<usize>, count: usize, by: isize| {
        at.update(|i| *i = i.saturating_add_signed(by).min(count.saturating_sub(1)));
    };
    // tab goes between the two searches only, as the arrows move through their lists
    let to = |input: NodeRef<html::Input>| {
        if let Some(input) = input.get_untracked() {
            let _ = input.focus();
        }
    };
    let on_group_key = move |ev: web_sys::KeyboardEvent| match ev.key().as_str() {
        "Tab" => {
            ev.prevent_default();
            to(tag_box);
        }
        "Enter" if ev.ctrl_key() || ev.meta_key() => {
            ev.prevent_default();
            done();
        }
        "Enter" => {
            ev.prevent_default();
            let row = groups.with(|g| g.get(group_at.get_untracked()).cloned());
            if let Some(row) = row {
                pick_group(row.id);
            }
        }
        "ArrowDown" | "ArrowUp" => {
            ev.prevent_default();
            let by = if ev.key() == "ArrowDown" { 1 } else { -1 };
            step(group_at, groups.with(Vec::len), by);
        }
        _ => {}
    };
    let on_tag_key = move |ev: web_sys::KeyboardEvent| match ev.key().as_str() {
        "Tab" => {
            ev.prevent_default();
            to(group_box);
        }
        // with nothing typed, enter takes the collection as it is
        "Enter" if ev.ctrl_key() || ev.meta_key() || tag_text.with_untracked(String::is_empty) => {
            ev.prevent_default();
            done();
        }
        "Enter" => {
            ev.prevent_default();
            let best = offered.with(|o| o.get(tag_at.get_untracked()).map(|(id, _)| *id));
            if let Some(id) = best {
                add_tag(id);
            }
        }
        // at the start of the text, the tag before the cursor goes, as in an address field
        "Backspace" if at_start(&ev) => {
            ev.prevent_default();
            tags.update(|t| {
                t.pop();
            });
        }
        "ArrowDown" | "ArrowUp" => {
            ev.prevent_default();
            let by = if ev.key() == "ArrowDown" { 1 } else { -1 };
            step(tag_at, offered.with(Vec::len), by);
        }
        _ => {}
    };
    request_animation_frame(move || {
        if let Some(input) = group_box.get_untracked() {
            let _ = input.focus();
        }
    });
    view! {
        <crate::ui::Modal title="Workers from a collection" on_close=on_close>
            <div class="collectwin">
                <section>
                    <h3>"Group"</h3>
                    <input
                        type="text"
                        class="search"
                        placeholder="Search groups…"
                        node_ref=group_box
                        prop:value=move || group_text.get()
                        on:input=move |ev| {
                            group_text.set(event_target_value(&ev));
                            group_at.set(0);
                        }
                        on:keydown=on_group_key
                    />
                    <ul class="picklist">
                        {move || groups.get().into_iter().enumerate().map(|(i, row)| {
                            let id = row.id;
                            let indent = if group_text.with(String::is_empty) { row.depth } else { 0 };
                            view! {
                                <li>
                                    <button
                                        type="button"
                                        tabindex="-1"
                                        class:at=move || group_at.get() == i
                                        class:on=move || group.get() == id
                                        style=format!("padding-left:{}px", 8 + indent * 16)
                                        on:click=move |_| pick_group(id)
                                    >{row.name}</button>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </section>
                <section>
                    <h3>"Tags they all have"</h3>
                    <div class="chips" on:click=move |_| to(tag_box)>
                        {move || tags.get().into_iter().map(|id| view! {
                            <button type="button" class="chip" tabindex="-1" title="Remove" on:click=move |_| tags.update(|t| t.retain(|x| *x != id))>
                                {tag_name(id)}<span aria-hidden="true">" ✕"</span>
                            </button>
                        }).collect_view()}
                        <input
                            type="text"
                            class="search"
                            placeholder=move || if tags.with(Vec::is_empty) { "Type to find a tag…" } else { "Another tag…" }
                            node_ref=tag_box
                            prop:value=move || tag_text.get()
                            on:input=move |ev| {
                                tag_text.set(event_target_value(&ev));
                                tag_at.set(0);
                            }
                            on:keydown=on_tag_key
                        />
                    </div>
                    <ul class="picklist">
                        {move || offered.get().into_iter().enumerate().map(|(i, (id, name))| view! {
                            <li>
                                <button type="button" tabindex="-1" class:at=move || tag_at.get() == i && !tag_text.with(String::is_empty) on:click=move |_| add_tag(id)>
                                    {name}
                                </button>
                            </li>
                        }).collect_view()}
                        <Show when=move || offered.with(Vec::is_empty)>
                            <li class="none">{move || if all_tags.with(Vec::is_empty) { "Nobody in the plan has a tag" } else { "No other tags match" }}</li>
                        </Show>
                    </ul>
                </section>
                <div class="matches" class:nobody=move || members.with(Vec::is_empty)>
                    <strong>{move || match members.with(Vec::len) {
                        0 => "Nobody in the plan matches".to_string(),
                        1 => "1 person matches".to_string(),
                        n => format!("{n} people match"),
                    }}</strong>
                    <div class="faces">
                        {move || members.get().into_iter().map(|(id, name)| view! {
                            <crate::person::FaceButton id=id name=name size=26 still=true />
                        }).collect_view()}
                    </div>
                </div>
                <p class="small keyhint">"↑ ↓ choose · Enter picks · Tab goes between the searches · Backspace at the start drops the tag before it · Ctrl+Enter, or Enter with no tag typed, uses it"</p>
                <div class="choicebar">
                    <button type="button" tabindex="-1" on:click=move |_| on_close.run(())>"Cancel"</button>
                    <button type="button" tabindex="-1" class="primary" disabled=move || members.with(Vec::is_empty) on:click=move |_| done()>"Use"</button>
                </div>
            </div>
        </crate::ui::Modal>
    }
}
// }}}
