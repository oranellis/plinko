//! A spec's lifecycle: the events in order, each event's page with its review set, and the strip
//! that comes in over the requirements to show where the spec is in it.

// modules {{{
use leptos::prelude::*;
use plinko::{
    common::{crud::Crud, short_id::ShortId},
    requirements::{
        spec::{Member, Spec, State},
        timeline::{
            Checked, Decision, Event, EventPatch, EventUpdate, Frozen, NewEvent, NewReviewItem,
            Outcome, ReviewItem, ReviewKind, ReviewPatch,
        },
        update::SpecUpdate,
    },
};
use uuid::Uuid;

use crate::{
    nav::{Route, SpecTab, navigate},
    spec::{blocks::LinksBlock, history::hex, markdown::DocumentEditor, settings::send},
    ui::{Choice, Picker, Segmented, use_sync},
};
// }}}

// helpers {{{
/// The icons an event can have, by name and glyph
pub const ICONS: [(&str, &str); 6] = [
    ("review", "◆"),
    ("baseline", "❄"),
    ("flag", "⚑"),
    ("change", "✎"),
    ("star", "★"),
    ("dot", "●"),
];

pub fn glyph(icon: &str) -> &'static str {
    ICONS
        .iter()
        .find(|(name, _)| *name == icon)
        .map_or("●", |(_, glyph)| glyph)
}

fn event_update(spec: ShortId, update: EventUpdate) {
    send(spec, SpecUpdate::Event(update));
}

/// Whether you edit the whole spec, and whether you edit any of it
fn use_rights(spec: ShortId) -> (Memo<bool>, Memo<bool>) {
    let sync = use_sync();
    let rights = move |any: bool| {
        Memo::new(move |_| {
            let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
            let Some(me) = me else {
                return false;
            };
            sync.tenant
                .with(|t| {
                    let t = t.as_ref()?;
                    let s = t.specs().get(&spec)?;
                    Some(match any {
                        true => t.edits_any_of(s, &me),
                        false => t.edits_spec(s, &me),
                    })
                })
                .unwrap_or(false)
        })
    };
    (rights(false), rights(true))
}

fn use_spec(spec: ShortId) -> Memo<Option<Spec>> {
    let sync = use_sync();
    Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref()?.specs().get(&spec).cloned())
    })
}

/// A staged edit in words, with the names of things as `ahead` has them
pub fn describe_update(ahead: &Spec, before: &Spec, update: &SpecUpdate) -> String {
    let requirement = |id: &Uuid| {
        ahead
            .requirements()
            .get(id)
            .or_else(|| before.requirements().get(id))
            .map_or("a requirement".to_string(), |r| r.key().to_string())
    };
    let group = |id: &Uuid| {
        ahead
            .groups()
            .get(id)
            .or_else(|| before.groups().get(id))
            .map_or("a group".to_string(), |g| format!("group {}", g.name()))
    };
    let member = |m: &Member| match m {
        Member::Requirement(id) => requirement(id),
        Member::Group(id) => group(id),
    };
    match update {
        SpecUpdate::Requirement(Crud::Add(new)) => {
            format!("Adds {}: {}", requirement(&new.id), new.statement)
        }
        SpecUpdate::Requirement(Crud::Update(p)) => {
            let mut what = Vec::new();
            if let Some(statement) = &p.statement {
                what.push(format!("its statement to “{statement}”"));
            }
            if p.document.is_some() {
                what.push("its document".to_string());
            }
            if p.owner.is_some() {
                what.push("its owner".to_string());
            }
            if p.links.is_some() {
                what.push("its links".to_string());
            }
            if p.info.is_some() {
                what.push("its information".to_string());
            }
            format!("Changes {} {}", requirement(&p.id), what.join(", "))
        }
        SpecUpdate::Requirement(Crud::Remove(id)) => format!("Deletes {}", requirement(id)),
        SpecUpdate::Group(Crud::Add(new)) => format!("Adds group {}", new.name),
        SpecUpdate::Group(Crud::Update(p)) => match &p.name {
            Some(name) => format!("Renames {} to {name}", group(&p.id)),
            None => format!("Changes {}", group(&p.id)),
        },
        SpecUpdate::Group(Crud::Remove(id)) => format!("Deletes {}", group(id)),
        SpecUpdate::Move { items, .. } => format!(
            "Moves {}",
            items.iter().map(member).collect::<Vec<_>>().join(", ")
        ),
        _ => "Changes the spec".to_string(),
    }
}

