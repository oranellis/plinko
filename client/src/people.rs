//! Everyone in the tenant and their groups; only admins change other people.

// modules {{{
use std::collections::HashSet;

use leptos::{prelude::*, task::spawn_local};
use plinko::{
    common::crud::Crud,
    multitenancy::{
        tenant_update::TenantUpdateType,
        user::{NewTenantLoginUser, Role, TenantLoginUserPatch},
        user_group::{NewTenantUserGroup, TenantUserGroupPatch},
    },
    planner::{
        items::task::Worker,
        resources::tag::{NewTag, TagPatch},
    },
    protocol::Created,
};
use uuid::Uuid;

use crate::{
    api,
    icons::IconKind,
    keyscope::{Action, Binding, Table, doc},
    nav::{Availability, Route},
    person::{
        AHEAD, Face, FaceButton, HourCells, PersonView, busy, hours_from, use_load, use_open_person,
    },
    popup::{Popup, use_open_popup},
    ui::{Actions, Block, Field, IconButton, KeyLabel, Modal, Select, Text, use_sync, use_today},
};
// }}}

#[derive(Clone, Debug, PartialEq)]
struct Person {
    id: Uuid,
    name: String,
}

// Person supporting types {{{
#[derive(Clone, Debug, PartialEq)]
struct Group {
    id: Uuid,
    name: String,
    parent: Option<Uuid>,
    members: Vec<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormMode {
    /// Someone new, with a starting password
    New,
    /// Name, email and whether they are an admin
    Details,
    Password,
}
// }}}

// People {{{
#[component]
pub fn People() -> impl IntoView {
    let sync = use_sync();
    let me = move || sync.me.with(|m| m.as_ref().map(|m| m.id));
    let admin = Signal::derive(move || sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin)));
    let people = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let mut all: Vec<Person> = t
                .as_ref()
                .map(|t| {
                    t.users()
                        .iter()
                        .map(|(id, u)| Person {
                            id: *id,
                            name: u.name().to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            all.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
            all
        })
    });
    let others = Memo::new(move |_| {
        let me = me();
        people.with(|p| {
            p.iter()
                .filter(|p| Some(p.id) != me)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let groups = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let mut all: Vec<Group> = t
                .as_ref()
                .map(|t| {
                    t.user_groups()
                        .iter()
                        .map(|(id, g)| {
                            let mut members: Vec<Uuid> = g.users().iter().copied().collect();
                            members.sort();
                            Group {
                                id: *id,
                                name: g.name().to_string(),
                                parent: g.parent(),
                                members,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            all.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
            all
        })
    });
    let tags = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let Some(t) = t.as_ref() else {
                return Vec::new();
            };
            let mut all: Vec<Group> = t
                .tags()
                .iter()
                .map(|(id, tag)| {
                    let mut members: Vec<Uuid> = t
                        .users()
                        .iter()
                        .filter(|(_, u)| u.tags().contains(id))
                        .map(|(u, _)| *u)
                        .collect();
                    members.sort();
                    Group {
                        id: *id,
                        name: tag.name().to_string(),
                        parent: None,
                        members,
                    }
                })
                .collect();
            all.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
            all
        })
    });
    let adding = RwSignal::new(false);
    let editing_group = RwSignal::new(None::<Option<Uuid>>);
    let editing_tag = RwSignal::new(None::<Option<Uuid>>);
    let (held, over) = drag_into_groups(admin);
    // the arrows step into a group or tag's faces, so h j k l go between the boxes
    crate::ui::arrows_between(".people .personcard, .people .board .box");
    crate::keyscope::listen_page(
        PeopleKeys {
            admin,
            adding,
            editing_group,
            editing_tag,
        },
        |_| Some(&PEOPLE_KEYS),
    );
    view! {
        <div class="people">
            <h1>"People"</h1>
            // dragged by its empty space, your card is you
            {move || me().map(|me| view! {
                <section class="me" on:pointerdown=move |ev| grab_self(&ev, me, held, admin)>
                    <PersonView who=me />
                </section>
            })}
            <section class="everyone">
                <div class="bar">
                    <h2>"Everyone"</h2>
                    <Show when=move || admin.get()>
                        <button type="button" class="primary" on:click=move |_| adding.set(true)><KeyLabel text="New User" key='U' /></button>
                    </Show>
                </div>
                <ul class="personcards" on:pointerdown=move |ev| grab(&ev, held, admin)>
                    <For each=move || others.get() key=|p| (p.id, p.name.clone()) children=move |p| view! {
                        <li><PersonCard id=p.id name=p.name /></li>
                    } />
                    <li><NewStarters /></li>
                </ul>
            </section>
            <section class="groups">
                <div class="bar">
                    <h2>"Groups"</h2>
                    <Show when=move || admin.get()>
                        <button type="button" on:click=move |_| editing_group.set(Some(None))><KeyLabel text="New Group" key='G' /></button>
                    </Show>
                </div>
                <p class="small">"Teams, which can sit inside one another. Everyone in a group is also in the groups around it."</p>
                <Show when=move || groups.with(Vec::is_empty)>
                    <p class="small">"No groups yet."</p>
                </Show>
                <div class="board" on:pointerdown=move |ev| grab(&ev, held, admin)>
                    {move || {
                        let all = groups.get();
                        let tops: Vec<Group> = all.iter().filter(|g| g.parent.is_none_or(|p| !all.iter().any(|x| x.id == p))).cloned().collect();
                        tops.into_iter().map(|g| group_box(g, &all, people, admin, editing_group, over)).collect_view()
                    }}
                </div>
            </section>
            <section class="tags">
                <div class="bar">
                    <h2>"Tags"</h2>
                    <Show when=move || admin.get()>
                        <button type="button" on:click=move |_| editing_tag.set(Some(None))><KeyLabel text="New Tag" key='T' /></button>
                    </Show>
                </div>
                <p class="small">"What people can do. A task can ask for anyone with some tags, from a group or from everyone in its plan."</p>
                <Show when=move || tags.with(Vec::is_empty)>
                    <p class="small">"No tags yet."</p>
                </Show>
                <div class="board">
                    <For each=move || tags.get() key=|t| format!("{t:?}") children=move |t| {
                        let id = t.id;
                        let edit = Callback::new(move |()| editing_tag.set(Some(Some(id))));
                        let remove = Callback::new(move |()| remove_tag(sync, id));
                        view! {
                            <div class="box" tabindex="0" role="group" aria-label=t.name.clone() on:keydown=move |ev| box_keys(&ev, admin.get_untracked(), edit, remove)>
                                <header>
                                    <strong title=t.name.clone()>{t.name.clone()}</strong>
                                    <Show when=move || admin.get()>
                                        <span class="actions-right">
                                            <IconButton kind=IconKind::Pencil label="Edit" on_click=edit untabbed=true />
                                            <IconButton kind=IconKind::Close label="Remove" on_click=remove untabbed=true />
                                        </span>
                                    </Show>
                                </header>
                                {faces(&t.members, people)}
                            </div>
                        }
                    } />
                </div>
            </section>
        </div>
        // the face of whoever is dragged, under the pointer
        {move || held.get().filter(|h| h.moved).map(|h| {
            let name = people.with_untracked(|p| p.iter().find(|p| p.id == h.user).map(|p| p.name.clone())).unwrap_or_default();
            view! {
                <div class="dragface" style=format!("left:{}px;top:{}px", h.at.0, h.at.1)>
                    <Face id=h.user name=name size=40 />
                </div>
            }
        })}
        <Show when=move || adding.get()>
            <PersonForm which=None mode=FormMode::New on_close=Callback::new(move |()| adding.set(false)) />
        </Show>
        {move || editing_group.get().map(|which| view! {
            <GroupForm which=which people=people groups=groups on_close=Callback::new(move |_| editing_group.set(None)) />
        })}
        {move || editing_tag.get().map(|which| view! {
            <TagForm which=which people=people tags=tags on_close=Callback::new(move |_| editing_tag.set(None)) />
        })}
    }
}
// }}}

