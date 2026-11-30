//! An item's description and data blocks (at most one of each kind), saved as each box is left.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    planner::items::dependency::PlanNode,
    planner::resources::data_block::{
        BlockContent, Budget, DataBlock, DataBlockPatch, Link, NewDataBlock, TodoItem,
    },
    planner::{plan::Plan, plan_update::PlanUpdate},
};
use std::collections::BTreeSet;
use uuid::Uuid;

use crate::{
    icons::IconKind,
    model::node_name,
    ui::{IconButton, Modal, use_sync},
};
// }}}

// constants {{{
/// (kind, label), in the order they are listed
const KINDS: [(&str, &str); 3] = [
    ("todo", "To-do list"),
    ("links", "Links"),
    ("budget", "Budget"),
];
// }}}

// helpers {{{
fn kind_of(content: &BlockContent) -> &'static str {
    match content {
        BlockContent::TodoList(_) => "todo",
        BlockContent::Links(_) => "links",
        BlockContent::Budget(_) => "budget",
    }
}

fn empty(kind: &str) -> BlockContent {
    match kind {
        "links" => BlockContent::Links(Vec::new()),
        "budget" => BlockContent::Budget(Budget {
            planned: 0,
            actual: 0,
            currency: "USD".to_string(),
        }),
        _ => BlockContent::TodoList(Vec::new()),
    }
}
// }}}

// data_of {{{
fn data_of(plan: &Plan, node: PlanNode) -> Option<(String, Vec<DataBlock>)> {
    let (description, blocks) = match node {
        PlanNode::Task(id) => {
            let t = plan.tasks().get(&id)?;
            (t.description(), t.data().blocks())
        }
        PlanNode::Milestone(id) => {
            let m = plan.milestones().get(&id)?;
            (m.description(), m.data().blocks())
        }
        PlanNode::TaskGroup(id) => {
            let g = plan.task_groups().get(&id)?;
            (g.description(), g.data().blocks())
        }
        PlanNode::PlanBuffer(_) | PlanNode::PlanDelay(_) => return None,
    };
    let mut blocks: Vec<DataBlock> = blocks.values().cloned().collect();
    blocks.sort_by_key(|b| {
        (
            KINDS.iter().position(|k| k.0 == kind_of(b.content())),
            *b.id(),
        )
    });
    Some((description.unwrap_or_default().to_string(), blocks))
}
// }}}

// blocks_said {{{
/// The labels of the block kinds an item holds
pub fn blocks_said(plan: &Plan, node: PlanNode) -> Vec<&'static str> {
    let blocks = data_of(plan, node)
        .map(|(_, blocks)| blocks)
        .unwrap_or_default();
    let held = |kind: &str| blocks.iter().any(|b| kind_of(b.content()) == kind);
    KINDS.iter().filter(|k| held(k.0)).map(|k| k.1).collect()
}
// }}}

