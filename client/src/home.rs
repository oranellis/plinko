//! The landing page: today's and upcoming work, and quick access plans.

// modules {{{
use chrono::{Days, NaiveDate};
use leptos::prelude::*;
use plinko::planner::items::task::Status;

use crate::{
    icons::{Icon, IconKind},
    keyscope::{Action, Binding, Table, doc},
    mine::{MyTask, set_status, use_my_tasks},
    nav::{PlanTab, Reveal, Route},
    plans::{PlanCards, card_join, card_star, use_cards},
    ui::{KeyBadge, KeyLabel, use_sync},
};
// }}}

// keys {{{
/// Your work across every plan, on one chart
fn all_my_work() {
    crate::views::open_view(crate::views::ViewOptions {
        mine: true,
        split: false,
        ..Default::default()
    });
    crate::nav::navigate(Route::Plan(
        crate::nav::Viewed::All,
        crate::nav::PlanTab::Gantt,
        None,
    ));
}

pub static HOME_KEYS: Table = Table {
    name: "Home",
    rows: &[
        doc(
            &["enter"],
            "Open the task that has focus on its chart, or the plan whose card has focus",
        ),
        Binding {
            keys: &["s"],
            also: &[],
            about: "Start the task that has focus, or mark it complete once it is under way",
            action: Action::Run(|_, _| {
                use wasm_bindgen::JsCast;
                let row = document()
                    .active_element()
                    .and_then(|e| e.closest(".row-task").ok().flatten());
                let task = row.as_ref().and_then(|r| r.get_attribute("data-task"));
                let quick = row
                    .and_then(|row| row.query_selector(".quick").ok().flatten())
                    .and_then(|b| b.dyn_into::<web_sys::HtmlElement>().ok());
                let Some(quick) = quick else {
                    return false;
                };
                quick.click();
                // it moves to the work of today, or goes once complete
                if let Some(task) = task {
                    crate::ui::focus_once_drawn(format!(".row-task[data-task=\"{task}\"] a.item"));
                }
                true
            }),
            inherit: false,
        },
        Binding {
            keys: &["m"],
            also: &[],
            about: "All my work, on one chart",
            action: Action::Run(|_, _| {
                all_my_work();
                true
            }),
            inherit: false,
        },
        card_star(),
        card_join(),
    ],
    parent: None,
    leave: None,
};
// }}}

// constants {{{
/// The fewest upcoming tasks shown, if there are that many
const UPCOMING: usize = 4;

/// Days ahead in the upcoming grid, a column each from tomorrow, plus one for later.
/// Everything starting within them is shown.
const DAYS: u64 = 7;
// }}}

