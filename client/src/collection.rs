//! Picking workers by collection: a group, or everyone, and the tags each of them must have.

// modules {{{
use leptos::{html, prelude::*};
use plinko::{
    common::short_id::ShortId, multitenancy::tenant::Tenant, planner::items::task::Collection,
};
use uuid::Uuid;

use crate::{fuzzy::ranked, searchlist::SearchList, ui::use_sync};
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
    let everyone = RwSignal::new(start.as_ref().is_some_and(|c| c.everyone));
    let tags = RwSignal::new(start.map(|c| c.tags).unwrap_or_default());
    let tag_box = NodeRef::<html::Input>::new();
    let group_box = NodeRef::<html::Input>::new();
    let all_groups = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().map(|t| group_rows(t, plan)))
            .unwrap_or_default()
    });
    let groups =
        SearchList::new(move |typed| all_groups.with(|all| ranked(typed, all, |g| &g.name)));
    // the tags someone in the plan has, less those picked
    let all_tags = Memo::new(move |_| {
        sync.with_tenant_plan(plan, |t, p| {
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
    let offered = SearchList::new(move |typed| {
        let picked = tags.get();
        let open: Vec<(Uuid, String)> = all_tags.with(|all| {
            all.iter()
                .filter(|(id, _)| !picked.contains(id))
                .cloned()
                .collect()
        });
        ranked(typed, &open, |t| &t.1)
    });
    let chosen =
        Memo::new(move |_| Collection::new(group.get(), tags.get()).everyone(everyone.get()));
    let members = Memo::new(move |_| {
        let collection = chosen.get();
        sync.with_tenant_plan(plan, |t, p| {
            let found = t.collection_members(p, &collection);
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
        groups.reset();
        crate::ui::focus(tag_box);
    };
    let add_tag = move |id: Uuid| {
        tags.update(|t| t.push(id));
        offered.reset();
        crate::ui::focus(tag_box);
    };
    // tab goes between the two searches only, as the arrows move through their lists
    let to = crate::ui::focus::<html::Input>;
    let on_group_key = move |ev: web_sys::KeyboardEvent| match ev.key().as_str() {
        "Tab" => {
            ev.prevent_default();
            to(tag_box);
        }
        "Enter" if ev.ctrl_key() || ev.meta_key() => {
            ev.prevent_default();
            done();
        }
        _ => {
            groups.key(&ev, |row| pick_group(row.id));
        }
    };
    let on_tag_key = move |ev: web_sys::KeyboardEvent| match ev.key().as_str() {
        "Tab" => {
            ev.prevent_default();
            to(group_box);
        }
        // with nothing typed, enter takes the collection as it is
        "Enter"
            if ev.ctrl_key() || ev.meta_key() || offered.typed.with_untracked(String::is_empty) =>
        {
            ev.prevent_default();
            done();
        }
        // at the start of the text, the tag before the cursor goes, as in an address field
        "Backspace" if at_start(&ev) => {
            ev.prevent_default();
            tags.update(|t| {
                t.pop();
            });
        }
        _ => {
            offered.key(&ev, |(id, _)| add_tag(id));
        }
    };
    crate::ui::focus_when_drawn(group_box);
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
                        prop:value=move || groups.typed.get()
                        on:input=move |ev| groups.input(&ev)
                        on:keydown=on_group_key
                    />
                    <ul class="picklist" node_ref=groups.list>
                        {move || groups.shown.get().into_iter().enumerate().map(|(i, row)| {
                            let id = row.id;
                            let indent = if groups.typed.with(String::is_empty) { row.depth } else { 0 };
                            view! {
                                <li>
                                    <button
                                        type="button"
                                        tabindex="-1"
                                        class:at=move || groups.is_at(i)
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
                            prop:value=move || offered.typed.get()
                            on:input=move |ev| offered.input(&ev)
                            on:keydown=on_tag_key
                        />
                    </div>
                    <ul class="picklist" node_ref=offered.list>
                        {move || offered.shown.get().into_iter().enumerate().map(|(i, (id, name))| view! {
                            <li>
                                <button type="button" tabindex="-1" class:at=move || offered.is_at(i) && !offered.typed.with(String::is_empty) on:click=move |_| add_tag(id)>
                                    {name}
                                </button>
                            </li>
                        }).collect_view()}
                        <Show when=move || offered.shown.with(Vec::is_empty)>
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
                <div class="row collectwho">
                    <span class="small">"Who works it"</span>
                    <crate::ui::Segmented
                        value=Signal::derive(move || if everyone.get() { "all" } else { "one" }.to_string())
                        options=vec![("one", "One of them"), ("all", "Everyone who matches")]
                        on_change=Callback::new(move |v: String| everyone.set(v == "all"))
                    />
                    <span class="small">{move || match everyone.get() {
                        true => "each for the hours asked, as people join or leave the plan",
                        false => "whoever the schedule finds free",
                    }}</span>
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