// DataWindow {{{
#[component]
pub fn DataWindow(plan: ShortId, node: PlanNode, on_close: Callback<()>) -> impl IntoView {
    let sync = use_sync();
    let state = Memo::new(move |_| sync.with_plan(plan, |p| data_of(p, node)));
    let title = Signal::derive(move || {
        let name = sync.with_plan(plan, |p| Some(node_name(p, node)));
        format!("Data of {}", name.unwrap_or_default())
    });
    let adding = RwSignal::new(false);
    let missing = move || {
        let held: Vec<&str> = state
            .with(|s| {
                s.as_ref()
                    .map(|(_, b)| b.iter().map(|b| kind_of(b.content())).collect())
            })
            .unwrap_or_default();
        KINDS
            .into_iter()
            .filter(|k| !held.contains(&k.0))
            .collect::<Vec<_>>()
    };
    let add = move |kind: &'static str, label: &'static str| {
        adding.set(false);
        let new = NewDataBlock {
            id: Uuid::nil(),
            title: label.to_string(),
            content: empty(kind),
        };
        sync.plan(plan, PlanUpdate::Data(node, Crud::Add(new)));
    };
    let description = RwSignal::new(state.get_untracked().map(|s| s.0).unwrap_or_default());
    // sent when it is left or the window closes, if it is not what was sent last
    let sent = StoredValue::new(description.get_untracked());
    let describe = move || {
        let now = description.get_untracked();
        if sent.with_value(|s| *s != now) {
            sent.set_value(now.clone());
            sync.plan(plan, PlanUpdate::Describe(node, Some(now)));
        }
    };
    view! {
        <Modal title=title on_close=Callback::new(move |()| { describe(); on_close.run(()) })>
            <div class="data">
                <div class="databar">
                    <span class="small">"Description"</span>
                    <div class="addblock">
                        <button type="button" on:click=move |_| adding.update(|a| *a = !*a) disabled=move || missing().is_empty()>
                            "+ Add block"
                        </button>
                        <Show when=move || adding.get()>
                            <ul class="blockmenu">
                                {move || missing().into_iter().map(|(kind, label)| view! {
                                    <li><button type="button" on:click=move |_| add(kind, label)>{label}</button></li>
                                }).collect_view()}
                            </ul>
                        </Show>
                    </div>
                </div>
                <textarea
                    class="description"
                    placeholder="What this is about"
                    prop:value=move || description.get()
                    on:input=move |ev| description.set(event_target_value(&ev))
                    on:change=move |_| describe()
                ></textarea>
                <For each=move || state.get().map(|s| s.1).unwrap_or_default() key=|b| *b.id() children=move |block| {
                    let id = *block.id();
                    let content = Signal::derive(move || {
                        state.with(|s| {
                            let blocks = &s.as_ref()?.1;
                            blocks.iter().find(|b| *b.id() == id).map(|b| b.content().clone())
                        })
                    });
                    view! { <BlockEditor plan=plan node=node block=block content=content /> }
                } />
            </div>
        </Modal>
    }
}
// }}}

// BlockEditor {{{
#[component]
/// Kept while its contents change, which reach the fields not being typed in
fn BlockEditor(
    plan: ShortId,
    node: PlanNode,
    block: DataBlock,
    content: Signal<Option<BlockContent>>,
) -> impl IntoView {
    let sync = use_sync();
    let id = *block.id();
    let title = block.title().to_string();
    let send = move |content: BlockContent| {
        let patch = DataBlockPatch {
            id,
            content: Some(content),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::Data(node, Crud::Update(patch)));
    };
    let remove = Callback::new(move |()| {
        sync.plan(plan, PlanUpdate::Data(node, Crud::Remove(id)));
    });
    let body = match block.content().clone() {
        BlockContent::TodoList(first) => {
            let incoming = Signal::derive(move || match content.get() {
                Some(BlockContent::TodoList(items)) => items,
                _ => first.clone(),
            });
            view! { <Todos incoming=incoming send=Callback::new(send) /> }.into_any()
        }
        BlockContent::Links(first) => {
            let incoming = Signal::derive(move || match content.get() {
                Some(BlockContent::Links(links)) => links,
                _ => first.clone(),
            });
            view! { <Links incoming=incoming send=Callback::new(send) /> }.into_any()
        }
        BlockContent::Budget(first) => {
            let incoming = Signal::derive(move || match content.get() {
                Some(BlockContent::Budget(budget)) => budget,
                _ => first.clone(),
            });
            view! { <Money incoming=incoming send=Callback::new(send) /> }.into_any()
        }
    };
    view! {
        <section class="block">
            <header>
                <strong>{title}</strong>
                <IconButton kind=IconKind::Close label="Remove this block" on_click=remove />
            </header>
            {body}
        </section>
    }
}
// }}}

// follow {{{
/// Takes each new version of a list into `local`, except the rows typed in or added since the
/// last save, which it returns to be marked and cleared
fn follow<T: Clone + PartialEq + Send + Sync + 'static>(
    incoming: Signal<Vec<T>>,
    local: RwSignal<Vec<T>>,
) -> StoredValue<BTreeSet<usize>> {
    let unsaved = StoredValue::new(BTreeSet::<usize>::new());
    Effect::new(move |_| {
        let now = incoming.get();
        let next = local.with_untracked(|l| merged(now, l, &unsaved.get_value()));
        if local.with_untracked(|l| *l != next) {
            local.set(next);
        }
    });
    unsaved
}