// dragging people into groups {{{
/// Someone pressed on, and once moved far enough, dragged
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    user: Uuid,
    /// The group whose box they were taken from
    from: Option<Uuid>,
    start: (f64, f64),
    at: (f64, f64),
    moved: bool,
}

/// How far the pointer goes before a press is a drag, so a click still opens the person
const DRAG_FROM: f64 = 6.0;

/// A press on a person's card or face, for an admin with a mouse or pen
fn grab(ev: &web_sys::PointerEvent, held: RwSignal<Option<Held>>, admin: Signal<bool>) {
    use wasm_bindgen::JsCast;
    if !admin.get_untracked() || ev.button() != 0 || ev.pointer_type() == "touch" {
        return;
    }
    let target = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
    let Some(person) = target.and_then(|t| t.closest("[data-user]").ok().flatten()) else {
        return;
    };
    let Some(user) = person
        .get_attribute("data-user")
        .and_then(|u| Uuid::parse_str(&u).ok())
    else {
        return;
    };
    let from = person
        .closest(".box[data-group]")
        .ok()
        .flatten()
        .and_then(|b| Uuid::parse_str(&b.get_attribute("data-group")?).ok());
    // no text is selected while dragging
    ev.prevent_default();
    crate::ui::let_go_of_focus();
    let at = (f64::from(ev.client_x()), f64::from(ev.client_y()));
    held.set(Some(Held {
        user,
        from,
        start: at,
        at,
        moved: false,
    }));
}

