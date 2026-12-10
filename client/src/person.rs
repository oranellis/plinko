//! A person's details, bookings and hours, on the people page or in a window over any page.

// modules {{{
use chrono::{Datelike, Days, NaiveDate, Weekday};
use leptos::{html, prelude::*};
use plinko::{
    availability::{rule::DEFAULT_RULE, rule_set::RuleSet, workload::Workload},
    common::crud::Crud,
    multitenancy::{
        tenant_update::TenantUpdateType,
        user::{Role, TenantLoginUserPatch},
    },
};
use uuid::Uuid;

use crate::{
    format::{self, use_preferences},
    gantt::{draw::paint_pie, pen::Pen, scene::Load as PieLoad},
    icons::IconKind,
    keyscope::{Action, Binding, Table, doc},
    mine::{MyTask, use_tasks_of},
    nav::{Availability, PlanTab, Reveal, Route, navigate},
    people::{FormMode, PersonForm},
    popup::{Popup, use_open_popup},
    ui::{IconButton, KeyBadge, KeyLabel, Modal, use_sync, use_today},
    views::{ViewOptions, open_view},
};
// }}}

// constants {{{
/// Days the person view looks ahead, including today
pub const AHEAD: u64 = 14;
/// Weeks of hours shown, from the start of this week
const HOUR_WEEKS: u64 = 4;
/// Task lanes shown before the rest are summarised
const MOST_LANES: usize = 6;
/// Avatar colours, picked by user id
const FACES: [&str; 8] = [
    "#5b7fbf", "#4f9a78", "#b07a3c", "#9a5bb0", "#3f9aa6", "#b05b6e", "#7a8f3c", "#6b6bb8",
];
// }}}

// PersonWindow {{{
#[derive(Clone, Copy)]
pub struct PersonWindow(pub RwSignal<Option<Uuid>>);

/// The person whose face the pointer is on, named in the corner
#[derive(Clone, Copy)]
pub struct HoveredPerson(pub RwSignal<Option<Uuid>>);

pub fn provide_person_window() -> RwSignal<Option<Uuid>> {
    let open = RwSignal::new(None);
    provide_context(PersonWindow(open));
    provide_context(HoveredPerson(RwSignal::new(None)));
    open
}

/// Call while building a view; the callback can then run from a click
pub fn use_open_person() -> Callback<Uuid> {
    let open = expect_context::<PersonWindow>().0;
    Callback::new(move |id| open.set(Some(id)))
}

// }}}

const COLOURS: [&str; 10] = [
    "#4a90d9", "#7ed321", "#f5a623", "#d0021b", "#9b59b6", "#1abc9c", "#e67e22", "#2ecc71",
    "#e74c3c", "#3498db",
];
/// The pie's radius as the chart draws it, in a box with room for the ring of hours past eight
const PIE_RADIUS: f64 = 11.0;
const PIE_BOX: f64 = 34.0;

// colour_of {{{
pub fn colour_of(task: Uuid) -> &'static str {
    COLOURS[(task.as_u128() % COLOURS.len() as u128) as usize]
}
// }}}

// HourPie {{{
/// The pie of a day's hours, drawn by the chart's own code so it looks the same everywhere
#[component]
pub fn HourPie(load: PieLoad, #[prop(into)] title: String) -> impl IntoView {
    let canvas = NodeRef::<html::Canvas>::new();
    use wasm_bindgen::JsCast;
    Effect::new(move |_| {
        let Some(canvas) = canvas.get() else {
            return;
        };
        let ratio = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
        let pixels = (PIE_BOX * ratio).round() as u32;
        canvas.set_width(pixels);
        canvas.set_height(pixels);
        let Some(Ok(ctx)) = canvas
            .get_context("2d")
            .ok()
            .flatten()
            .map(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>())
        else {
            return;
        };
        let _ = ctx.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0);
        let pen = Pen::new(ctx);
        let middle = PIE_BOX / 2.0;
        paint_pie(&pen, (middle, middle), PIE_RADIUS, load);
    });
    view! {
        <canvas
            class="pie"
            node_ref=canvas
            style=format!("width:{PIE_BOX}px;height:{PIE_BOX}px")
            title=title
        ></canvas>
    }
}
// }}}

