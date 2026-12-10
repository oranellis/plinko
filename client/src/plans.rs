// modules {{{
use chrono::NaiveDate;
use leptos::prelude::*;
use plinko::{
    common::short_id::ShortId,
    multitenancy::tenant_update::{PlanTenantUpdate, TenantUpdateType},
    planner::{plan::NewPlan, plan_update::PlanUpdate},
    protocol::Created,
    scheduler::state::UnscheduledReason,
};

use crate::{
    format,
    keyscope::{Action, Binding, Keyed, Table, doc},
    nav::Route,
    shell::open_plan,
    ui::{Actions, Field, KeyBadge, KeyLabel, Modal, Text, use_sync},
};
// }}}

// keys {{{
/// Clicks the button `selector` finds on the plan card focus is in
/// Clicks the button `selector` finds on the plan card focus is in, and keeps focus on the card
/// as it is drawn again
fn press_on_card(selector: &str) -> bool {
    use wasm_bindgen::JsCast;
    let Some(card) = document()
        .active_element()
        .and_then(|e| e.closest(".cards li").ok().flatten())
    else {
        return false;
    };
    let link = card
        .query_selector("a.card")
        .ok()
        .flatten()
        .and_then(|a| a.get_attribute("href"));
    let button = card
        .query_selector(selector)
        .ok()
        .flatten()
        .and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok());
    let Some(button) = button else {
        return false;
    };
    button.click();
    if let Some(link) = link {
        crate::ui::focus_once_drawn(format!("a.card[href=\"{link}\"]"));
    }
    true
}

/// A plan card's star, for any page with the cards
pub const fn card_star<C>() -> Binding<C> {
    Binding {
        keys: &["f"],
        also: &[],
        about: "Star the plan whose card has focus as a favourite, or take its star away",
        action: Action::Run(|_, _| press_on_card(".star")),
        inherit: false,
    }
}

/// Joining the plan of a card, for any page with the cards
pub const fn card_join<C>() -> Binding<C> {
    Binding {
        keys: &["o"],
        also: &[],
        about: "Join the plan whose card has focus",
        action: Action::Run(|_, _| press_on_card(".join")),
        inherit: false,
    }
}

#[derive(Clone, Copy)]
pub struct PlansKeys {
    creating: RwSignal<bool>,
    search: NodeRef<leptos::html::Input>,
    close: Callback<()>,
}

pub static PLANS_KEYS: Table<PlansKeys> = Table {
    name: "The plans",
    rows: &[
        doc(&["enter"], "Show the plan whose card has focus"),
        Binding {
            keys: &["/"],
            also: &[],
            about: "Find a plan by name",
            action: Action::Run(|k, _| k.search.get_untracked().is_some_and(|s| s.focus().is_ok())),
            inherit: false,
        },
        Binding {
            keys: &["n"],
            also: &[],
            about: "Make a new plan",
            action: Action::Run(|k, _| {
                k.creating.set(true);
                true
            }),
            inherit: false,
        },
        Binding {
            keys: &["a"],
            also: &[],
            about: "Show all plans",
            action: Action::Run(|k, _| {
                crate::nav::navigate(Route::Plan(
                    crate::nav::Viewed::All,
                    crate::nav::PlanTab::Gantt,
                    None,
                ));
                k.close.run(());
                true
            }),
            inherit: false,
        },
        card_star(),
        card_join(),
        doc(&["escape"], "Close the plans"),
    ],
    parent: None,
    leave: None,
};
// }}}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Card {
    pub id: ShortId,
    pub name: String,
    /// Tasks, groups, milestones, buffers and delays
    items: usize,
    /// Latest forecast among the plan's targets
    last_target: Option<NaiveDate>,
    problems: usize,
    /// Starred by the signed-in person
    pub favourite: bool,
    /// The signed-in person is in it, so not only looking at a public plan or as an admin
    pub member: bool,
    pub public: bool,
}

// use_cards {{{
pub fn use_cards() -> Memo<Vec<Card>> {
    let sync = use_sync();
    Memo::new(move |_| {
        let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
        sync.schedule.with(|schedule| {
            sync.tenant.with(|tenant| {
                let Some(tenant) = tenant else {
                    return Vec::new();
                };
                let starred = me
                    .and_then(|me| tenant.users().get(&me))
                    .map(|u| u.favourites().clone())
                    .unwrap_or_default();
                let mut cards: Vec<Card> = tenant
                    .plans()
                    .values()
                    .map(|plan| {
                        let state = schedule.as_ref().and_then(|(_, s)| s.plans.get(plan.id()));
                        Card {
                            id: *plan.id(),
                            name: plan.name().to_string(),
                            items: plan.tasks().len()
                                + plan.task_groups().len()
                                + plan.milestones().len()
                                + plan.plan_buffers().len()
                                + plan.plan_delays().len(),
                            last_target: state
                                .filter(|_| !plan.targets().is_empty())
                                .and_then(|s| s.targets.values().map(|t| t.forecast).max()),
                            // a dropped task is not scheduled on purpose, so not a problem
                            problems: state.map_or(0, |s| {
                                let unscheduled = s.unscheduled.values();
                                let unscheduled =
                                    unscheduled.filter(|r| **r != UnscheduledReason::Dropped);
                                unscheduled.count() + s.constraint_violations.len()
                            }),
                            favourite: starred.contains(plan.id()),
                            member: me.is_some_and(|me| tenant.member_of(plan.id(), &me)),
                            public: plan.public(),
                        }
                    })
                    .collect();
                cards.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
                cards
            })
        })
    })
}
// }}}