/// A press on nothing in particular on your own card takes hold of you
fn grab_self(
    ev: &web_sys::PointerEvent,
    me: Uuid,
    held: RwSignal<Option<Held>>,
    admin: Signal<bool>,
) {
    use wasm_bindgen::JsCast;
    if !admin.get_untracked() || ev.button() != 0 || ev.pointer_type() == "touch" {
        return;
    }
    let target = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
    let on_something = target.is_some_and(|t| {
        t.closest("button, a, input, select, textarea, canvas, [data-user]")
            .ok()
            .flatten()
            .is_some()
    });
    if on_something {
        return;
    }
    ev.prevent_default();
    crate::ui::let_go_of_focus();
    let at = (f64::from(ev.client_x()), f64::from(ev.client_y()));
    held.set(Some(Held {
        user: me,
        from: None,
        start: at,
        at,
        moved: false,
    }));
}

/// The group whose box is under the point, the innermost of nested ones
fn group_at(x: f64, y: f64) -> Option<Uuid> {
    let under = document().element_from_point(x as f32, y as f32)?;
    let group = under.closest(".box[data-group]").ok().flatten()?;
    Uuid::parse_str(&group.get_attribute("data-group")?).ok()
}

/// Dropped on a group they join it, and taken from a group they leave it, unless dropped back
/// on it; from one group onto another they move
fn regroup(sync: crate::sync::Sync, user: Uuid, from: Option<Uuid>, to: Option<Uuid>) {
    if from == to {
        return;
    }
    let change = |group: Uuid, joins: bool| {
        let users = sync.tenant.with_untracked(|t| {
            let mut users = t.as_ref()?.user_groups().get(&group)?.users().clone();
            let changed = if joins {
                users.insert(user)
            } else {
                users.remove(&user)
            };
            changed.then_some(users)
        });
        if let Some(users) = users {
            let patch = TenantUserGroupPatch {
                id: group,
                users: Some(users),
                ..Default::default()
            };
            sync.send(TenantUpdateType::UserGroup(Crud::Update(patch)));
        }
    };
    if let Some(to) = to {
        change(to, true);
    }
    if let Some(from) = from {
        change(from, false);
    }
}

/// The page's drag of people into and out of groups: who is held, and the group they are over
fn drag_into_groups(admin: Signal<bool>) -> (RwSignal<Option<Held>>, RwSignal<Option<Uuid>>) {
    let sync = use_sync();
    let held = RwSignal::new(None::<Held>);
    let over = RwSignal::new(None::<Uuid>);
    // the click a drag ends with is not a click on the person
    let dropped = StoredValue::new(false);
    crate::ui::window_listener("pointermove", move |ev: web_sys::PointerEvent| {
        let Some(mut h) = held.get_untracked() else {
            return;
        };
        h.at = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        h.moved |= (h.at.0 - h.start.0).hypot(h.at.1 - h.start.1) > DRAG_FROM;
        held.set(Some(h));
        if h.moved {
            over.set(group_at(h.at.0, h.at.1));
        }
    });
    crate::ui::window_listener("pointerup", move |_: web_sys::PointerEvent| {
        let Some(h) = held.get_untracked() else {
            return;
        };
        held.set(None);
        over.set(None);
        if h.moved && admin.get_untracked() {
            dropped.set_value(true);
            regroup(sync, h.user, h.from, group_at(h.at.0, h.at.1));
        }
    });
    crate::ui::window_capture("click", move |ev: web_sys::MouseEvent| {
        if dropped.get_value() {
            dropped.set_value(false);
            ev.prevent_default();
            ev.stop_propagation();
        }
    });
    (held, over)
}
// }}}