fn merged<T: Clone>(mut incoming: Vec<T>, local: &[T], unsaved: &BTreeSet<usize>) -> Vec<T> {
    for &i in unsaved {
        let Some(row) = local.get(i) else { continue };
        match incoming.get_mut(i) {
            Some(slot) => *slot = row.clone(),
            None => incoming.push(row.clone()),
        }
    }
    incoming
}
// }}}

// Todos {{{
#[component]
fn Todos(incoming: Signal<Vec<TodoItem>>, send: Callback<BlockContent>) -> impl IntoView {
    let items = RwSignal::new(incoming.get_untracked());
    let unsaved = follow(incoming, items);
    let save = move || {
        unsaved.set_value(BTreeSet::new());
        send.run(BlockContent::TodoList(items.get_untracked()));
    };
    view! {
        <div class="list">
            <For each=move || 0..items.with(Vec::len) key=|i| *i children=move |i| view! {
                <div class="row line">
                    <label class="tick">
                        <input
                            type="checkbox"
                            prop:checked=move || items.with(|l| l.get(i).is_some_and(|t| t.done))
                            on:change=move |ev| {
                                let done = event_target_checked(&ev);
                                items.update(|l| if let Some(t) = l.get_mut(i) { t.done = done });
                                save();
                            }
                        />
                    </label>
                    <input
                        type="text"
                        prop:value=move || items.with(|l| l.get(i).map(|t| t.text.clone()).unwrap_or_default())
                        on:input=move |ev| {
                            let text = event_target_value(&ev);
                            unsaved.update_value(|u| { u.insert(i); });
                            items.update(|l| if let Some(t) = l.get_mut(i) { t.text = text });
                        }
                        on:change=move |_| save()
                    />
                    <IconButton kind=IconKind::Close label="Remove" on_click=Callback::new(move |()| {
                        items.update(|l| { if i < l.len() { l.remove(i); } });
                        save();
                    }) />
                </div>
            } />
        </div>
        <button type="button" class="add" on:click=move |_| {
            unsaved.update_value(|u| { u.insert(items.with_untracked(Vec::len)); });
            items.update(|l| l.push(TodoItem { text: String::new(), done: false }));
        }>"+ Add item"</button>
    }
}
// }}}

// Links {{{
#[component]
fn Links(incoming: Signal<Vec<Link>>, send: Callback<BlockContent>) -> impl IntoView {
    let links = RwSignal::new(incoming.get_untracked());
    let unsaved = follow(incoming, links);
    let save = move || {
        unsaved.set_value(BTreeSet::new());
        send.run(BlockContent::Links(links.get_untracked()));
    };
    view! {
        <div class="list">
            <For each=move || 0..links.with(Vec::len) key=|i| *i children=move |i| view! {
                <div class="row line">
                    <input
                        type="text"
                        placeholder="Name"
                        prop:value=move || links.with(|l| l.get(i).map(|t| t.name.clone()).unwrap_or_default())
                        on:input=move |ev| {
                            let name = event_target_value(&ev);
                            unsaved.update_value(|u| { u.insert(i); });
                            links.update(|l| if let Some(t) = l.get_mut(i) { t.name = name });
                        }
                        on:change=move |_| save()
                    />
                    <input
                        type="text"
                        placeholder="https://"
                        prop:value=move || links.with(|l| l.get(i).map(|t| t.url.clone()).unwrap_or_default())
                        on:input=move |ev| {
                            let url = event_target_value(&ev);
                            unsaved.update_value(|u| { u.insert(i); });
                            links.update(|l| if let Some(t) = l.get_mut(i) { t.url = url });
                        }
                        on:change=move |_| save()
                    />
                    <IconButton kind=IconKind::Close label="Remove" on_click=Callback::new(move |()| {
                        links.update(|l| { if i < l.len() { l.remove(i); } });
                        save();
                    }) />
                </div>
            } />
        </div>
        <button type="button" class="add" on:click=move |_| {
            unsaved.update_value(|u| { u.insert(links.with_untracked(Vec::len)); });
            links.update(|l| l.push(Link { name: String::new(), url: String::new() }));
        }>"+ Add link"</button>
    }
}
// }}}