/// A staged change in words, and how it stands: met by another change, or lost
fn describe_change(spec: &Spec, change: Uuid) -> (String, Option<String>) {
    let staged = spec
        .events()
        .iter()
        .flat_map(|e| e.staged())
        .find(|s| s.id == change);
    let Some(staged) = staged else {
        return ("A change taken off".to_string(), None);
    };
    let projection = spec.projected(None);
    let what = describe_update(&projection.spec, spec, &staged.update);
    let stands = match staged.outcome {
        Some(Outcome::Made) => Some("Made".to_string()),
        Some(Outcome::Rejected) => Some("Not made".to_string()),
        Some(Outcome::Lost) => Some("Lost: what it changed was deleted first".to_string()),
        None if projection.lost.contains(&change) => {
            Some("⚠ It can no longer be made: what it changes is deleted first".to_string())
        }
        None if projection.met.iter().any(|(id, _)| *id == change) => {
            Some("⚠ Another change has met it since it was staged".to_string())
        }
        None => None,
    };
    (what, stands)
}

/// What an item of a review set is of, and how it stands now
fn describe(spec: &Spec, kind: ReviewKind) -> (String, Option<String>) {
    let level = |id| {
        spec.level(id)
            .map_or("a deleted level", |l| l.name())
            .to_string()
    };
    let group = |id| {
        spec.groups()
            .get(&id)
            .map_or("a deleted group", |g| g.name())
            .to_string()
    };
    let satisfaction = spec.satisfaction();
    let count = |ids: Vec<Uuid>| {
        let open: Vec<Uuid> = ids
            .into_iter()
            .filter(|id| {
                spec.requirements()
                    .get(id)
                    .is_some_and(|r| r.state() != State::Dropped)
            })
            .collect();
        let done = open
            .iter()
            .filter(|id| satisfaction.get(id).is_some_and(|s| s.satisfied))
            .count();
        format!("{done} of {} satisfied", open.len())
    };
    match kind {
        ReviewKind::Change(change) => describe_change(spec, change),
        ReviewKind::Satisfied(Checked::Requirement(id)) => {
            let r = spec.requirements().get(&id);
            let name = r.map_or("A deleted requirement".to_string(), |r| {
                format!("{} {}", r.key(), r.statement())
            });
            let now = satisfaction.get(&id).map(|s| match s.satisfied {
                true => "Satisfied".to_string(),
                false => "Not satisfied".to_string(),
            });
            (format!("Satisfied: {name}"), now)
        }
        ReviewKind::Satisfied(Checked::Group(id)) => (
            format!("Satisfied: everything in {}", group(id)),
            Some(count(spec.requirements_in(id))),
        ),
        ReviewKind::Satisfied(Checked::Level(id)) => {
            let ids = spec
                .requirements()
                .values()
                .filter(|r| r.place().level == id)
                .map(|r| r.id())
                .collect();
            (
                format!("Satisfied: every requirement of {}", level(id)),
                Some(count(ids)),
            )
        }
        ReviewKind::Baseline(Frozen::Level(id)) => (format!("Baseline: {}", level(id)), None),
        ReviewKind::Baseline(Frozen::Group(id)) => (format!("Baseline: {}", group(id)), None),
    }
}

/// Why an event cannot be completed yet, if it cannot
fn blocked(spec: &Spec, event: &Event) -> Option<&'static str> {
    if event.completed().is_some() {
        return Some("It is completed.");
    }
    let at = spec.events().iter().position(|e| e.id() == event.id())?;
    if spec.events()[..at].iter().any(|e| e.completed().is_none()) {
        return Some("An earlier event is still open; events are completed in order.");
    }
    if event.items().iter().any(|i| i.decision.is_none()) {
        return Some("Every item of the review needs a decision first.");
    }
    None
}

fn day(day: chrono::NaiveDate) -> String {
    day.format("%e %b %Y").to_string()
}
// }}}