// Home {{{
#[component]
pub fn Home() -> impl IntoView {
    let sync = use_sync();
    let today = move || {
        sync.tenant
            .with(|t| t.as_ref().map(|t| t.today()))
            .unwrap_or_default()
    };
    let mine = use_my_tasks();
    // what is under way, then what is not started but due by today
    let due = move |t: &MyTask| matches!(t.status, Status::NotStarted) && t.start <= today();
    let doing = Memo::new(move |_| {
        let mut list: Vec<MyTask> = mine.with(|m| {
            m.iter()
                .filter(|t| matches!(t.status, Status::InProgress) || due(t))
                .cloned()
                .collect()
        });
        list.sort_by_key(|t| (!matches!(t.status, Status::InProgress), t.end, t.start));
        list
    });
    let next = Memo::new(move |_| {
        let mut list: Vec<MyTask> = mine.with(|m| {
            m.iter()
                .filter(|t| matches!(t.status, Status::NotStarted) && !due(t))
                .cloned()
                .collect()
        });
        list.sort_by_key(|t| (t.start, t.end));
        let week = list.partition_point(|t| t.start <= today() + Days::new(DAYS));
        list.truncate(week.max(UPCOMING));
        list
    });
    let cards = use_cards();
    let quick = Memo::new(move |_| {
        let all: Vec<_> = cards.get().into_iter().filter(|c| c.member).collect();
        let starred: Vec<_> = all.iter().filter(|c| c.favourite).cloned().collect();
        if starred.is_empty() {
            all.into_iter().take(4).collect()
        } else {
            starred
        }
    });
    crate::ui::arrows_between(".home a.item, .home a.card");
    crate::keyscope::listen_page((), |_| Some(&HOME_KEYS));
    view! {
        <div class="home">
            <div class="bar">
                <h1>"Home"</h1>
                <button
                    type="button"
                    on:click=move |_| all_my_work()
                >
                    <Icon kind=IconKind::Gantt size=14 />
                    <KeyLabel text="All My Work" key='M' />
                </button>
            </div>
            <section>
                <h2>"Work Today"</h2>
                <Show
                    when=move || doing.with(|d| !d.is_empty())
                    fallback=|| view! { <p class="small">"Nothing to work on today."</p> }
                >
                    <ul class="work">
                        <For each=move || doing.get() key=|t| crate::ui::hashed(t) children=move |t| view! { <Row task=t today=today() /> } />
                    </ul>
                </Show>
            </section>
            <section>
                <h2>"Upcoming Work"</h2>
                <div class="upcoming-scroll"><div class="upcoming-grid">
                // a shade over each day you have no hours
                {move || {
                    let me = sync.me.with(|m| m.as_ref().map(|m| m.id));
                    let from = today() + Days::new(1);
                    let days = sync.tenant.with(|t| {
                        let user = t.as_ref()?.users().get(&me?)?;
                        Some(crate::person::hour_days(user.availability(), from, DAYS))
                    });
                    days.unwrap_or_default()
                        .into_iter()
                        .enumerate()
                        .filter(|(_, (_, hours, _))| *hours == 0)
                        .map(|(i, _)| view! { <span class="offday" aria-hidden="true" style=format!("--col:{i}")></span> })
                        .collect_view()
                }}
                <div class="day-labels" aria-hidden="true">
                    {move || {
                        let today = today();
                        (1..=DAYS)
                            .map(|ahead| {
                                let label = if ahead == 1 {
                                    "Tomorrow".to_string()
                                } else {
                                    (today + Days::new(ahead)).format("%a").to_string()
                                };
                                view! { <span>{label}</span> }
                            })
                            .collect_view()
                    }}
                    <span>"Later…"</span>
                </div>
                <Show
                    when=move || next.with(|d| !d.is_empty())
                    fallback=|| view! { <p class="small">"Nothing is waiting to start."</p> }
                >
                    <ul class="work">
                        <For each=move || next.get() key=|t| crate::ui::hashed(t) children=move |t| {
                            let ahead = (t.start - today()).num_days().clamp(1, DAYS as i64 + 1);
                            view! { <Row task=t today=today() column=(ahead - 1) as usize /> }
                        } />
                    </ul>
                </Show>
                </div></div>
            </section>
            <section>
                <h2>"Quick Access Plans"</h2>
                <PlanCards cards=quick keys=&HOME_KEYS />
            </section>
            <span class="build">{plinko::protocol::BUILD}</span>
        </div>
    }
}
// }}}

// Row {{{
#[component]
fn Row(
    task: MyTask,
    today: NaiveDate,
    /// The upcoming grid column, none for a plain row
    #[prop(optional)]
    column: Option<usize>,
) -> impl IntoView {
    let running = matches!(task.status, Status::InProgress);
    let late = if running {
        task.end < today
    } else {
        task.start < today
    };
    let (plan, id) = (task.plan, task.task);
    let reveal = expect_context::<Reveal>().0;
    let href = Route::Plan(crate::nav::Viewed::One(plan), PlanTab::Gantt, None).path();
    let (title, next, icon, class) = if running {
        (
            "Mark complete",
            Status::Completed,
            IconKind::Tick,
            "quick done",
        )
    } else {
        ("Start", Status::InProgress, IconKind::Play, "quick start")
    };
    // its key works while focus is in it
    let here = RwSignal::new(false);
    view! {
        <li
            class="row-task"
            data-task=id.to_string()
            class:upcoming=column.is_some()
            style=column.map(|c| format!("--col:{c}"))
            on:focusin=move |_| here.set(true)
            on:focusout=move |_| here.set(false)
        >
            <button
                type="button"
                class=class
                title=title
                aria-label=title
                on:click=move |_| set_status(plan, id, next)
            >
                <Icon kind=icon size=16 />
                <KeyBadge key="s" of=&HOME_KEYS lit=here />
            </button>
            <a
                class="item"
                class:running=running
                href=href
                on:click=move |_| reveal.set(Some((plan, id)))
            >
                <span class="fade">
                    <strong>{task.name.clone()}</strong>
                    <span class="dates" class:late=late>
                        {format!(
                            "{} · {} {}{}",
                            task.plan_name,
                            task.duration,
                            if task.duration == 1 { "Day" } else { "Days" },
                            if late { " · overdue" } else { "" },
                        )}
                    </span>
                </span>
            </a>
        </li>
    }
}
// }}}