// group_box {{{
/// A group with its people under its name, and its subgroups inside it
fn group_box(
    group: Group,
    all: &[Group],
    people: Memo<Vec<Person>>,
    admin: Signal<bool>,
    editing: RwSignal<Option<Option<Uuid>>>,
    over: RwSignal<Option<Uuid>>,
) -> AnyView {
    let sync = use_sync();
    let id = group.id;
    let inner: Vec<AnyView> = all
        .iter()
        .filter(|g| g.parent == Some(id))
        .map(|g| group_box(g.clone(), all, people, admin, editing, over))
        .collect();
    let edit = Callback::new(move |()| editing.set(Some(Some(id))));
    let remove = Callback::new(move |()| sync.send(TenantUpdateType::UserGroup(Crud::Remove(id))));
    view! {
        <div
            class="box"
            class:droptarget=move || over.get() == Some(id)
            data-group=id.to_string()
            tabindex="0"
            role="group"
            aria-label=group.name.clone()
            on:keydown=move |ev| box_keys(&ev, admin.get_untracked(), edit, remove)
        >
            <header>
                <strong title=group.name.clone()>{group.name.clone()}</strong>
                <Show when=move || admin.get()>
                    <span class="actions-right">
                        <IconButton kind=IconKind::Pencil label="Edit" on_click=edit untabbed=true />
                        <IconButton kind=IconKind::Close label="Remove" on_click=remove untabbed=true />
                    </span>
                </Show>
            </header>
            {faces(&group.members, people)}
            {(!inner.is_empty()).then(|| view! { <div class="inner">{inner}</div> })}
        </div>
    }
    .into_any()
}

fn faces(members: &[Uuid], people: Memo<Vec<Person>>) -> impl IntoView + use<> {
    let shown: Vec<(Uuid, String)> = people.with_untracked(|p| {
        members
            .iter()
            .filter_map(|m| Some((*m, p.iter().find(|p| p.id == *m)?.name.clone())))
            .collect()
    });
    view! {
        <div class="faces">
            {shown.into_iter().map(|(id, name)| view! { <FaceButton id=id name=name size=30 untabbed=true /> }).collect_view()}
        </div>
    }
}

/// A box is one tab stop: the arrows go along its own faces and back to it, return opens a face,
/// and on the box an admin edits it with e and removes it with delete. Keys from a box inside it
/// are left to that box.
fn box_keys(ev: &web_sys::KeyboardEvent, admin: bool, edit: Callback<()>, remove: Callback<()>) {
    use wasm_bindgen::JsCast;
    let Some(boxed) = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let active = document().active_element();
    let is = |e: &web_sys::Element| active.as_ref().is_some_and(|a| a.is_same_node(Some(e)));
    let faces: Vec<web_sys::HtmlElement> = boxed
        .query_selector_all(":scope > .faces > .facebtn")
        .map(|found| {
            (0..found.length())
                .filter_map(|i| found.item(i)?.dyn_into::<web_sys::HtmlElement>().ok())
                .collect()
        })
        .unwrap_or_default();
    let on_box = is(&boxed);
    let at = faces.iter().position(|f| is(f));
    if !on_box && at.is_none() {
        return;
    }
    let to: Option<&web_sys::HtmlElement> = match (ev.key().as_str(), at) {
        ("ArrowRight" | "ArrowDown", None) => faces.first(),
        ("ArrowRight" | "ArrowDown", Some(i)) => faces.get(i + 1),
        ("ArrowLeft" | "ArrowUp" | "Escape", Some(0)) | ("Escape", Some(_)) => Some(&boxed),
        ("ArrowLeft" | "ArrowUp", Some(i)) => faces.get(i - 1),
        ("e", None) if admin => {
            ev.prevent_default();
            edit.run(());
            return;
        }
        ("Delete" | "Backspace", None) if admin => {
            ev.prevent_default();
            remove.run(());
            return;
        }
        _ => return,
    };
    if let Some(to) = to {
        ev.prevent_default();
        ev.stop_propagation();
        let _ = to.focus();
    }
}