// TimelinePage {{{
/// The Timeline tab: the events in order, or one event's page
#[component]
pub fn TimelinePage(spec: ShortId, #[prop(into)] event: Signal<Option<Uuid>>) -> impl IntoView {
    view! {
        {move || match event.get() {
            Some(id) => view! { <EventPage spec=spec id=id /> }.into_any(),
            None => view! { <EventList spec=spec /> }.into_any(),
        }}
    }
}

#[component]
fn EventList(spec: ShortId) -> impl IntoView {
    let data = use_spec(spec);
    let (whole, _) = use_rights(spec);
    let events = Memo::new(move |_| {
        data.with(|d| d.as_ref().map(|d| d.events().to_vec()))
            .unwrap_or_default()
    });
    let typed = RwSignal::new(String::new());
    let add = move || {
        let name = typed.get_untracked();
        if name.trim().is_empty() {
            return;
        }
        let last = events.with_untracked(|e| e.last().map(Event::id));
        event_update(
            spec,
            EventUpdate::Add(NewEvent {
                id: Uuid::new_v4(),
                name,
                icon: "review".to_string(),
                after: last,
                amends: None,
            }),
        );
        typed.set(String::new());
    };
    view! {
        <div class="people eventlist">
            <section>
                <h2>"The Lifecycle"</h2>
                <p class="small">
                    "Reviews and baselines, in the order they happen, as SRR, PDR, CDR. Each is completed "
                    "on its own page, in order, once its review set is decided."
                </p>
                <Show when=move || events.with(Vec::is_empty)>
                    <p class="small">"No events yet."</p>
                </Show>
                <ol class="events">
                    <For each=move || events.get().into_iter().enumerate() key=|(i, e)| (*i, crate::ui::hashed(&format!("{e:?}"))) children=move |(at, e)| {
                        let id = e.id();
                        let open = e.completed().is_none();
                        let href = Route::Spec(spec, SpecTab::Timeline, Some(id)).path();
                        let neighbours = move || events.with_untracked(|all| {
                            let up = (at >= 1).then(|| at.checked_sub(2).map(|i| all[i].id()));
                            let down = all.get(at + 1).map(Event::id);
                            (up, down)
                        });
                        let first_open = move || events.with(|all| all.iter().position(|e| e.completed().is_none()));
                        view! {
                            <li class="eventrow" class:done=!open>
                                <span class="eventglyph">{glyph(e.icon())}</span>
                                <a href=href>{e.name().to_string()}</a>
                                {e.amends().map(|_| view! { <span class="small">"amendment"</span> })}
                                <span class="small">{match (e.completed(), e.target()) {
                                    (Some(c), _) => format!("Completed {}", day(c.day)),
                                    (None, Some(t)) => format!("Target {}", day(t)),
                                    (None, None) => String::new(),
                                }}</span>
                                <span class="small">{format!("{} items", e.items().len())}</span>
                                <Show when=move || whole.get() && open>
                                    <button type="button" class="plain" title="Earlier" disabled=move || first_open() == Some(at) on:click=move |_| {
                                        if let (Some(after), _) = neighbours() {
                                            event_update(spec, EventUpdate::Update(EventPatch { id, after: Some(after), ..Default::default() }));
                                        }
                                    }>"↑"</button>
                                    <button type="button" class="plain" title="Later" on:click=move |_| {
                                        if let (_, Some(after)) = neighbours() {
                                            event_update(spec, EventUpdate::Update(EventPatch { id, after: Some(Some(after)), ..Default::default() }));
                                        }
                                    }>"↓"</button>
                                    <button type="button" class="plain" title="Delete the event" on:click=move |_| event_update(spec, EventUpdate::Remove(id))>"✕"</button>
                                </Show>
                            </li>
                        }
                    } />
                </ol>
                <Show when=move || whole.get()>
                    <div class="row">
                        <input
                            type="text"
                            placeholder="New event, as Preliminary Design Review"
                            prop:value=move || typed.get()
                            on:input=move |ev| typed.set(event_target_value(&ev))
                            on:keydown=move |ev| if ev.key() == "Enter" { ev.prevent_default(); add(); }
                        />
                        <button type="button" on:click=move |_| add()>"Add Event"</button>
                    </div>
                </Show>
            </section>
        </div>
    }
}
// }}}

