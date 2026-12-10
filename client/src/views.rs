//! The eye button's view options.

// modules {{{
use chrono::NaiveDate;
use leptos::prelude::*;
use plinko::{multitenancy::tenant::Tenant, scheduler::state::TenantVolatileState};
use uuid::Uuid;

use crate::{
    gantt::scene::Shown,
    icons::{Icon, IconKind},
};
// }}}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewOptions {
    pub mine: bool,
    pub split: bool,
    /// Dropped tasks are listed, among what is not scheduled, though they are not a problem
    pub dropped: bool,
}

/// The options the next chart opened starts with, asked for from another page
#[derive(Clone, Copy)]
pub struct AskedView(pub RwSignal<Option<ViewOptions>>);

/// Gives the next chart opened these options in place of none
pub fn open_view(options: ViewOptions) {
    if let Some(asked) = use_context::<AskedView>() {
        asked.0.set(Some(options));
    }
}

// use_view {{{
/// Options for the page being built, which start afresh each time it is opened. A page that
/// `follows` also takes options asked for while it is open.
pub fn use_view(follows: bool) -> (Signal<ViewOptions>, Callback<ViewOptions>) {
    let asked = use_context::<AskedView>();
    let first = asked
        .and_then(|a| a.0.try_update(Option::take).flatten())
        .unwrap_or_default();
    let options = RwSignal::new(first);
    if let Some(asked) = asked.filter(|_| follows) {
        Effect::new(move |_| {
            if asked.0.with(Option::is_some)
                && let Some(next) = asked.0.try_update(Option::take).flatten()
            {
                options.set(next);
            }
        });
    }
    (options.into(), Callback::new(move |o| options.set(o)))
}
// }}}

// people {{{
/// Who gets a band: the viewer first, then the others by name
pub fn people(
    tenant: &Tenant,
    plans: &[Shown],
    me: Option<Uuid>,
    everyone: bool,
) -> Vec<(Uuid, String)> {
    let users = tenant.users();
    let mut ids: Vec<Uuid> = if everyone {
        users.keys().copied().collect()
    } else {
        let mut ids: Vec<Uuid> = plans
            .iter()
            .flat_map(|s| s.plan.users().keys().copied())
            .collect();
        for state in plans.iter().filter_map(|s| s.state) {
            for task in state.tasks.values() {
                ids.extend(task.assignments.keys().filter_map(|a| match a {
                    plinko::planner::items::task::Assignee::User(id) => Some(*id),
                    _ => None,
                }));
            }
        }
        ids
    };
    ids.sort();
    ids.dedup();
    let mut people: Vec<(Uuid, String)> = ids
        .into_iter()
        .filter_map(|id| Some((id, users.get(&id)?.name().to_string())))
        .collect();
    people.sort_by(|a, b| {
        (Some(a.0) != me, a.1.to_lowercase(), a.0).cmp(&(Some(b.0) != me, b.1.to_lowercase(), b.0))
    });
    people
}

/// A band for each person when split, or one of your own when only your items show
pub fn bands(
    tenant: &Tenant,
    plans: &[Shown],
    me: Option<Uuid>,
    options: ViewOptions,
    everyone: bool,
) -> Option<Vec<(Uuid, String)>> {
    if options.split {
        Some(people(tenant, plans, me, everyone))
    } else if options.mine {
        Some(
            me.into_iter()
                .map(|id| (id, "My Items".to_string()))
                .collect(),
        )
    } else {
        None
    }
}

/// Booked hours count every plan, including ones the viewer cannot see
pub fn load_of<'a>(
    tenant: &'a Tenant,
    schedule: Option<&'a TenantVolatileState>,
) -> impl Fn(Uuid, NaiveDate, NaiveDate) -> Vec<(u32, u8)> + 'a {
    move |who, from, to| {
        let Some(user) = tenant.users().get(&who) else {
            return Vec::new();
        };
        let calendar = user.availability().calendar(from, to);
        let booked = schedule.and_then(|s| s.users.get(&who));
        from.iter_days()
            .take_while(|d| *d <= to)
            .map(|day| {
                (
                    booked.map_or(0, |b| b.booked_on(day)),
                    calendar.on(day).map_or(0, |h| h.get()),
                )
            })
            .collect()
    }
}
// }}}