// helpers {{{
pub fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".to_string()
    } else {
        letters
    }
}

pub fn face_of(id: Uuid) -> &'static str {
    FACES[(id.as_u128() % FACES.len() as u128) as usize]
}

/// Hours booked and available on a day
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub day: NaiveDate,
    pub booked: u32,
    pub capacity: u8,
}

/// Includes hours booked on plans the viewer cannot see
pub fn use_load(who: Uuid, days: u64) -> Memo<Vec<Load>> {
    let sync = use_sync();
    let today = use_today();
    Memo::new(move |_| {
        let first = today.get();
        let last = first + Days::new(days.saturating_sub(1));
        sync.schedule.with(|schedule| {
            sync.tenant.with(|t| {
                let Some(user) = t.as_ref().and_then(|t| t.users().get(&who)) else {
                    return Vec::new();
                };
                let calendar = user.availability().calendar(first, last);
                let booked = schedule.as_ref().and_then(|(_, s)| s.users.get(&who));
                first
                    .iter_days()
                    .take_while(|d| *d <= last)
                    .map(|day| Load {
                        day,
                        booked: booked.map_or(0, |b| b.booked_on(day)),
                        capacity: calendar.on(day).map_or(0, |h| h.get()),
                    })
                    .collect()
            })
        })
    })
}

/// A short label for how booked the days are, and its tone class
pub fn busy(days: &[Load]) -> (String, &'static str) {
    let booked: u32 = days.iter().map(|d| d.booked).sum();
    let capacity: u32 = days.iter().map(|d| u32::from(d.capacity)).sum();
    if booked == 0 {
        return ("free".to_string(), "free");
    }
    if capacity == 0 {
        return ("booked with no hours".to_string(), "over");
    }
    let share = (f64::from(booked) / f64::from(capacity) * 100.0).round() as u32;
    let tone = match share {
        101.. => "over",
        85..=100 => "full",
        _ => "",
    };
    (format!("{share}% booked"), tone)
}

/// The task's days within `first..=last` as grid columns from 1, end exclusive
fn span(task: &MyTask, first: NaiveDate, last: NaiveDate) -> Option<(i64, i64)> {
    if task.end < first || task.start > last {
        return None;
    }
    let from = (task.start.max(first) - first).num_days() + 1;
    let to = (task.end.min(last) - first).num_days() + 2;
    Some((from, to))
}

/// Puts each span in the first lane where it leaves a free day either side, as the Gantt does.
/// Returns each span's lane and the number of lanes.
fn lanes(spans: &[(i64, i64)]) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|i| spans[*i]);
    let mut lane_ends: Vec<i64> = Vec::new();
    let mut lane_of = vec![0; spans.len()];
    for i in order {
        let (from, to) = spans[i];
        let lane = lane_ends
            .iter()
            .position(|end| from > *end)
            .unwrap_or(lane_ends.len());
        if lane == lane_ends.len() {
            lane_ends.push(to);
        } else {
            lane_ends[lane] = to;
        }
        lane_of[i] = lane;
    }
    (lane_of, lane_ends.len())
}

/// Runs of days with hours, as grid columns from 1, end exclusive
fn runs(hours: &[u32]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    for (i, h) in hours.iter().chain(std::iter::once(&0)).enumerate() {
        match (start, *h > 0) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                runs.push((s + 1, i + 1));
                start = None;
            }
            _ => {}
        }
    }
    runs
}

/// Hours on each day of the weeks shown, and whether a rule starts that day
pub fn hour_days(
    set: &RuleSet<Workload>,
    from: NaiveDate,
    count: u64,
) -> Vec<(NaiveDate, u8, bool)> {
    let to = from + Days::new(count - 1);
    let calendar = set.calendar(from, to);
    let starts: std::collections::HashSet<NaiveDate> = set
        .rules()
        .values()
        .filter(|r| *r.id() != DEFAULT_RULE)
        .map(|r| r.start_day())
        .collect();
    from.iter_days()
        .take_while(|d| *d <= to)
        .map(|d| {
            (
                d,
                calendar.on(d).map_or(0, |h| h.get()),
                starts.contains(&d),
            )
        })
        .collect()
}
// }}}