// helpers {{{
/// Money is kept in minor units; shown as the main unit with two decimals
fn shown(minor: i64) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let minor = minor.unsigned_abs();
    format!("{sign}{}.{:02}", minor / 100, minor % 100)
}

/// A comma is the decimal point where there is no point, as some keyboards offer only a comma,
/// and otherwise separates thousands
fn parsed(text: &str) -> i64 {
    let text = text.trim();
    let text = match text.contains('.') {
        true => text.replace(',', ""),
        false => text.replace(',', "."),
    };
    let value: f64 = text.parse().unwrap_or(0.0);
    (value * 100.0).round() as i64
}
// }}}

// Money {{{
#[component]
fn Money(incoming: Signal<Budget>, send: Callback<BlockContent>) -> impl IntoView {
    let budget = incoming.get_untracked();
    let planned = RwSignal::new(shown(budget.planned));
    let actual = RwSignal::new(shown(budget.actual));
    let currency = RwSignal::new(budget.currency);
    // planned, actual and currency, typed in since the last save
    let unsaved = StoredValue::new([false; 3]);
    Effect::new(move |_| {
        let now = incoming.get();
        let typing = unsaved.get_value();
        let fields = [
            (planned, shown(now.planned)),
            (actual, shown(now.actual)),
            (currency, now.currency),
        ];
        for ((field, value), typing) in fields.into_iter().zip(typing) {
            if !typing && field.with_untracked(|f| *f != value) {
                field.set(value);
            }
        }
    });
    let typed = move |at: usize| unsaved.update_value(|u| u[at] = true);
    let save = move || {
        unsaved.set_value([false; 3]);
        send.run(BlockContent::Budget(Budget {
            planned: parsed(&planned.get_untracked()),
            actual: parsed(&actual.get_untracked()),
            currency: currency.get_untracked(),
        }));
    };
    view! {
        <div class="cols">
            <label class="field"><span>"Planned"</span>
                <input type="text" inputmode="decimal" prop:value=move || planned.get()
                    on:input=move |ev| { typed(0); planned.set(event_target_value(&ev)) } on:change=move |_| save() />
            </label>
            <label class="field"><span>"Actual"</span>
                <input type="text" inputmode="decimal" prop:value=move || actual.get()
                    on:input=move |ev| { typed(1); actual.set(event_target_value(&ev)) } on:change=move |_| save() />
            </label>
        </div>
        <label class="field"><span>"Currency"</span>
            <input type="text" maxlength="3" prop:value=move || currency.get()
                on:input=move |ev| { typed(2); currency.set(event_target_value(&ev)) } on:change=move |_| save() />
        </label>
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_goes_to_minor_units_and_back() {
        assert_eq!(parsed("12.5"), 1250);
        assert_eq!(parsed(" 3 "), 300);
        assert_eq!(parsed("nonsense"), 0);
        assert_eq!(parsed("12,50"), 1250);
        assert_eq!(parsed("1,234.50"), 123450);
        assert_eq!(shown(1250), "12.50");
        assert_eq!(shown(5), "0.05");
        assert_eq!(shown(-5), "-0.05");
        assert_eq!(shown(-1250), "-12.50");
        assert_eq!(parsed(&shown(-5)), -5);
    }

    #[test]
    fn rows_being_typed_in_survive_a_new_version() {
        let unsaved = BTreeSet::from([1, 3]);
        let local = ["a", "typed", "c", "added"];
        // someone else changed row 0 and row 1
        let incoming = vec!["A", "B", "c"];
        assert_eq!(
            merged(incoming, &local, &unsaved),
            vec!["A", "typed", "c", "added"]
        );
        assert_eq!(merged(vec!["x"], &local, &BTreeSet::new()), vec!["x"]);
    }

    #[test]
    fn every_block_kind_has_a_name_and_an_empty_start() {
        for (kind, _) in KINDS {
            assert_eq!(kind_of(&empty(kind)), kind);
        }
    }
}
// }}}