// EventPage {{{
#[component]
fn EventPage(spec: ShortId, id: Uuid) -> impl IntoView {
    let sync = use_sync();
    let data = use_spec(spec);
    let (whole, any) = use_rights(spec);
    let event = Memo::new(move |_| data.with(|d| d.as_ref()?.event(id).cloned()));
    let open =
        Memo::new(move |_| event.with(|e| e.as_ref().is_some_and(|e| e.completed().is_none())));
    let editable = Signal::derive(move || whole.get() && open.get());
    let patch = move |f: Box<dyn FnOnce(&mut EventPatch)>| {
        let mut patch = EventPatch {
            id,
            ..Default::default()
        };
        f(&mut patch);
        event_update(spec, EventUpdate::Update(patch));
    };
    let name = RwSignal::new(
        event
            .get_untracked()
            .map(|e| e.name().to_string())
            .unwrap_or_default(),
    );
    let reason = Memo::new(move |_| {
        data.with(|d| {
            let d = d.as_ref()?;
            blocked(d, d.event(id)?)
        })
    });
    // the latest completed event, which an amendment can follow
    let amendable = Memo::new(move |_| {
        data.with(|d| {
            let d = d.as_ref()?;
            let last = d.events().iter().rposition(|e| e.completed().is_some())?;
            Some(d.events()[last].id() == id)
        })
        .unwrap_or(false)
    });
    let amend = move |_| {
        let name = event.with_untracked(|e| e.as_ref().map(|e| format!("{} amendment", e.name())));
        event_update(
            spec,
            EventUpdate::Add(NewEvent {
                id: Uuid::new_v4(),
                name: name.unwrap_or_default(),
                icon: "change".to_string(),
                after: None,
                amends: Some(id),
            }),
        );
    };
    let signed = Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
        event.with(|e| {
            e.as_ref()
                .is_some_and(|e| e.signoffs().iter().any(|s| Some(s.who) == me))
        })
    });
    let person = move |who: Uuid| {
        sync.tenant
            .with_untracked(|t| t.as_ref()?.users().get(&who).map(|u| u.name().to_string()))
            .unwrap_or_else(|| "Someone removed".to_string())
    };
    view! {
        <Show when=move || event.with(Option::is_some) fallback=move || view! {
            <div class="empty"><p>"That event is not there."</p><a href=Route::Spec(spec, SpecTab::Timeline, None).path()>"The lifecycle"</a></div>
        }>
            <div class="people eventpage">
                <p class="small"><a href=Route::Spec(spec, SpecTab::Timeline, None).path()>"The lifecycle"</a></p>
                <section>
                    <div class="eventtitle">
                        <span class="eventglyph">{move || event.with(|e| glyph(e.as_ref().map_or("", |e| e.icon())))}</span>
                        <input
                            type="text"
                            class="eventname"
                            prop:value=move || name.get()
                            readonly=move || !whole.get()
                            on:input=move |ev| name.set(event_target_value(&ev))
                            on:change=move |_| {
                                let n = name.get_untracked();
                                patch(Box::new(move |p| p.name = Some(n)));
                            }
                        />
                    </div>
                    {move || event.with(|e| e.as_ref().and_then(|e| e.completed().cloned())).map(|c| view! {
                        <p class="eventdone">
                            {format!("Completed {} by {}. ", day(c.day), person(c.by))}
                            <span class="small chainhead" title="The head of the chain of spec histories as it was completed, which vouches for everything before it">
                                {format!("Chain head {}", hex(&c.head))}
                            </span>
                        </p>
                    })}
                    <Show when=move || whole.get()>
                        <div class="row">
                            <Segmented
                                value=Signal::derive(move || event.with(|e| e.as_ref().map(|e| e.icon().to_string())).unwrap_or_default())
                                options=ICONS.iter().map(|(n, g)| (*n, *g)).collect()
                                on_change=Callback::new(move |icon: String| patch(Box::new(move |p| p.icon = Some(icon))))
                            />
                            <Show when=move || open.get()>
                                <label class="check">
                                    "Target date"
                                    <input
                                        type="date"
                                        prop:value=move || event.with(|e| e.as_ref().and_then(|e| e.target()).map(|d| d.to_string())).unwrap_or_default()
                                        on:change=move |ev| {
                                            let day = event_target_value(&ev).parse().ok();
                                            patch(Box::new(move |p| p.target = Some(day)));
                                        }
                                    />
                                </label>
                            </Show>
                        </div>
                    </Show>
                    {move || data.with(|d| {
                        let d = d.as_ref()?;
                        order_warning(d, id)
                    }).map(|warning| view! { <p class="problem small">{warning}</p> })}
                </section>
                <section>
                    <h2>"Review Set"</h2>
                    <ReviewSet spec=spec id=id data=data editable=editable />
                </section>
                <section>
                    <h2>"Notes"</h2>
                    <DocumentEditor
                        value=Signal::derive(move || event.with(|e| e.as_ref().map(|e| e.notes().to_string())).unwrap_or_default())
                        readonly=Signal::derive(move || !whole.get())
                        on_change=Callback::new(move |notes: String| patch(Box::new(move |p| p.notes = Some(notes))))
                    />
                </section>
                <section>
                    <h2>"Links"</h2>
                    {move || {
                        let links = event.with(|e| e.as_ref().map(|e| e.links().to_vec())).unwrap_or_default();
                        view! {
                            <LinksBlock links=links editable=whole on_change=Callback::new(move |links| patch(Box::new(move |p| p.links = Some(links)))) />
                        }
                    }}
                </section>
                <section>
                    <h2>"Sign Off"</h2>
                    <ul class="signoffs">
                        {move || event.with(|e| e.as_ref().map(|e| e.signoffs().to_vec())).unwrap_or_default().into_iter().map(|s| view! {
                            <li>{person(s.who)}" "<span class="small">{s.time.format("%e %b %Y, %H:%M UTC").to_string()}</span></li>
                        }).collect_view()}
                    </ul>
                    <div class="row">
                        <Show when=move || any.get() && open.get() && !signed.get()>
                            <button type="button" on:click=move |_| event_update(spec, EventUpdate::Sign(id))>"Sign Off"</button>
                        </Show>
                        <Show when=move || whole.get() && open.get()>
                            <button
                                type="button"
                                class="primary"
                                disabled=move || reason.get().is_some()
                                title=move || reason.get().unwrap_or("Complete it, freezing the baselines accepted")
                                on:click=move |_| event_update(spec, EventUpdate::Complete { id, head: Vec::new() })
                            >"Complete Event"</button>
                            <span class="small">{move || reason.get()}</span>
                        </Show>
                        <Show when=move || whole.get() && amendable.get()>
                            <button type="button" on:click=amend>"Amend"</button>
                        </Show>
                        <Show when=move || whole.get() && open.get()>
                            <button type="button" class="danger" on:click=move |_| {
                                event_update(spec, EventUpdate::Remove(id));
                                navigate(Route::Spec(spec, SpecTab::Timeline, None));
                            }>"Delete Event"</button>
                        </Show>
                    </div>
                </section>
            </div>
        </Show>
    }
}