/// Unless a task asks for it, which the server refuses too
fn remove_tag(sync: crate::sync::Sync, id: Uuid) {
    let asked = sync.tenant.with_untracked(|t| {
        t.as_ref().map_or(0, |t| {
            t.plans()
                .values()
                .flat_map(|p| p.tasks().values())
                .filter(|task| {
                    task.allocations()
                        .iter()
                        .any(|a| matches!(&a.worker, Worker::Collection(c) if c.tags.contains(&id)))
                })
                .count()
        })
    });
    match asked {
        0 => sync.send(TenantUpdateType::Tag(Crud::Remove(id))),
        1 => sync
            .notice
            .set(Some("A task asks for this tag, so it stays".to_string())),
        n => sync
            .notice
            .set(Some(format!("{n} tasks ask for this tag, so it stays"))),
    }
}
// }}}

// keys {{{
#[derive(Clone, Copy)]
pub struct PeopleKeys {
    admin: Signal<bool>,
    adding: RwSignal<bool>,
    editing_group: RwSignal<Option<Option<Uuid>>>,
    editing_tag: RwSignal<Option<Option<Uuid>>>,
}

/// What an admin makes new
fn make(k: &PeopleKeys, new: impl FnOnce(&PeopleKeys)) -> bool {
    let admin = k.admin.get_untracked();
    if admin {
        new(k);
    }
    admin
}

pub static PEOPLE_KEYS: Table<PeopleKeys> = Table {
    name: "People",
    rows: &[
        doc(&["enter"], "Open the person whose card has focus"),
        doc(
            &["→", "↓"],
            "On a group or a tag, go along its faces, and back with ← and ↑",
        ),
        doc(&["e"], "Edit the group or tag with focus"),
        doc(&["delete"], "Remove the group or tag with focus"),
        Binding {
            keys: &["u"],
            also: &[],
            about: "A new user",
            action: Action::Run(|k, _| make(k, |k| k.adding.set(true))),
            inherit: false,
        },
        Binding {
            keys: &["g"],
            also: &[],
            about: "A new group",
            action: Action::Run(|k, _| make(k, |k| k.editing_group.set(Some(None)))),
            inherit: false,
        },
        Binding {
            keys: &["t"],
            also: &[],
            about: "A new tag",
            action: Action::Run(|k, _| make(k, |k| k.editing_tag.set(Some(None)))),
            inherit: false,
        },
    ],
    parent: None,
    leave: None,
};
// }}}

// PersonCard {{{
#[component]
fn PersonCard(id: Uuid, name: String) -> impl IntoView {
    let open = use_open_person();
    let load = use_load(id, AHEAD);
    let summary = Memo::new(move |_| load.with(|l| busy(l)));
    let label = name.clone();
    view! {
        <button type="button" class="personcard" data-user=id.to_string() on:click=move |_| open.run(id)>
            <Face id=id name=label size=36 />
            <strong>{name}</strong>
            <span class="spark" aria-hidden="true">
                {move || load.get().into_iter().map(|d| {
                    let share = if d.capacity == 0 {
                        if d.booked > 0 { 1.2 } else { 0.0 }
                    } else {
                        (f64::from(d.booked) / f64::from(d.capacity)).min(1.2)
                    };
                    let over = d.booked > u32::from(d.capacity);
                    view! { <i class:over=over style=format!("height:{}%", (share / 1.2 * 100.0).max(4.0))></i> }
                }).collect_view()}
            </span>
            <span class=move || format!("busy {}", summary.get().1)>{move || summary.get().0}</span>
        </button>
    }
}
// }}}

// NewStarters {{{
#[component]
fn NewStarters() -> impl IntoView {
    let sync = use_sync();
    let open_popup = use_open_popup();
    let today = use_today();
    let admin = move || sync.me.with(|m| m.as_ref().is_some_and(|m| m.admin));
    let days = Signal::derive(move || {
        let today = today.get();
        let from = today
            - chrono::Days::new(
                crate::format::use_preferences()
                    .week_start
                    .get()
                    .offset(today) as u64,
            );
        sync.tenant.with(|t| {
            t.as_ref()
                .map(|t| {
                    hours_from(t.default_schedule(), from)
                        .into_iter()
                        .take(14)
                        .collect()
                })
                .unwrap_or_default()
        })
    });
    let inner = move || {
        view! {
            <strong>"New starters"</strong>
            <span class="small">"The hours new people and plans start with"</span>
            <HourCells days=days today=today />
        }
    };
    move || {
        if admin() {
            view! {
                <button type="button" class="personcard starters" on:click=move |_| open_popup.run(Popup::Hours(Availability::Default))>{inner()}</button>
            }.into_any()
        } else {
            view! { <div class="personcard starters">{inner()}</div> }.into_any()
        }
    }
}
// }}}