// Face {{{
#[component]
pub fn Face(
    id: Uuid,
    #[prop(into)] name: Signal<String>,
    /// Pixels
    #[prop(default = 28)]
    size: u32,
) -> impl IntoView {
    view! {
        <span
            class="face"
            style=format!("background:{};--size:{size}px", face_of(id))
            aria-hidden="true"
        >
            {move || initials(&name.get())}
        </span>
    }
}
// }}}

// FaceButton {{{
/// Names them in the corner while the pointer is on it, and opens their card
#[component]
pub fn FaceButton(
    id: Uuid,
    #[prop(into)] name: String,
    #[prop(default = 28)] size: u32,
    /// Named on hover but not opened, as in a window their card would open behind
    #[prop(optional)]
    still: bool,
    /// Left out of the tab order, for faces the arrows move between
    #[prop(optional)]
    untabbed: bool,
) -> impl IntoView {
    let open = use_open_person();
    let hovered = expect_context::<HoveredPerson>().0;
    let gone = move || {
        hovered.try_update(|h| {
            if *h == Some(id) {
                *h = None;
            }
        });
    };
    on_cleanup(gone);
    let label = name.clone();
    view! {
        <button
            type="button"
            class="facebtn"
            aria-label=label
            class:still=still
            data-user=id.to_string()
            tabindex=if still || untabbed { "-1" } else { "0" }
            on:click=move |ev| {
                ev.stop_propagation();
                if !still {
                    open.run(id);
                }
            }
            on:pointerenter=move |_| hovered.set(Some(id))
            on:pointerleave=move |_| gone()
        >
            <Face id=id name=name size=size />
        </button>
    }
}

// }}}

// HoverCard {{{
/// The name of the person whose face the pointer is on, in the bottom left corner
#[component]
pub fn HoverCard() -> impl IntoView {
    let hovered = expect_context::<HoveredPerson>().0;
    let sync = use_sync();
    move || {
        let id = hovered.get()?;
        let (name, tags) = sync.tenant.with(|t| {
            let t = t.as_ref()?;
            let user = t.users().get(&id)?;
            let mut tags: Vec<String> = user
                .tags()
                .iter()
                .filter_map(|tag| Some(t.tags().get(tag)?.name().to_string()))
                .collect();
            tags.sort();
            Some((user.name().to_string(), tags))
        })?;
        Some(view! {
            <div class="hovercard" aria-hidden="true">
                <Face id=id name=name.clone() size=32 />
                <div>
                    <strong>{name}</strong>
                    {(!tags.is_empty()).then(|| view! { <span class="small">{tags.join(", ")}</span> })}
                </div>
            </div>
        })
    }
}

// }}}

// PersonButton {{{
#[component]
pub fn PersonButton(id: Uuid, #[prop(into)] name: String) -> impl IntoView {
    let open = use_open_person();
    let title = format!("About {name}");
    view! {
        <button
            type="button"
            class="person-link"
            title=title
            on:click=move |ev| {
                ev.stop_propagation();
                open.run(id);
            }
        >
            {name}
        </button>
    }
}
// }}}

// PersonView {{{
#[derive(Clone, Copy)]
pub struct PersonKeys {
    who: Uuid,
    sync: crate::sync::Sync,
    editing: RwSignal<Option<FormMode>>,
    removing: RwSignal<bool>,
    close: Callback<()>,
    open_popup: Callback<Popup>,
}

impl PersonKeys {
    /// Whether it is you, and whether you are an admin
    fn you(&self) -> (bool, bool) {
        self.sync
            .me
            .with_untracked(|m| m.as_ref().map(|m| (m.id == self.who, m.admin)))
            .unwrap_or_default()
    }
}