/// A target date out of order with the events either side
fn order_warning(spec: &Spec, id: Uuid) -> Option<String> {
    let at = spec.events().iter().position(|e| e.id() == id)?;
    let target = spec.events()[at].target()?;
    let before = spec.events()[..at].iter().rev().find_map(|e| e.target());
    let after = spec.events()[at + 1..].iter().find_map(|e| e.target());
    match (before, after) {
        (Some(b), _) if b > target => Some(format!(
            "Its target date is before an earlier event's, {}. The order wins.",
            day(b)
        )),
        (_, Some(a)) if a < target => Some(format!(
            "Its target date is after a later event's, {}. The order wins.",
            day(a)
        )),
        _ => None,
    }
}

#[component]
fn ReviewSet(
    spec: ShortId,
    id: Uuid,
    data: Memo<Option<Spec>>,
    #[prop(into)] editable: Signal<bool>,
) -> impl IntoView {
    let items = Memo::new(move |_| {
        data.with(|d| d.as_ref()?.event(id).map(|e| e.items().to_vec()))
            .unwrap_or_default()
    });
    let checks = Memo::new(move |_| {
        data.with(|d| {
            let Some(d) = d.as_ref() else {
                return Vec::new();
            };
            let mut found: Vec<Choice> = d
                .levels()
                .iter()
                .map(|l| {
                    Choice::new(
                        format!("l{}", l.id()),
                        format!("Every requirement of {}", l.name()),
                        "",
                    )
                })
                .collect();
            found.extend(d.groups().values().map(|g| {
                Choice::new(
                    format!("g{}", g.id()),
                    format!("Everything in {}", g.name()),
                    "",
                )
            }));
            let mut reqs: Vec<Choice> = d
                .requirements()
                .values()
                .map(|r| {
                    Choice::new(
                        format!("r{}", r.id()),
                        format!("{} {}", r.key(), r.statement()),
                        "",
                    )
                })
                .collect();
            reqs.sort_by(|a, b| a.label.cmp(&b.label));
            found.extend(reqs);
            found
        })
    });
    let scopes =
        Memo::new(move |_| {
            data.with(|d| {
                let Some(d) = d.as_ref() else {
                    return Vec::new();
                };
                let mut found: Vec<Choice> = d
                    .levels()
                    .iter()
                    .map(|l| Choice::new(format!("l{}", l.id()), format!("Level {}", l.name()), ""))
                    .collect();
                found.extend(d.groups().values().map(|g| {
                    Choice::new(format!("g{}", g.id()), format!("Group {}", g.name()), "")
                }));
                found
            })
        });
    let add = move |kind: ReviewKind| {
        event_update(
            spec,
            EventUpdate::Item(
                id,
                Crud::Add(NewReviewItem {
                    id: Uuid::new_v4(),
                    kind,
                }),
            ),
        );
    };
    let parse = |value: &str| -> Option<(char, Uuid)> {
        let mut chars = value.chars();
        let tag = chars.next()?;
        Some((tag, chars.as_str().parse().ok()?))
    };
    view! {
        <Show when=move || items.with(Vec::is_empty)>
            <p class="small">"Nothing to review yet: add checks that what is needed is satisfied, and the levels or groups to baseline."</p>
        </Show>
        <ul class="reviewset">
            <For each=move || items.get() key=|i| crate::ui::hashed(i) children=move |item| {
                view! { <ReviewRow spec=spec event=id item=item data=data editable=editable /> }
            } />
        </ul>
        <Show when=move || editable.get()>
            <div class="row">
                <Picker
                    value=Signal::stored(String::new())
                    choices=checks
                    placeholder="+ Check something is satisfied"
                    on_change=Callback::new(move |v: String| match parse(&v) {
                        Some(('l', id)) => add(ReviewKind::Satisfied(Checked::Level(id))),
                        Some(('g', id)) => add(ReviewKind::Satisfied(Checked::Group(id))),
                        Some(('r', id)) => add(ReviewKind::Satisfied(Checked::Requirement(id))),
                        _ => {}
                    })
                />
                <Picker
                    value=Signal::stored(String::new())
                    choices=scopes
                    placeholder="+ Baseline a level or group"
                    on_change=Callback::new(move |v: String| match parse(&v) {
                        Some(('l', id)) => add(ReviewKind::Baseline(Frozen::Level(id))),
                        Some(('g', id)) => add(ReviewKind::Baseline(Frozen::Group(id))),
                        _ => {}
                    })
                />
            </div>
        </Show>
    }
}