// PersonForm {{{
#[component]
pub fn PersonForm(which: Option<Uuid>, mode: FormMode, on_close: Callback<()>) -> impl IntoView {
    let sync = use_sync();
    let existing = which.and_then(|id| {
        sync.tenant.with_untracked(|t| {
            let u = t.as_ref()?.users().get(&id)?;
            Some((
                id,
                u.name().to_string(),
                u.email().to_string(),
                u.role() == Role::Admin,
            ))
        })
    });
    let name = RwSignal::new(existing.as_ref().map(|p| p.1.clone()).unwrap_or_default());
    let email = RwSignal::new(existing.as_ref().map(|p| p.2.clone()).unwrap_or_default());
    let admin = RwSignal::new(existing.as_ref().is_some_and(|p| p.3));
    let password = RwSignal::new(String::new());
    let failure = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // set once the person is added, so a retry only sets the password
    let added = RwSignal::new(None::<Uuid>);
    // the server wants your current password for your own, so Preferences handles that
    let yourself = which.is_some() && which == sync.me.with_untracked(|m| m.as_ref().map(|m| m.id));
    // admins promote others but cannot demote themselves
    let can_promote = sync
        .me
        .with_untracked(|m| m.as_ref().is_some_and(|m| m.admin))
        && !yourself;
    let (edits_details, sets_password) = match mode {
        FormMode::New => (true, true),
        FormMode::Details => (true, false),
        FormMode::Password => (false, true),
    };
    let title = match mode {
        FormMode::New => "New User",
        FormMode::Details => "Edit Details",
        FormMode::Password => "Set Password",
    };
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let role = if admin.get_untracked() {
            Role::Admin
        } else {
            Role::Member
        };
        let secret = password.get_untracked();
        // the server's rule, checked first so a new person is not added without a password
        if sets_password && secret.chars().count() < 8 {
            failure.set(Some(
                "The password must be at least 8 characters".to_string(),
            ));
            return;
        }
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        match &existing {
            Some((id, old_name, old_email, old_admin)) => {
                if edits_details {
                    let patch = TenantLoginUserPatch {
                        id: *id,
                        name: (*old_name != name.get_untracked()).then(|| name.get_untracked()),
                        email: (*old_email != email.get_untracked()).then(|| email.get_untracked()),
                        role: (can_promote && *old_admin != admin.get_untracked()).then_some(role),
                        ..Default::default()
                    };
                    // nothing changed is nothing to send, solve and share
                    if patch.name.is_some() || patch.email.is_some() || patch.role.is_some() {
                        sync.send(TenantUpdateType::User(Crud::Update(patch)));
                    }
                }
                if !sets_password {
                    on_close.run(());
                    return;
                }
                let id = *id;
                busy.set(true);
                spawn_local(async move {
                    match api::change_password(Some(id), None, &secret).await {
                        Ok(()) => _ = on_close.try_run(()),
                        Err(why) => _ = failure.try_set(Some(why)),
                    }
                    busy.try_set(false);
                });
            }
            None => {
                let new = NewTenantLoginUser {
                    id: Uuid::nil(),
                    name: name.get_untracked(),
                    email: email.get_untracked(),
                    role,
                };
                // the form stays open until the password is set too
                busy.set(true);
                let set_password = move |id: Uuid, secret: String| {
                    spawn_local(async move {
                        match api::change_password(Some(id), None, &secret).await {
                            Ok(()) => _ = on_close.try_run(()),
                            Err(why) => {
                                let why = format!("The person was added without a password: {why}");
                                if failure.try_set(Some(why.clone())).is_some() {
                                    sync.notice.set(Some(why));
                                }
                            }
                        }
                        busy.try_set(false);
                    });
                };
                if let Some(id) = added.get_untracked() {
                    set_password(id, secret);
                    return;
                }
                sync.send_then(TenantUpdateType::User(Crud::Add(new)), move |created| {
                    let Some(Created::Item(id)) = created else {
                        failure.try_set(Some("The person could not be added".to_string()));
                        busy.try_set(false);
                        return;
                    };
                    added.try_set(Some(id));
                    set_password(id, secret);
                });
            }
        }
    };
    view! {
        <Modal title=title on_close=on_close>
            <form class="form" on:submit=save>
                {edits_details.then(|| view! {
                    <Field label="Name"><Text value=name on_input=Callback::new(move |v| name.set(v)) /></Field>
                    <Field label="Email"><Text value=email on_input=Callback::new(move |v| email.set(v)) kind="email" /></Field>
                })}
                {(edits_details && (can_promote || which.is_none())).then(|| view! {
                    <label class="check">
                        <input type="checkbox" prop:checked=move || admin.get() on:change=move |ev| admin.set(event_target_checked(&ev)) />
                        "Admin (can manage people and see every plan)"
                    </label>
                })}
                {(edits_details && yourself).then(|| view! {
                    <p class="small">
                        "Your own password is changed in "
                        <a href=Route::Preferences.path() on:click=move |_| on_close.run(())>"Preferences"</a>
                        ", given the current one"
                    </p>
                })}
                {sets_password.then(|| view! {
                    <Field label="Password, at least 8 characters">
                        <Text value=password on_input=Callback::new(move |v| password.set(v)) kind="password" />
                    </Field>
                })}
                <Show when=move || failure.get().is_some()><p class="error">{move || failure.get()}</p></Show>
                <Actions on_cancel=on_close />
            </form>
        </Modal>
    }
}
// }}}