/// A non-breaking space when there is no target, so every card has the same lines
fn target_line(last: Option<NaiveDate>) -> String {
    last.map_or("\u{a0}".to_string(), |end| {
        format!("Last Target Finishes: {}", format::day(end))
    })
}

/// What a plan's card shows of it
pub fn card_body(card: &Card) -> impl IntoView + use<> {
    view! {
        <strong>{card.name.clone()}</strong>
        <span>{match card.items {
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        }}</span>
        <span>{target_line(card.last_target)}</span>
        {(card.problems > 0).then(|| view! {
            <span class="problem">{format!("⚠ {} need attention", card.problems)}</span>
        })}
        {(!card.member && !card.public).then(|| view! { <span class="private">"Private"</span> })}
    }
}

// PlanCards {{{
#[component]
pub fn PlanCards(
    #[prop(into)] cards: Signal<Vec<Card>>,
    #[prop(optional, into)] all: Option<Signal<Vec<Card>>>,
    /// The page's keys, which have a card's star and joining
    keys: &'static dyn Keyed,
    /// After a card's plan is opened
    #[prop(optional)]
    on_open: Option<Callback<()>>,
) -> impl IntoView {
    let opened = move |_| {
        if let Some(on_open) = on_open {
            on_open.run(());
        }
    };
    let sync = use_sync();
    view! {
        <ul class="cards">
            {move || all.map(|all| all.get()).filter(|all| !all.is_empty()).map(|all| {
                let items: usize = all.iter().map(|c| c.items).sum();
                view! {
                    <li>
                        <a class="card allcard" href=Route::Plan(crate::nav::Viewed::All, crate::nav::PlanTab::Gantt, None).path() on:click=opened>
                            <strong><KeyLabel text="All plans" key='A' /></strong>
                            <span>{format!("{items} items in {} plans", all.len())}</span>

                        </a>
                    </li>
                }
            })}
            <For each=move || cards.get() key=|c| crate::ui::hashed(c) children=move |card| {
                let id = card.id;
                let starred = card.favourite;
                // a card's own keys work while focus is in it
                let here = RwSignal::new(false);
                view! {
                    <li on:focusin=move |_| here.set(true) on:focusout=move |_| here.set(false)>
                        <a class="card" href=Route::Plan(crate::nav::Viewed::One(id), crate::nav::PlanTab::Gantt, None).path() on:click=opened>
                            {card_body(&card)}
                        </a>
                        {(!card.member).then(|| view! {
                            <button type="button" class="join primary" on:click=move |_| join(sync, id)>
                                <KeyLabel text="Join Plan" key='o' lit=here />
                            </button>
                        })}
                        <button
                            type="button"
                            class="star"
                            class:on=starred
                            title=if starred { "Remove from favourites" } else { "Add to favourites" }
                            aria-pressed=starred.to_string()
                            on:click=move |_| sync.send(TenantUpdateType::Favourite(id, !starred))
                        >
                            "★"
                            <KeyBadge key="f" of=keys lit=here />
                        </button>
                    </li>
                }
            } />
        </ul>
    }
}
// }}}

/// Puts the signed-in person in the plan, or by name when a group already has
pub fn join(sync: crate::sync::Sync, plan: ShortId) {
    let Some(me) = sync.me.with_untracked(|m| m.as_ref().map(|m| m.id)) else {
        return;
    };
    sync.plan(plan, PlanUpdate::join(me));
}