pub static PERSON_KEYS: Table<PersonKeys> = Table {
    name: "A person",
    rows: &[
        Binding {
            keys: &["e"],
            also: &[],
            about: "Edit their details, or for you, your preferences",
            action: Action::Run(|k, _| match k.you() {
                (true, _) => {
                    navigate(Route::Preferences);
                    k.close.run(());
                    true
                }
                (false, true) => {
                    k.editing.set(Some(FormMode::Details));
                    true
                }
                _ => false,
            }),
            inherit: false,
        },
        Binding {
            keys: &["p"],
            also: &[],
            about: "Set their password (an admin)",
            action: Action::Run(|k, _| {
                let may = k.you() == (false, true);
                if may {
                    k.editing.set(Some(FormMode::Password));
                }
                may
            }),
            inherit: false,
        },
        Binding {
            keys: &["h"],
            also: &[],
            about: "Edit their hours, yours, or as an admin anyone's",
            action: Action::Run(|k, _| {
                let (you, admin) = k.you();
                if you || admin {
                    k.open_popup.run(Popup::Hours(Availability::User(k.who)));
                }
                you || admin
            }),
            inherit: false,
        },
        Binding {
            keys: &["delete"],
            also: &[],
            about: "Remove them, pressed twice (an admin)",
            action: Action::Run(|k, _| {
                if k.you() != (false, true) {
                    return false;
                }
                if !k.removing.get_untracked() {
                    k.removing.set(true);
                } else {
                    k.sync.send(TenantUpdateType::User(Crud::Remove(k.who)));
                    k.close.run(());
                }
                true
            }),
            inherit: false,
        },
        doc(&["escape"], "Close it"),
    ],
    parent: None,
    leave: None,
};

#[component]
pub fn PersonView(
    who: Uuid,
    /// Set when shown in a window, which it closes
    #[prop(optional)]
    on_close: Option<Callback<()>>,
) -> impl IntoView {
    let sync = use_sync();
    let me = move || sync.me.with(|m| m.as_ref().map(|m| (m.id, m.admin)));
    let yours = move || me().is_some_and(|(id, _)| id == who);
    let admin = move || me().is_some_and(|(_, admin)| admin);
    let can_edit = move || yours() || admin();
    let profile = Memo::new(move |_| {
        sync.tenant.with(|t| {
            let t = t.as_ref()?;
            let u = t.users().get(&who)?;
            let mut groups: Vec<String> = t
                .user_groups()
                .values()
                .filter(|g| g.users().contains(&who))
                .map(|g| g.name().to_string())
                .collect();
            groups.sort();
            Some((
                u.name().to_string(),
                u.email().to_string(),
                u.role() == Role::Admin,
                groups,
            ))
        })
    });
    let name = Signal::derive(move || {
        profile
            .with(|p| p.as_ref().map(|p| p.0.clone()))
            .unwrap_or_default()
    });
    let editing = RwSignal::new(None::<FormMode>);
    let removing = RwSignal::new(false);
    // its keys are the window's; on the people page the page has its own
    if let Some(close) = on_close {
        let keys = PersonKeys {
            who,
            sync,
            editing,
            removing,
            close,
            open_popup: use_open_popup(),
        };
        crate::keyscope::listen_page(keys, |_| Some(&PERSON_KEYS));
    }
    let windowed = on_close.is_some();
    view! {
        <Show when=move || profile.with(Option::is_some) fallback=|| view! { <p class="small">"This person is no longer here."</p> }>
            <div class="person" class:inwindow=on_close.is_some()>
                <header class="person-head">
                    <Face id=who name=name size=48 />
                    <div class="person-names">
                        <div class="person-title">
                            <strong>{name}</strong>
                            {move || profile.with(|p| p.as_ref().is_some_and(|p| p.2)).then(|| view! { <span class="rolebadge">"admin"</span> })}
                        </div>
                        <span class="small">{move || profile.with(|p| p.as_ref().map(|p| p.1.clone()))}</span>
                        <div class="chips">
                            {move || profile.with(|p| p.as_ref().map(|p| p.3.clone())).unwrap_or_default().into_iter().map(|g| view! {
                                <span class="chip">{g}</span>
                            }).collect_view()}
                        </div>
                    </div>
                    {move || (yours() && on_close.is_none()).then(|| view! {
                        <a class="quiet" href=Route::Preferences.path()>"Preferences ›"</a>
                    })}
                    {on_close.map(|close| view! { <IconButton kind=IconKind::Close label="Close" on_click=close /> })}
                </header>
                <Booked who=who />
                <HoursStrip who=who editable=Signal::derive(can_edit) keyed=windowed />
                <TagsPart who=who admin=Signal::derive(admin) />
                // your own details are in your preferences, so the card at the top of the people
                // page has nothing to add, and your window points there
                <Show when=move || can_edit() && !(yours() && on_close.is_none())>
                    <footer class="person-actions">
                        {move || if yours() {
                            view! {
                                <button type="button" on:click=move |_| navigate(Route::Preferences)><KeyLabel text="Preferences" key='e' /></button>
                            }.into_any()
                        } else {
                            view! {
                                <button type="button" on:click=move |_| editing.set(Some(FormMode::Details))><KeyLabel text="Edit details" key='E' /></button>
                            }.into_any()
                        }}
                        <Show when=move || admin() && !yours()>
                            <button type="button" on:click=move |_| editing.set(Some(FormMode::Password))><KeyLabel text="Set password" key='p' /></button>
                            <button
                                type="button"
                                class="danger"
                                on:click=move |_| {
                                    if !removing.get_untracked() {
                                        removing.set(true);
                                        return;
                                    }
                                    sync.send(TenantUpdateType::User(Crud::Remove(who)));
                                    if let Some(close) = on_close {
                                        close.run(());
                                    }
                                }
                                on:mouseleave=move |_| removing.set(false)
                            >
                                {move || if removing.get() { "Click again to remove" } else { "Remove" }}
                                {windowed.then(|| view! { <KeyBadge key="delete" of=&PERSON_KEYS /> })}
                            </button>
                        </Show>
                    </footer>
                </Show>
            </div>
            {move || editing.get().map(|mode| view! {
                <PersonForm which=Some(who) mode=mode on_close=Callback::new(move |()| editing.set(None)) />
            })}
        </Show>
    }
}
// }}}