// GroupForm {{{
#[component]
fn GroupForm(
    which: Option<Uuid>,
    people: Memo<Vec<Person>>,
    groups: Memo<Vec<Group>>,
    on_close: Callback<()>,
) -> impl IntoView {
    let sync = use_sync();
    let existing =
        which.and_then(|id| groups.with_untracked(|g| g.iter().find(|g| g.id == id).cloned()));
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|g| g.name.clone())
            .unwrap_or_default(),
    );
    let parent = RwSignal::new(existing.as_ref().and_then(|g| g.parent));
    let members = RwSignal::new(
        existing
            .as_ref()
            .map(|g| g.members.iter().copied().collect::<HashSet<_>>())
            .unwrap_or_default(),
    );
    let parents = Signal::derive(move || {
        let mut all = vec![(String::new(), "No parent group".to_string())];
        all.extend(
            groups
                .get()
                .into_iter()
                .filter(|g| Some(g.id) != which)
                .map(|g| (g.id.to_string(), g.name)),
        );
        all
    });
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let update = match &existing {
            Some(old) => {
                let new_members = members.get_untracked();
                let old_members: HashSet<Uuid> = old.members.iter().copied().collect();
                let patch = TenantUserGroupPatch {
                    id: old.id,
                    name: (old.name != name.get_untracked()).then(|| name.get_untracked()),
                    parent: (old.parent != parent.get_untracked()).then(|| parent.get_untracked()),
                    users: (old_members != new_members).then_some(new_members),
                };
                if patch.name.is_none() && patch.parent.is_none() && patch.users.is_none() {
                    on_close.run(());
                    return;
                }
                TenantUpdateType::UserGroup(Crud::Update(patch))
            }
            None => TenantUpdateType::UserGroup(Crud::Add(NewTenantUserGroup {
                id: Uuid::nil(),
                name: name.get_untracked(),
                parent: parent.get_untracked(),
                users: members.get_untracked(),
            })),
        };
        sync.send(update);
        on_close.run(());
    };
    view! {
        <Modal title=if which.is_some() { "Edit Group" } else { "New Group" } on_close=on_close>
            <form class="form" on:submit=save>
                <Field label="Name"><Text value=name on_input=Callback::new(move |v| name.set(v)) /></Field>
                <Field label="Inside">
                    <Select
                        value=Signal::derive(move || parent.get().map(|p| p.to_string()).unwrap_or_default())
                        options=parents
                        on_change=Callback::new(move |v: String| parent.set(Uuid::parse_str(&v).ok()))
                    />
                </Field>
                <Members people=people members=members empty="Nobody is in this group yet" />
                <Actions on_cancel=on_close />
            </form>
        </Modal>
    }
}
// }}}