// ViewButton {{{
#[component]
pub fn ViewButton(
    options: Signal<ViewOptions>,
    on_change: Callback<ViewOptions>,
    /// Whether the plan shows as a list, for a chart that has one
    #[prop(optional)]
    list: Option<(Signal<bool>, Callback<bool>)>,
    /// Whether every plan is folded, and folding them all or opening everything, for a chart of
    /// all plans
    #[prop(default = None)]
    fold: Option<(Signal<bool>, Callback<()>)>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    // its own, as the page's key handlers come before its own and would take its letters
    let scope = crate::keyscope::Scope::new(
        crate::keyscope::Kind::Own,
        move || open.get(),
        Callback::new(move |()| open.set(false)),
    );
    // the list does not fold plans, so it has nothing to collapse
    let listed = move || list.is_some_and(|(listed, _)| listed.get());
    let flip = move |get: fn(ViewOptions) -> bool, set: fn(&mut ViewOptions, bool)| {
        let mut o = options.get_untracked();
        let on = !get(o);
        set(&mut o, on);
        on_change.run(o);
    };
    let mine = |o: ViewOptions| o.mine;
    let set_mine = |o: &mut ViewOptions, on| {
        *o = ViewOptions {
            mine: on,
            split: o.split && !on,
            ..*o
        }
    };
    let split = |o: ViewOptions| o.split;
    let set_split = |o: &mut ViewOptions, on| {
        *o = ViewOptions {
            split: on,
            mine: o.mine && !on,
            ..*o
        }
    };
    let dropped = |o: ViewOptions| o.dropped;
    let set_dropped = |o: &mut ViewOptions, on| o.dropped = on;
    // v opens it and its letters choose, ahead of the page's own letters
    crate::ui::window_capture("keydown", move |ev: web_sys::KeyboardEvent| {
        let modifier = matches!(ev.key().as_str(), "Shift" | "Control" | "Alt" | "Meta");
        if ev.ctrl_key() || ev.meta_key() || ev.alt_key() || ev.default_prevented() || modifier {
            return;
        }
        let ours = match open.try_get_untracked() {
            Some(true) => scope.on_top(),
            Some(false) => ev.key() == "v" && crate::keyscope::page_keys(),
            None => false,
        };
        if !ours {
            return;
        }
        match ev.key().as_str() {
            "v" => open.update(|o| *o = !*o),
            "l" => match list {
                Some((listed, set_listed)) => {
                    set_listed.run(!listed.get_untracked());
                    open.set(false);
                }
                None => {
                    open.set(false);
                    return;
                }
            },
            "a" => {
                open.set(false);
                match fold.filter(|_| !list.is_some_and(|(l, _)| l.get_untracked())) {
                    Some((_, fold_all)) => fold_all.run(()),
                    None => return,
                }
            }
            "m" => flip(mine, set_mine),
            "s" => flip(split, set_split),
            "d" => flip(dropped, set_dropped),
            // closed as the top scope, so nothing under it closes too
            "Escape" => return,
            // any other key closes it
            _ => {
                open.set(false);
                return;
            }
        }
        open.set(ev.key() == "v" && open.get_untracked());
        ev.prevent_default();
    });
    let toggle = move |label: &'static str,
                       key: char,
                       get: fn(ViewOptions) -> bool,
                       set: fn(&mut ViewOptions, bool)| {
        view! {
            <button
                type="button"
                class="viewopt"
                class:on=move || get(options.get())
                aria-pressed=move || get(options.get()).to_string()
                on:click=move |_| flip(get, set)
            >
                <crate::ui::KeyLabel text=label key=key scope=scope />
            </button>
        }
    };
    let filtered = move || {
        options.get() != ViewOptions::default() || list.is_some_and(|(listed, _)| listed.get())
    };
    view! {
        <div class="viewmenu keeps">
            <button
                type="button"
                class="toolbar-btn"
                class:active=move || open.get()
                class:lit=filtered
                title="View options (v)"
                aria-label="View options"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <Icon kind=IconKind::Eye />
                <crate::ui::KeyBadge key="v" of=&crate::edit_keys::CHART_KEYS scope=crate::keyscope::PAGE />
            </button>
            <Show when=move || open.get()>
                <div class="menu-backdrop" on:click=move |_| open.set(false)></div>
                <div class="viewpop">
                    {list.map(|(listed, set_listed)| view! {
                        <button
                            type="button"
                            class="viewopt"
                            class:on=move || listed.get()
                            aria-pressed=move || listed.get().to_string()
                            on:click=move |_| {
                                set_listed.run(!listed.get_untracked());
                                open.set(false);
                            }
                        >
                            <crate::ui::KeyLabel text="List view" key='l' scope=scope />
                        </button>
                        <hr class="viewsep" />
                    })}
                    {fold.map(|(folded, fold_all)| view! {
                        <Show when=move || !listed()>
                        <button
                            type="button"
                            class="viewopt"
                            on:click=move |_| {
                                fold_all.run(());
                                open.set(false);
                            }
                        >
                            {move || {
                                let text = if folded.get() { "Expand All" } else { "Collapse All" };
                                view! { <crate::ui::KeyLabel text=text key='A' scope=scope /> }
                            }}
                        </button>
                        <hr class="viewsep" />
                        </Show>
                    })}
                    {toggle("My items", 'm', mine, set_mine)}
                    {toggle("Split by person", 's', split, set_split)}
                    {toggle("Dropped items", 'd', dropped, set_dropped)}
                </div>
            </Show>
        </div>
    }
}
// }}}