// TagsPart {{{
/// What they can do. An admin gives and takes tags with a click, everyone sees those they have.
#[component]
fn TagsPart(who: Uuid, admin: Signal<bool>) -> impl IntoView {
    let sync = use_sync();
    let tags = Memo::new(move |_| {
        sync.tenant
            .with(|t| {
                let t = t.as_ref()?;
                let held = t.users().get(&who)?.tags();
                let mut all: Vec<(Uuid, String, bool)> = t
                    .tags()
                    .iter()
                    .map(|(id, tag)| (*id, tag.name().to_string(), held.contains(id)))
                    .collect();
                all.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
                Some(all)
            })
            .unwrap_or_default()
    });
    let shown = Memo::new(move |_| {
        let everything = admin.get();
        tags.get()
            .into_iter()
            .filter(|t| everything || t.2)
            .collect::<Vec<_>>()
    });
    let toggle = move |tag: Uuid| {
        let next = sync.tenant.with_untracked(|t| {
            let mut held = t.as_ref()?.users().get(&who)?.tags().clone();
            if !held.remove(&tag) {
                held.insert(tag);
            }
            Some(held)
        });
        let Some(next) = next else { return };
        let patch = TenantLoginUserPatch {
            id: who,
            tags: Some(next),
            ..Default::default()
        };
        sync.send(TenantUpdateType::User(Crud::Update(patch)));
    };
    view! {
        <Show when=move || admin.get() || shown.with(|s| !s.is_empty())>
            <section class="person-part">
                <div class="person-part-head">
                    <h3>{move || if admin.get() { "Tags (click to give or take)" } else { "Tags" }}</h3>
                </div>
                <div class="chips tagchips">
                    {move || shown.get().into_iter().map(|(id, name, on)| view! {
                        <button
                            type="button"
                            class="chip"
                            class:on=on
                            disabled=move || !admin.get()
                            on:click=move |_| toggle(id)
                        >{name}</button>
                    }).collect_view()}
                    <Show when=move || shown.with(Vec::is_empty)>
                        <span class="small">"No tags yet. Make them on the People page."</span>
                    </Show>
                </div>
            </section>
        </Show>
    }
}
// }}}