#[component]
fn ReviewRow(
    spec: ShortId,
    event: Uuid,
    item: ReviewItem,
    data: Memo<Option<Spec>>,
    #[prop(into)] editable: Signal<bool>,
) -> impl IntoView {
    let id = item.id;
    let kind = item.kind;
    let described = Memo::new(move |_| {
        data.with(|d| d.as_ref().map(|d| describe(d, kind)))
            .unwrap_or_default()
    });
    let options: Vec<(&'static str, &'static str)> = match kind {
        ReviewKind::Change(_) => {
            vec![
                ("", "Undecided"),
                ("accept", "Accept"),
                ("reject", "Reject"),
            ]
        }
        ReviewKind::Satisfied(_) => vec![("", "Undecided"), ("accept", "Pass"), ("reject", "Fail")],
        ReviewKind::Baseline(_) => {
            vec![("", "Undecided"), ("accept", "Freeze"), ("reject", "Leave")]
        }
    };
    let value = match item.decision {
        None => "",
        Some(Decision::Accept) => "accept",
        Some(Decision::Reject) => "reject",
    };
    let decide = move |v: String| {
        let decision = match v.as_str() {
            "accept" => Some(Decision::Accept),
            "reject" => Some(Decision::Reject),
            _ => None,
        };
        let patch = ReviewPatch {
            id,
            decision: Some(decision),
            ..Default::default()
        };
        event_update(spec, EventUpdate::Item(event, Crud::Update(patch)));
    };
    let decided = item.decision.is_some();
    view! {
        <li class="reviewrow" class:decided=decided class:warned=move || described.with(|d| d.1.as_ref().is_some_and(|t| t.starts_with('⚠')))>
            <div class="reviewwhat">
                <span>{move || described.get().0}</span>
                <span class="small">{move || described.get().1}</span>
            </div>
            <Show when=move || editable.get() fallback=move || view! {
                <span class="small">{match item.decision {
                    None => "Undecided",
                    Some(Decision::Accept) => match kind { ReviewKind::Baseline(_) => "Frozen", ReviewKind::Change(_) => "Accepted", _ => "Passed" },
                    Some(Decision::Reject) => match kind { ReviewKind::Baseline(_) => "Left", ReviewKind::Change(_) => "Rejected", _ => "Failed" },
                }}</span>
            }>
                <Segmented value=Signal::stored(value.to_string()) options=options.clone() on_change=Callback::new(decide) />
                <button type="button" class="plain" title="Take it out" on:click=move |_| {
                    event_update(spec, EventUpdate::Item(event, Crud::Remove(id)));
                }>"✕"</button>
            </Show>
        </li>
    }
}
// }}}