// PlanSwitcher {{{
/// The plans over the left of the chart, with the rest of it greyed: a card shows its plan, and
/// all plans shows every plan you are in. What is typed in its search narrows every list.
#[component]
pub fn PlanSwitcher(on_close: Callback<()>) -> impl IntoView {
    let scope = crate::keyscope::Scope::new(crate::keyscope::Kind::Own, || true, on_close);
    crate::keyscope::provide(scope);
    let cards = use_cards();
    let typed = RwSignal::new(String::new());
    let search = NodeRef::<leptos::html::Input>::new();
    let pick = move |keep: fn(&Card) -> bool| {
        Memo::new(move |_| {
            let kept: Vec<Card> = cards.with(|c| c.iter().filter(|c| keep(c)).cloned().collect());
            typed.with(|t| crate::fuzzy::ranked(t, &kept, |c| &c.name))
        })
    };
    let mine = Memo::new(move |_| {
        cards.with(|c| c.iter().filter(|c| c.member).cloned().collect::<Vec<_>>())
    });
    let favourites = pick(|c| c.member && c.favourite);
    let others = pick(|c| c.member && !c.favourite);
    // public plans to join, and for an admin every plan they are not in
    let joinable = pick(|c| !c.member);
    let creating = RwSignal::new(false);
    crate::ui::arrows_between(".switcher a.card");
    crate::keyscope::listen_page(
        PlansKeys {
            creating,
            search,
            close: on_close,
        },
        |_| Some(&PLANS_KEYS),
    );
    // from the search, down goes to the cards and enter opens the first
    let first_card = move || {
        use wasm_bindgen::JsCast;
        document()
            .query_selector(".switcher a.card")
            .ok()
            .flatten()
            .and_then(|a| a.dyn_into::<web_sys::HtmlElement>().ok())
    };
    view! {
        <div class="switcher">
            <div class="switcherpanel">
                <div class="bar">
                    <h1>"Plans"</h1>
                    <button type="button" class="primary" on:click=move |_| creating.set(true)>
                        <KeyLabel text="New Plan" key='N' />
                    </button>
                </div>
                <div class="switchersearch">
                    <KeyBadge key="/" of=&PLANS_KEYS />
                    <input
                        type="text"
                        class="search"
                        placeholder="Find a plan…"
                        node_ref=search
                        prop:value=move || typed.get()
                        on:input=move |ev| typed.set(event_target_value(&ev))
                        on:keydown=move |ev| match ev.key().as_str() {
                            "ArrowDown" => {
                                ev.prevent_default();
                                if let Some(card) = first_card() {
                                    let _ = card.focus();
                                }
                            }
                            "Enter" => {
                                ev.prevent_default();
                                if let Some(card) = first_card() {
                                    card.click();
                                }
                            }
                            _ => {}
                        }
                    />
                </div>
                <Show when=move || mine.with(Vec::is_empty)>
                    <div class="empty">
                        <img src="plinko_logo.svg" alt="" />
                        <p class="title">"Plinko"</p>
                        <p>"You are not in any plans yet. Make one to get started."</p>
                    </div>
                </Show>
                <Show when=move || favourites.with(|f| !f.is_empty())>
                    <h2 class="section">"Favourites"</h2>
                    <PlanCards cards=favourites keys=&PLANS_KEYS on_open=on_close />
                    <h2 class="section">"Other Plans"</h2>
                </Show>
                // while a name is being found, the plans that match it alone
                <PlanCards
                    cards=others
                    all=Signal::derive(move || if typed.with(String::is_empty) { mine.get() } else { Vec::new() })
                    keys=&PLANS_KEYS
                    on_open=on_close
                />
                <Show when=move || joinable.with(|j| !j.is_empty())>
                    <h2 class="section">"Plans You Can Join"</h2>
                    <PlanCards cards=joinable keys=&PLANS_KEYS on_open=on_close />
                </Show>
            </div>
            <div class="switcherrest" on:click=move |_| on_close.run(())></div>
            <Show when=move || creating.get()>
                <NewPlanForm on_close=Callback::new(move |_| creating.set(false)) />
            </Show>
        </div>
    }
}
// }}}

// NewPlanForm {{{
#[component]
fn NewPlanForm(on_close: Callback<()>) -> impl IntoView {
    let sync = use_sync();
    let name = RwSignal::new(String::new());
    let public = RwSignal::new(false);
    let make = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if name.with_untracked(|n| n.trim().is_empty()) {
            return;
        }
        let new = NewPlan {
            id: ShortId::new(),
            name: name.get_untracked(),
            public: public.get_untracked(),
        };
        sync.send_then(
            TenantUpdateType::Plan(PlanTenantUpdate::Add(new)),
            move |created| {
                if let Some(Created::Plan(plan)) = created {
                    open_plan(plan);
                }
            },
        );
        on_close.run(());
    };
    view! {
        <Modal title="New Plan" on_close=on_close>
            <form class="form" on:submit=make>
                <Field label="Plan Name">
                    <Text value=name on_input=Callback::new(move |v| name.set(v)) placeholder="My Plan" />
                </Field>
                <label class="check">
                    <crate::ui::Toggle on=public on_change=Callback::new(move |on| public.set(on)) label="Public" />
                    {move || match public.get() {
                        true => "Public: everyone can see this plan and join it",
                        false => "Private: only its people, and admins, can see it",
                    }}
                </label>
                <Actions on_cancel=on_close />
            </form>
        </Modal>
    }
}
// }}}