// Booked {{{
#[component]
fn Booked(who: Uuid) -> impl IntoView {
    let sync = use_sync();
    let yours = move || sync.me.with(|m| m.as_ref().map(|m| m.id)) == Some(who);
    let load = use_load(who, AHEAD);
    let tasks = use_tasks_of(Some(who));
    let today = use_today();
    let reveal = expect_context::<Reveal>().0;
    let shown = Memo::new(move |_| {
        let first = today.get();
        let last = first + Days::new(AHEAD - 1);
        tasks.with(|t| {
            t.iter()
                .filter_map(|t| Some((t.clone(), span(t, first, last)?)))
                .collect::<Vec<_>>()
        })
    });
    // hours booked on plans not visible here
    let unseen = Memo::new(move |_| {
        let visible_hours = |day: NaiveDate| -> u32 {
            tasks.with(|t| {
                t.iter()
                    .map(|t| u32::from(t.days.get(&day).copied().unwrap_or(0)))
                    .sum()
            })
        };
        load.with(|l| {
            l.iter()
                .map(|d| d.booked.saturating_sub(visible_hours(d.day)))
                .collect::<Vec<_>>()
        })
    });
    let summary = Memo::new(move |_| load.with(|l| busy(l)));
    let nothing = move || shown.with(Vec::is_empty) && unseen.with(|o| o.iter().all(|h| *h == 0));
    view! {
        <section class="person-part">
            <div class="person-part-head">
                <h3>"Next two weeks"</h3>
                <span class=move || format!("busy {}", summary.get().1)>{move || summary.get().0}</span>
            </div>
            // a grid column per day; tasks packed into lanes
            <div class="nextdays" style=format!("--days:{AHEAD}") class:none=nothing>
                <div class="brow">
                    {move || load.get().into_iter().enumerate().map(|(i, d)| {
                        let weekend = matches!(d.day.weekday(), Weekday::Sat | Weekday::Sun);
                        view! {
                            <span class="bday" class:off=weekend class:today=i == 0 style=format!("grid-column:{}", i + 1) title=format::day(d.day)>
                                {format::weekday(d.day).chars().next().unwrap_or(' ').to_string()}
                            </span>
                        }
                    }).collect_view()}
                </div>
                <div class="brow pies">
                    {move || load.get().into_iter().zip(unseen.get()).enumerate().map(|(i, (d, unseen))| {
                        let pie = PieLoad { booked: d.booked, shown: d.booked - unseen, capacity: d.capacity };
                        view! {
                            <span class="bpie" style=format!("grid-column:{}", i + 1)>
                                {(d.booked > 0).then(|| view! {
                                    <HourPie load=pie title=format!("{}: {} of {} hours booked", format::day(d.day), d.booked, d.capacity) />
                                })}
                            </span>
                        }
                    }).collect_view()}
                </div>
                {move || {
                    let rows = shown.get();
                    let spans: Vec<(i64, i64)> = rows.iter().map(|(_, s)| *s).collect();
                    let (lane_of, count) = lanes(&spans);
                    let hidden = lane_of.iter().filter(|l| **l >= MOST_LANES).count();
                    let mut bars: Vec<Vec<AnyView>> = (0..count.min(MOST_LANES)).map(|_| Vec::new()).collect();
                    for ((task, (from, to)), lane) in rows.into_iter().zip(lane_of) {
                        let Some(lane) = bars.get_mut(lane) else { continue };
                        let (plan, id) = (task.plan, task.task);
                        let go = move |_| {
                            reveal.set(Some((plan, id)));
                            navigate(Route::Plan(crate::nav::Viewed::One(plan), PlanTab::Gantt, None));
                        };
                        lane.push(view! {
                            <button
                                type="button"
                                class="bbar"
                                aria-label=task.name.clone()
                                title=format!("{} · {}\n{} to {}", task.name, task.plan_name, format::day(task.start), format::day(task.end))
                                style=format!("grid-column:{} / {};background:{}", from, to, colour_of(id))
                                on:click=go
                            ></button>
                        }.into_any());
                    }
                    let rows = bars.into_iter().map(|lane| view! { <div class="brow">{lane}</div> }).collect_view();
                    let more = (hidden > 0).then(|| view! {
                        <div class="brow"><span class="bmore">{format!("and {hidden} more…")}</span></div>
                    });
                    (rows, more)
                }}
                {move || {
                    let runs = runs(&unseen.get());
                    (!runs.is_empty()).then(|| view! {
                        <div class="brow">
                            {runs.into_iter().map(|(from, to)| view! {
                                <span class="bbar ghost" title="Other work, on plans you are not in" style=format!("grid-column:{} / {}", from, to)></span>
                            }).collect_view()}
                        </div>
                    })
                }}
            </div>
            <Show when=nothing>
                <p class="small">"Nothing booked in the next two weeks."</p>
            </Show>
            // their tasks on every plan: yours alone, or everyone's split by person
            <button type="button" class="quiet more-link" on:click=move |_| {
                let mine = yours();
                open_view(ViewOptions { mine, split: !mine, ..Default::default() });
                navigate(Route::Plan(crate::nav::Viewed::All, crate::nav::PlanTab::Gantt, None));
            }>{move || if yours() { "My Tasks ›" } else { "Their Tasks ›" }}</button>
        </section>
    }
}
// }}}

