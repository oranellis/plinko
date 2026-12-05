//! An item's description and data blocks (at most one of each kind), saved as each box is left.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    planner::items::dependency::PlanNode,
    planner::resources::data_block::{
        BlockContent, Budget, DataBlock, DataBlockPatch, Link, LinkPatch, NewDataBlock, Row,
        RowPatch, RowUpdate, TodoItem, TodoPatch,
    },
    planner::{plan::Plan, plan_update::PlanUpdate},
};
use std::collections::HashMap;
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
                <SpecLinks plan=plan node=node />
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

// SpecLinks {{{
/// What in the specs links to the item: the event it is tied to, for a milestone, and the
/// requirements that list it or a group it is in. There only while any do, and changed only from
/// the specs' side.
#[component]
fn SpecLinks(plan: ShortId, node: PlanNode) -> impl IntoView {
    let sync = use_sync();
    let listed = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                t.as_ref()
                    .map(|t| crate::spec::work::listing(t, plan, node.id()))
            })
            .unwrap_or_default()
    });
    // the event, with a link to its page where the spec is seen
    let event = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let t = t.as_ref()?;
            let tie = crate::ties::tie_of(t, plan, node)?;
            let href = t
                .specs()
                .get(&tie.spec)
                .and_then(|s| s.event(tie.event))
                .map(|_| {
                    crate::nav::Route::Spec(
                        tie.spec,
                        crate::nav::SpecTab::Timeline,
                        Some(tie.event),
                    )
                    .path()
                });
            Some((crate::ties::said(t, &tie), href))
        })
    });
    let any = move || event.with(Option::is_some) || listed.with(|l| !l.is_empty());
    view! {
        <Show when=any>
            <section class="block reqlisted speclinks">
                <header><strong>"Spec Links"</strong></header>
                <ul>
                    {move || event.get().map(|(said, href)| view! {
                        <li class="tiedevent">
                            <span class="small">"Timeline event "</span>
                            {match href {
                                Some(href) => view! { <a href=href>{said}</a> }.into_any(),
                                None => view! { <span>{said}</span> }.into_any(),
                            }}
                        </li>
                    })}
                    <For each=move || listed.get() key=|l| l.clone() children=move |l| {
                        let href = crate::nav::Route::Spec(l.spec, crate::nav::SpecTab::Requirements, Some(l.requirement)).path();
                        let note = match (&l.through, l.evidence) {
                            (Some(group), _) => format!("through {group}"),
                            (None, true) => "shows it complete".to_string(),
                            (None, false) => String::new(),
                        };
                        view! {
                            <li>
                                <a href=href><span class="reqkey">{l.key.clone()}</span>" "{l.statement.clone()}</a>
                                <span class="small">{note}</span>
                            </li>
                        }
                    } />
                </ul>
            </section>
        </Show>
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
    let row = Callback::new(move |update: RowUpdate| {
        let patch = DataBlockPatch {
            id,
            row: Some(update),
            ..Default::default()
        };
        sync.plan(plan, PlanUpdate::Data(node, Crud::Update(patch)));
    });
    let remove = Callback::new(move |()| {
        sync.plan(plan, PlanUpdate::Data(node, Crud::Remove(id)));
    });
    let body = match block.content().clone() {
        BlockContent::TodoList(first) => {
            let incoming = Signal::derive(move || match content.get() {
                Some(BlockContent::TodoList(items)) => items,
                _ => first.clone(),
            });
            view! { <Todos incoming=incoming send=row /> }.into_any()
        }
        BlockContent::Links(first) => {
            let incoming = Signal::derive(move || match content.get() {
                Some(BlockContent::Links(links)) => links,
                _ => first.clone(),
            });
            view! { <Links incoming=incoming send=row /> }.into_any()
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Field {
    Text,
    Name,
    Url,
}

/// What is typed in each box of a row since it was last sent, by row id
type Typing = HashMap<(Uuid, Field), String>;

trait Fields: Clone + PartialEq + Send + Sync + 'static {
    fn id(&self) -> Uuid;
    fn field(&mut self, field: Field) -> Option<&mut String>;
}

impl Fields for TodoItem {
    fn id(&self) -> Uuid {
        self.id
    }
    fn field(&mut self, field: Field) -> Option<&mut String> {
        (field == Field::Text).then_some(&mut self.text)
    }
}

impl Fields for Link {
    fn id(&self) -> Uuid {
        self.id
    }
    fn field(&mut self, field: Field) -> Option<&mut String> {
        match field {
            Field::Name => Some(&mut self.name),
            Field::Url => Some(&mut self.url),
            Field::Text => None,
        }
    }
}

/// Takes each new version of a list into `local`, but for what is being typed, which stays
/// until it is sent
fn follow<T: Fields>(incoming: Signal<Vec<T>>, local: RwSignal<Vec<T>>) -> StoredValue<Typing> {
    let typing = StoredValue::new(Typing::new());
    Effect::new(move |_| {
        let now = incoming.get();
        typing.update_value(|t| t.retain(|(id, _), _| now.iter().any(|r| r.id() == *id)));
        let next = typing.with_value(|t| merged(now, t));
        if local.with_untracked(|l| *l != next) {
            local.set(next);
        }
    });
    typing
}

fn merged<T: Fields>(mut incoming: Vec<T>, typing: &Typing) -> Vec<T> {
    for row in &mut incoming {
        let id = row.id();
        for ((at, field), text) in typing {
            if *at == id
                && let Some(slot) = row.field(*field)
            {
                *slot = text.clone();
            }
        }
    }
    incoming
}

fn edit<T: Fields>(rows: RwSignal<Vec<T>>, id: Uuid, change: impl FnOnce(&mut T)) {
    rows.update(|l| {
        if let Some(row) = l.iter_mut().find(|r| r.id() == id) {
            change(row);
        }
    });
}

fn typed<T: Fields>(
    rows: RwSignal<Vec<T>>,
    typing: StoredValue<Typing>,
    id: Uuid,
    field: Field,
    text: String,
) {
    typing.update_value(|t| {
        t.insert((id, field), text.clone());
    });
    edit(rows, id, |row| {
        if let Some(slot) = row.field(field) {
            *slot = text;
        }
    });
}

fn ids<T: Fields>(rows: RwSignal<Vec<T>>) -> Vec<Uuid> {
    rows.with(|l| l.iter().map(Fields::id).collect())
}

fn last<T: Fields>(rows: RwSignal<Vec<T>>) -> Option<Uuid> {
    rows.with_untracked(|l| l.last().map(Fields::id))
}
// }}}

// Todos {{{
#[component]
fn Todos(incoming: Signal<Vec<TodoItem>>, send: Callback<RowUpdate>) -> impl IntoView {
    let items = RwSignal::new(incoming.get_untracked());
    let typing = follow(incoming, items);
    let item = move |id: Uuid| items.with(|l| l.iter().find(|t| t.id == id).cloned());
    let patch = move |patch: TodoPatch| send.run(RowUpdate::Update(RowPatch::Todo(patch)));
    let fresh = StoredValue::new(false);
    view! {
        <div class="list">
            <For each=move || ids(items) key=|id| *id children=move |id| {
                let text = focus_if_fresh(fresh);
                view! {
                <div class="row line">
                    <label class="tick">
                        <input
                            type="checkbox"
                            prop:checked=move || item(id).is_some_and(|t| t.done)
                            on:change=move |ev| {
                                let done = event_target_checked(&ev);
                                edit(items, id, |t| t.done = done);
                                patch(TodoPatch { id, done: Some(done), ..Default::default() });
                            }
                        />
                    </label>
                    <input
                        type="text"
                        node_ref=text
                        prop:value=move || item(id).map(|t| t.text).unwrap_or_default()
                        on:input=move |ev| typed(items, typing, id, Field::Text, event_target_value(&ev))
                        on:change=move |ev| {
                            typing.update_value(|t| { t.remove(&(id, Field::Text)); });
                            patch(TodoPatch { id, text: Some(event_target_value(&ev)), ..Default::default() });
                        }
                    />
                    <IconButton kind=IconKind::Close label="Remove" on_click=Callback::new(move |()| {
                        send.run(RowUpdate::Remove(id));
                    }) />
                </div>
                }
            } />
        </div>
        <button type="button" class="add" on:click=move |_| {
            fresh.set_value(true);
            let new = TodoItem { id: Uuid::nil(), text: String::new(), done: false };
            send.run(RowUpdate::Add { after: last(items), row: Row::Todo(new) });
        }>"+ Add item"</button>
    }
}
// }}}

// Links {{{
#[component]
fn Links(incoming: Signal<Vec<Link>>, send: Callback<RowUpdate>) -> impl IntoView {
    let links = RwSignal::new(incoming.get_untracked());
    let typing = follow(incoming, links);
    let link = move |id: Uuid| links.with(|l| l.iter().find(|t| t.id == id).cloned());
    let sent = move |id: Uuid, field: Field, text: String| {
        typing.update_value(|t| {
            t.remove(&(id, field));
        });
        let patch = match field {
            Field::Url => LinkPatch {
                id,
                url: Some(text),
                ..Default::default()
            },
            _ => LinkPatch {
                id,
                name: Some(text),
                ..Default::default()
            },
        };
        send.run(RowUpdate::Update(RowPatch::Link(patch)));
    };
    let fresh = StoredValue::new(false);
    view! {
        <div class="list">
            <For each=move || ids(links) key=|id| *id children=move |id| {
                let name = focus_if_fresh(fresh);
                view! {
                <div class="row line">
                    <input
                        type="text"
                        node_ref=name
                        placeholder="Name"
                        prop:value=move || link(id).map(|t| t.name).unwrap_or_default()
                        on:input=move |ev| typed(links, typing, id, Field::Name, event_target_value(&ev))
                        on:change=move |ev| sent(id, Field::Name, event_target_value(&ev))
                    />
                    <input
                        type="text"
                        placeholder="https://"
                        prop:value=move || link(id).map(|t| t.url).unwrap_or_default()
                        on:input=move |ev| typed(links, typing, id, Field::Url, event_target_value(&ev))
                        on:change=move |ev| sent(id, Field::Url, event_target_value(&ev))
                    />
                    <IconButton kind=IconKind::Close label="Remove" on_click=Callback::new(move |()| {
                        send.run(RowUpdate::Remove(id));
                    }) />
                </div>
                }
            } />
        </div>
        <button type="button" class="add" on:click=move |_| {
            fresh.set_value(true);
            let new = Link { id: Uuid::nil(), name: String::new(), url: String::new() };
            send.run(RowUpdate::Add { after: last(links), row: Row::Link(new) });
        }>"+ Add link"</button>
    }
}
// }}}

// helpers {{{
/// A box for a row's text, which takes the focus if the row is the one just asked for with its
/// list's add button
fn focus_if_fresh(fresh: StoredValue<bool>) -> NodeRef<leptos::html::Input> {
    let input = NodeRef::<leptos::html::Input>::new();
    if fresh.get_value() {
        fresh.set_value(false);
        request_animation_frame(move || {
            if let Some(el) = input.get_untracked() {
                let _ = el.focus();
            }
        });
    }
    input
}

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

    fn todo(id: u128, text: &str) -> TodoItem {
        TodoItem {
            id: Uuid::from_u128(id),
            text: text.to_string(),
            done: false,
        }
    }

    fn link(id: u128, name: &str, url: &str) -> Link {
        Link {
            id: Uuid::from_u128(id),
            name: name.to_string(),
            url: url.to_string(),
        }
    }

    #[test]
    fn typing_stays_in_its_own_row_whatever_others_do_to_the_list() {
        let typing = Typing::from([((Uuid::from_u128(2), Field::Text), "typed".to_string())]);
        // someone else added a row above, edited row 2's text and done, and removed row 3
        let mut edited = todo(2, "theirs");
        edited.done = true;
        let incoming = vec![todo(9, "new"), todo(1, "A"), edited];
        let mut kept = todo(2, "typed");
        kept.done = true;
        assert_eq!(
            merged(incoming, &typing),
            vec![todo(9, "new"), todo(1, "A"), kept]
        );
        // typing in a row someone removed comes to nothing
        assert_eq!(merged(vec![todo(1, "a")], &typing), vec![todo(1, "a")]);
        assert_eq!(
            merged(vec![todo(2, "x")], &Typing::new()),
            vec![todo(2, "x")]
        );
    }

    #[test]
    fn a_link_keeps_only_the_box_being_typed_in() {
        let typing = Typing::from([((Uuid::from_u128(1), Field::Name), "mine".to_string())]);
        let incoming = vec![link(1, "theirs", "https://new"), link(2, "b", "u")];
        assert_eq!(
            merged(incoming, &typing),
            vec![link(1, "mine", "https://new"), link(2, "b", "u")]
        );
    }

    #[test]
    fn every_block_kind_has_a_name_and_an_empty_start() {
        for (kind, _) in KINDS {
            assert_eq!(kind_of(&empty(kind)), kind);
        }
    }
}
// }}}