// TimelineStrip {{{
/// The lifecycle as a line across the top of the requirements, each event at its place, the
/// completed ones filled in; a click on one opens its page
#[component]
pub fn TimelineStrip(spec: ShortId, on_close: Callback<()>) -> impl IntoView {
    let data = use_spec(spec);
    let sync = use_sync();
    let events = Memo::new(move |_| {
        data.with(|d| d.as_ref().map(|d| d.events().to_vec()))
            .unwrap_or_default()
    });
    let today = move || sync.tenant.with(|t| t.as_ref().map(|t| t.today()));
    view! {
        <div class="timelinestrip">
            <div class="stripbar">
                <strong>"Lifecycle"</strong>
                <a href=Route::Spec(spec, SpecTab::Timeline, None).path()>"All events"</a>
                <button type="button" class="plain" title="Close" on:click=move |_| on_close.run(())>"✕"</button>
            </div>
            <div class="stripline">
                <Show when=move || events.with(Vec::is_empty)>
                    <p class="small">"No events yet. Add reviews and baselines under All events."</p>
                </Show>
                <ol>
                    {move || {
                        let today = today();
                        // where today falls: after the last event dated before it
                        let mut marked = false;
                        events.get().into_iter().map(|e| {
                            let href = Route::Spec(spec, SpecTab::Timeline, Some(e.id())).path();
                            let now = !marked && today.is_some_and(|t| e.completed().is_none() && e.target().is_none_or(|d| d >= t));
                            marked |= now;
                            view! {
                                {now.then(|| view! { <li class="today" title="Today">"Today"</li> })}
                                <li class="stripevent" class:done=e.completed().is_some()>
                                    <a href=href>
                                        <span class="eventglyph">{glyph(e.icon())}</span>
                                        <span class="stripname">{e.name().to_string()}</span>
                                        <span class="small">{match (e.completed(), e.target()) {
                                            (Some(c), _) => day(c.day),
                                            (None, Some(t)) => day(t),
                                            _ => String::new(),
                                        }}</span>
                                    </a>
                                </li>
                            }
                        }).collect_view()
                    }}
                </ol>
            </div>
        </div>
    }
}
// }}}