// HoursStrip {{{
#[component]
fn HoursStrip(
    who: Uuid,
    editable: Signal<bool>,
    /// Whether h opens them, as it does in a person's window
    keyed: bool,
) -> impl IntoView {
    let open_popup = use_open_popup();
    let sync = use_sync();
    let today = use_today();
    // the same days and columns as the two weeks booked above
    let days = Memo::new(move |_| {
        let from = today.get();
        sync.tenant.with(|t| {
            t.as_ref()
                .and_then(|t| t.users().get(&who))
                .map(|u| hour_days(u.availability(), from, AHEAD))
                .unwrap_or_default()
        })
    });
    view! {
        <section class="person-part">
            <div class="person-part-head">
                <h3>{move || if editable.get() { "Hours (click to edit)" } else { "Hours" }}</h3>
                <span class="busy">{move || {
                    let total: u32 = days.with(|d| d.iter().map(|(_, h, _)| u32::from(*h)).sum());
                    format!("{total} h in the next two weeks")
                }}</span>
            </div>
            // the whole row opens the hours to edit, for whoever may change them
            <button
                type="button"
                class="brow hourstrip"
                class:editable=move || editable.get()
                disabled=move || !editable.get()
                style=format!("--days:{AHEAD}")
                title=move || if editable.get() { "Edit the hours" } else { "" }
                on:click=move |_| open_popup.run(Popup::Hours(Availability::User(who)))
            >
                {keyed.then(|| view! { <KeyBadge key="h" of=&PERSON_KEYS lit=editable /> })}
                {move || days.get().into_iter().enumerate().map(|(i, (d, hours, rule))| {
                    let weekend = matches!(d.weekday(), Weekday::Sat | Weekday::Sun);
                    view! {
                        <span
                            class=format!(
                                "hday{}{}{}{}",
                                if i == 0 { " today" } else { "" },
                                if weekend { " off" } else { "" },
                                if rule { " marked" } else { "" },
                                if hours > 0 { " hashours" } else { "" },
                            )
                            style=format!("grid-column:{};--shade:{}", i + 1, f64::from(hours) / 8.0)
                            title=format!("{}: {hours} h", format::day(d))
                        >
                            {if d.day() == 1 { format!("{} {}", d.day(), format::month(d)) } else { d.day().to_string() }}
                        </span>
                    }
                }).collect_view()}
            </button>
        </section>
    }
}