// Members {{{
/// Who is in a group or has a tag: everyone as a card of face and name, a click putting them in
/// or taking them out, narrowed by what is typed
#[component]
fn Members(
    people: Memo<Vec<Person>>,
    members: RwSignal<HashSet<Uuid>>,
    empty: &'static str,
) -> impl IntoView {
    let typed = RwSignal::new(String::new());
    let shown = Memo::new(move |_| {
        typed.with(|typed| people.with(|all| crate::fuzzy::ranked(typed, all, |p| &p.name)))
    });
    let flip = move |id: Uuid| {
        members.update(|m| {
            if !m.remove(&id) {
                m.insert(id);
            }
        });
    };
    view! {
        <Block label="People">
            <input
                type="text"
                class="search"
                placeholder="Search people… (return picks the best match)"
                prop:value=move || typed.get()
                on:input=move |ev| typed.set(event_target_value(&ev))
                on:keydown=move |ev| {
                    if ev.key() == "Enter" {
                        ev.prevent_default();
                        if let Some(best) = shown.with(|s| s.first().map(|p| p.id)) {
                            flip(best);
                            typed.set(String::new());
                        }
                    }
                }
            />
            <ul class="pickcards">
                <For each=move || shown.get() key=|p| p.id children=move |p| {
                    let id = p.id;
                    let on = move || members.with(|m| m.contains(&id));
                    view! {
                        <li>
                            <button
                                type="button"
                                class="pickcard"
                                class:on=on
                                aria-pressed=move || on().to_string()
                                on:click=move |_| flip(id)
                            >
                                <Face id=id name=p.name.clone() size=30 />
                                <strong>{p.name.clone()}</strong>
                            </button>
                        </li>
                    }
                } />
            </ul>
            <p class="small">{move || match members.with(HashSet::len) {
                0 => empty.to_string(),
                1 => "1 picked".to_string(),
                n => format!("{n} picked"),
            }}</p>
            <Show when=move || shown.with(Vec::is_empty)>
                <p class="small warn">{move || if people.with(Vec::is_empty) { "No users available" } else { "Nobody matches" }}</p>
            </Show>
        </Block>
    }
}
// }}}

// TagForm {{{
#[component]
fn TagForm(
    which: Option<Uuid>,
    people: Memo<Vec<Person>>,
    tags: Memo<Vec<Group>>,
    on_close: Callback<()>,
) -> impl IntoView {
    let sync = use_sync();
    let existing =
        which.and_then(|id| tags.with_untracked(|t| t.iter().find(|t| t.id == id).cloned()));
    let name = RwSignal::new(
        existing
            .as_ref()
            .map(|t| t.name.clone())
            .unwrap_or_default(),
    );
    let had: HashSet<Uuid> = existing
        .as_ref()
        .map(|t| t.members.iter().copied().collect())
        .unwrap_or_default();
    let members = RwSignal::new(had.clone());
    // each person whose tags change, with the tag given or taken; the window may have closed
    let give = move |tag: Uuid, had: &HashSet<Uuid>, now: &HashSet<Uuid>| {
        let changed = now.symmetric_difference(had).copied().collect::<Vec<_>>();
        for user in changed {
            let tags = sync.tenant.with_untracked(|t| {
                let mut tags = t.as_ref()?.users().get(&user)?.tags().clone();
                if now.contains(&user) {
                    tags.insert(tag);
                } else {
                    tags.remove(&tag);
                }
                Some(tags)
            });
            let Some(tags) = tags else { continue };
            let patch = TenantLoginUserPatch {
                id: user,
                tags: Some(tags),
                ..Default::default()
            };
            sync.send(TenantUpdateType::User(Crud::Update(patch)));
        }
    };
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let typed = name.get_untracked().trim().to_string();
        if typed.is_empty() {
            return;
        }
        let now = members.get_untracked();
        match &existing {
            Some(old) => {
                if old.name != typed {
                    let patch = TagPatch {
                        id: old.id,
                        name: Some(typed),
                    };
                    sync.send(TenantUpdateType::Tag(Crud::Update(patch)));
                }
                give(old.id, &had, &now);
            }
            None => {
                let new = NewTag {
                    id: Uuid::nil(),
                    name: typed,
                };
                let none = HashSet::new();
                sync.send_then(TenantUpdateType::Tag(Crud::Add(new)), move |made| {
                    if let Some(Created::Item(tag)) = made {
                        give(tag, &none, &now);
                    }
                });
            }
        }
        on_close.run(());
    };
    view! {
        <Modal title=if which.is_some() { "Edit Tag" } else { "New Tag" } on_close=on_close>
            <form class="form" on:submit=save>
                <Field label="Name"><Text value=name on_input=Callback::new(move |v| name.set(v)) placeholder="Designer" /></Field>
                <Members people=people members=members empty="Nobody has this tag yet" />
                <Actions on_cancel=on_close />
            </form>
        </Modal>
    }
}
// }}}