#[component]
pub fn HourCells(
    #[prop(into)] days: Signal<Vec<(NaiveDate, u8, bool)>>,
    today: Memo<NaiveDate>,
) -> impl IntoView {
    let week_start = use_preferences().week_start;
    view! {
        <div class="hourcells">
            {move || week_start.get().weekdays().into_iter().map(|w| view! {
                <span class="hhead">{w.chars().next().unwrap_or(' ').to_string()}</span>
            }).collect_view()}
            {move || days.get().into_iter().map(|(d, hours, rule)| view! {
                <span
                    class=format!(
                        "hcell{}{}{}",
                        if d == today.get() { " today" } else { "" },
                        if rule { " marked" } else { "" },
                        if hours > 0 { " worked" } else { "" },
                    )
                    style=format!("--shade:{}", f64::from(hours) / 8.0)
                    title=format!("{}: {hours} h", format::day(d))
                >
                    {if d.day() == 1 { format!("{} {}", d.day(), format::month(d)) } else { d.day().to_string() }}
                </span>
            }).collect_view()}
        </div>
    }
}

pub fn hours_from(set: &RuleSet<Workload>, from: NaiveDate) -> Vec<(NaiveDate, u8, bool)> {
    hour_days(set, from, HOUR_WEEKS * 7)
}
// }}}

// PersonWindowView {{{
#[component]
pub fn PersonWindowView() -> impl IntoView {
    let open = expect_context::<PersonWindow>().0;
    let close = Callback::new(move |()| open.set(None));
    let sync = use_sync();
    move || {
        open.get().map(|who| {
            let title = Signal::derive(move || {
                sync.tenant
                    .with(|t| {
                        t.as_ref()
                            .and_then(|t| t.users().get(&who))
                            .map(|u| u.name().to_string())
                    })
                    .unwrap_or_default()
            });
            view! {
                <Modal title=title on_close=close bare=true>
                    <PersonView who=who on_close=close />
                </Modal>
            }
        })
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2024, 3, day).unwrap()
    }

    fn load(booked: u32, capacity: u8) -> Load {
        Load {
            day: d(1),
            booked,
            capacity,
        }
    }

    #[test]
    fn initials_are_the_first_two_words() {
        assert_eq!(initials("ana brook"), "AB");
        assert_eq!(initials("Jo"), "J");
        assert_eq!(initials("Mary Ann Smith"), "MA");
        assert_eq!(initials("  "), "?");
    }

    #[test]
    fn how_booked_is_said() {
        assert_eq!(busy(&[load(0, 8)]).0, "free");
        assert_eq!(
            busy(&[load(4, 8), load(4, 8)]),
            ("50% booked".to_string(), "")
        );
        assert_eq!(busy(&[load(8, 8)]).1, "full");
        assert_eq!(busy(&[load(9, 8)]).1, "over");
        assert_eq!(busy(&[load(2, 0)]).1, "over");
    }

    #[test]
    fn tasks_share_lanes_with_a_day_either_side() {
        // 1-3 and 5-6 leave day 4 empty so share; 4-5 would touch 1-3, so goes under
        assert_eq!(lanes(&[(1, 4), (5, 7), (4, 6)]), (vec![0, 0, 1], 2));
        assert_eq!(lanes(&[(1, 4), (4, 6)]), (vec![0, 1], 2));
        assert_eq!(lanes(&[]), (vec![], 0));
    }

    #[test]
    fn runs_are_the_days_with_something_on() {
        assert_eq!(runs(&[0, 2, 3, 0, 0, 1]), vec![(2, 4), (6, 7)]);
        assert_eq!(runs(&[0, 0]), vec![]);
        assert_eq!(runs(&[1]), vec![(1, 2)]);
    }

    #[test]
    fn a_task_spans_the_days_it_has_shown() {
        let task = |start, end| MyTask {
            plan: Default::default(),
            plan_name: String::new(),
            task: Uuid::nil(),
            name: String::new(),
            status: plinko::planner::items::task::Status::NotStarted,
            start: d(start),
            end: d(end),
            duration: 0,
            days: Default::default(),
        };
        assert_eq!(span(&task(1, 3), d(2), d(10)), Some((1, 3)));
        assert_eq!(span(&task(4, 20), d(2), d(10)), Some((3, 10)));
        assert_eq!(span(&task(11, 20), d(2), d(10)), None);
    }
}
// }}}
