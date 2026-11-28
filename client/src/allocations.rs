//! One person's tasks across all plans, with the hours each takes them per day.

// modules {{{
use chrono::{Datelike, Days, NaiveDate, Weekday};
use leptos::{html, prelude::*};
use plinko::{planner::items::dependency::PlanNode, scheduler::state::PlanVolatileState};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::{
    format,
    gantt::{draw::paint_pie, info::info, pen::Pen, scene::Load},
    icons::{Icon, IconKind},
    mine::{MyTask, use_tasks_of},
    nav::{PlanTab, Reveal, Route, navigate},
    ui::use_sync,
};
// }}}

// constants {{{
const DAY_WIDTH: f64 = 36.0;
const NAME_WIDTH: f64 = 240.0;
const NAME_LEAST: f64 = 96.0;
/// On a narrow screen the names start as this share of it
const NAME_SHARE: f64 = 0.38;
/// Kept for the days when the names are dragged wider
const DAYS_ROOM: f64 = 80.0;
const NAME_MOST: f64 = 600.0;
/// Weeks shown before the earliest task or today
const BEFORE: u64 = 2;
/// The fewest weeks shown, and how many more than the scroll has reached
const LEAST: u64 = 12;
const AHEAD: u64 = 4;
/// The task name's starting share of a name cell; padding plus the gap between the two names
const TASK_SHARE: f64 = 0.65;
const NAME_ROOM: f64 = 22.0 + 10.0 + 6.0;
// }}}

// helpers {{{
/// Measured on an offscreen canvas
fn text_width(font: &str, text: &str) -> f64 {
    thread_local! {
        static CONTEXT: Option<web_sys::CanvasRenderingContext2d> = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.create_element("canvas").ok())
            .and_then(|c| c.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .and_then(|c| c.get_context("2d").ok().flatten())
            .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok());
    }
    CONTEXT.with(|ctx| {
        ctx.as_ref().map_or(0.0, |ctx| {
            ctx.set_font(font);
            ctx.measure_text(text).map_or(0.0, |m| m.width())
        })
    })
}

/// Starts at `TASK_SHARE` of `room`, then gives either side no more than its longest name needs
fn task_column(room: f64, longest_task: f64, longest_plan: f64) -> f64 {
    let mut task = room * TASK_SHARE;
    if longest_plan < room - task {
        task = room - longest_plan;
    }
    if longest_task < task {
        task = longest_task;
    }
    task.clamp(0.0, room)
}
// }}}

// constants {{{
/// The hours the bars are drawn against
const FULL_DAY: u8 = 8;
/// The pie's radius as the chart draws it, in a box with room for the ring of hours past eight
const PIE_RADIUS: f64 = 11.0;
const PIE_BOX: f64 = 34.0;
const BAR_ROOM: f64 = 30.0;

const COLOURS: [&str; 10] = [
    "#4a90d9", "#7ed321", "#f5a623", "#d0021b", "#9b59b6", "#1abc9c", "#e67e22", "#2ecc71",
    "#e74c3c", "#3498db",
];
// }}}

// colour_of {{{
pub fn colour_of(task: Uuid) -> &'static str {
    COLOURS[(task.as_u128() % COLOURS.len() as u128) as usize]
}
// }}}

// HourPie {{{
/// The pie of a day's hours, drawn by the chart's own code so it looks the same everywhere
#[component]
pub fn HourPie(load: Load, #[prop(into)] title: String) -> impl IntoView {
    let canvas = NodeRef::<html::Canvas>::new();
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

// Allocations {{{
#[component]
pub fn Allocations(of: Uuid) -> impl IntoView {
    let sync = use_sync();
    let mine = use_tasks_of(Some(of));
    let yours = move || sync.me.with(|m| m.as_ref().map(|m| m.id)) == Some(of);
    let who = move || Some(of);
    let title = move || {
        if yours() {
            return "My Allocations".to_string();
        }
        sync.tenant.with(|t| {
            let name = t
                .as_ref()
                .and_then(|t| t.users().get(&of))
                .map_or("Someone", |u| u.name());
            format!("{name}'s Allocations")
        })
    };
    let today = Memo::new(move |_| {
        sync.tenant
            .with(|t| t.as_ref().map(|t| t.today()).unwrap_or_default())
    });
    let scroller = NodeRef::<html::Div>::new();
    let grip = NodeRef::<html::Div>::new();
    let name_width = RwSignal::new(NAME_WIDTH);
    let task_width = Memo::new(move |_| {
        let longest = |font: &str, name: &dyn Fn(&MyTask) -> String| {
            mine.with(|m| {
                m.iter()
                    .map(|t| text_width(font, &name(t)))
                    .fold(0.0, f64::max)
            })
        };
        let tasks = longest("700 14px system-ui, sans-serif", &|t| t.name.clone());
        let plans = longest("400 13px system-ui, sans-serif", &|t| t.plan_name.clone());
        task_column(
            (name_width.get() - NAME_ROOM).max(0.0),
            tasks + 4.0,
            plans + 4.0,
        )
    });
    let dragging = RwSignal::new(false);
    let drag_to = move |ev: &leptos::ev::PointerEvent| {
        let Some(s) = scroller.get_untracked() else {
            return;
        };
        let (left, width) = (
            s.get_bounding_client_rect().left(),
            f64::from(s.client_width()),
        );
        let most = NAME_MOST.min((width - DAYS_ROOM).max(NAME_LEAST));
        name_width.set((f64::from(ev.client_x()) - left).clamp(NAME_LEAST, most));
    };
    // grows as the table is scrolled forward and shrinks as it comes back
    let weeks = RwSignal::new(LEAST);
    let first = Memo::new(move |_| {
        let today = today.get();
        let earliest = mine.with(|m| m.iter().map(|t| t.start).min());
        let from = earliest.map_or(today, |e| e.min(today));
        let monday = from - Days::new(u64::from(from.weekday().num_days_from_monday()));
        monday - Days::new(BEFORE * 7)
    });
    let measure = move || {
        if let Some(element) = scroller.get_untracked() {
            let reached = f64::from(element.scroll_left() + element.client_width());
            let days = ((reached - name_width.get_untracked()) / DAY_WIDTH).max(0.0) as u64;
            weeks.set((days / 7 + 1 + AHEAD).max(LEAST));
        }
    };
    let slide = StoredValue::new_local(crate::glide::Glide::new(move |dx| {
        let Some(Some(element)) = scroller.try_get_untracked() else {
            return false;
        };
        element.set_scroll_left((f64::from(element.scroll_left()) + dx).round() as i32);
        true
    }));
    let to_today = move || {
        if let Some(element) = scroller.get_untracked() {
            let at = (today.get_untracked() - first.get_untracked()).num_days() as f64 * DAY_WIDTH;
            element.set_scroll_left((at - 2.0 * DAY_WIDTH).max(0.0) as i32);
            measure();
        }
    };
    Effect::new(move |_| {
        if let Some(element) = scroller.get() {
            let width = f64::from(element.client_width());
            if width > 0.0 {
                name_width.set((width * NAME_SHARE).clamp(NAME_LEAST, NAME_WIDTH));
            }
            to_today();
        }
    });
    let days = Memo::new(move |_| {
        let first = first.get();
        (0..weeks.get() * 7)
            .map(|d| first + Days::new(d))
            .collect::<Vec<NaiveDate>>()
    });
    // (booked, capacity) for each day shown
    let hours = Memo::new(move |_| {
        let me = who()?;
        let days = days.get();
        let (first, last) = (*days.first()?, *days.last()?);
        sync.schedule.with(|schedule| {
            sync.tenant.with(|t| {
                let user = t.as_ref()?.users().get(&me)?;
                let calendar = user.availability().calendar(first, last);
                let booked = schedule.as_ref().and_then(|(_, s)| s.users.get(&me));
                // what is on the tasks listed; the rest is on plans that cannot be seen
                let listed = |d: NaiveDate| -> u32 {
                    mine.with(|tasks| {
                        tasks
                            .iter()
                            .map(|t| u32::from(t.days.get(&d).copied().unwrap_or(0)))
                            .sum()
                    })
                };
                Some(
                    days.iter()
                        .map(|d| {
                            let booked = booked.map_or(0, |b| b.booked_on(*d));
                            Load {
                                booked,
                                shown: listed(*d).min(booked),
                                capacity: calendar.on(*d).map_or(0, |h| h.get()),
                            }
                        })
                        .collect::<Vec<_>>(),
                )
            })
        })
    });
    let tooltip = move |task: &MyTask| {
        let lines = sync.schedule.with(|s| {
            let state: Option<&PlanVolatileState> =
                s.as_ref().and_then(|(_, s)| s.plans.get(&task.plan));
            sync.tenant
                .with(|t| {
                    let t = t.as_ref()?;
                    Some(info(
                        t,
                        t.plans().get(&task.plan)?,
                        state,
                        PlanNode::Task(task.task),
                    ))
                })
                .unwrap_or_default()
        });
        let mut lines = lines;
        lines.insert(1.min(lines.len()), format!("Plan: {}", task.plan_name));
        lines.join("\n")
    };
    let reveal = expect_context::<Reveal>().0;
    view! {
        <div class="plan">
            <div class="bar allocbar">
                <a class="toolbar-btn" href=Route::People.path() title="Back to people" aria-label="Back">
                    <Icon kind=IconKind::Back />
                </a>
                <h1>{title}</h1>
                <button type="button" on:click=move |_| to_today()>"Today"</button>
            </div>
            <div class="workspace">
                <div class="main">
                    <Show
                        when=move || mine.with(|m| !m.is_empty())
                        fallback=move || view! { <p class="empty">{if yours() { "No tasks are scheduled for you." } else { "No tasks are scheduled for them." }}</p> }
                    >
                        <div
                            class="alloc scroll"
                            class:grabbing=move || dragging.get()
                            style=move || format!("--name-w:{}px;--task-w:{}px", name_width.get(), task_width.get())
                            node_ref=scroller
                            on:scroll=move |_| measure()
                            on:wheel=move |ev| {
                                // horizontal wheel, or shift and wheel, scrolls sideways with easing
                                let by = if ev.delta_x() != 0.0 { ev.delta_x() } else if ev.shift_key() { ev.delta_y() } else { 0.0 };
                                if by != 0.0 {
                                    ev.prevent_default();
                                    slide.with_value(|s| s.push(by));
                                }
                            }
                        >
                            <table class="grid fixed alloctable">
                                <colgroup>
                                    <col style="width:var(--name-w)" />
                                    {move || days.get().into_iter().map(|_| view! { <col style=format!("width:{DAY_WIDTH}px") /> }).collect_view()}
                                </colgroup>
                                <thead>
                                    <tr class="months">
                                        <th class="name"></th>
                                        {move || {
                                            let days = days.get();
                                            days.iter().enumerate().map(|(i, d)| {
                                                // a month is named once, spanning its shown days
                                                let starts = i == 0 || d.day() == 1;
                                                let shown = days[i..].iter().take_while(|x| x.month() == d.month() && x.year() == d.year()).count();
                                                let label = format!("{} {}", format::month(*d), d.year());
                                                view! {
                                                    <th class="mcell" class:starts=starts class:m1=d.day() == 1>
                                                        {starts.then(|| view! {
                                                            <span class="monthbox" style=format!("width:{}px", shown as f64 * DAY_WIDTH)>
                                                                <span class="monthname">{label}</span>
                                                            </span>
                                                        })}
                                                    </th>
                                                }
                                            }).collect_view()
                                        }}
                                    </tr>
                                    <tr class="daynames">
                                        <th class="name">"Task"</th>
                                        {move || days.get().into_iter().map(|d| view! {
                                            <th class:off=matches!(d.weekday(), Weekday::Sat | Weekday::Sun) class:today=d == today.get() class:m1=d.day() == 1>
                                                {d.day()}
                                            </th>
                                        }).collect_view()}
                                    </tr>
                                    <tr class="available">
                                        <th class="name">"Hours booked"</th>
                                        {move || days.get().into_iter().zip(hours.get().unwrap_or_default()).map(|(d, load)| {
                                            view! {
                                            <th class="booked" class:off=matches!(d.weekday(), Weekday::Sat | Weekday::Sun) class:today=d == today.get() class:m1=d.day() == 1>
                                                {(load.booked > 0).then(|| view! {
                                                    <HourPie load=load title=format!("{} of {} hours booked", load.booked, load.capacity) />
                                                })}
                                            </th>
                                        }}).collect_view()}
                                    </tr>
                                </thead>
                                <tbody>
                                    <For each=move || mine.get() key=|t| crate::ui::hashed(t) children=move |task| {
                                        let (plan, id) = (task.plan, task.task);
                                        let title = tooltip(&task);
                                        let by_day = task.days.clone();
                                        let colour = colour_of(id);
                                        view! {
                                            <tr>
                                                <td class="name" title=title>
                                                    <button type="button" class="plain" on:click=move |_| {
                                                        reveal.set(Some((plan, id)));
                                                        navigate(Route::Plan(plan, PlanTab::Gantt, None));
                                                    }>
                                                        <strong>{task.name.clone()}</strong>
                                                        <span class="small">{task.plan_name.clone()}</span>
                                                    </button>
                                                </td>
                                                {move || days.get().into_iter().map(|d| {
                                                    let worked = by_day.get(&d).copied().unwrap_or(0);
                                                    let height = f64::from(worked.min(FULL_DAY)) / f64::from(FULL_DAY) * BAR_ROOM + 2.0;
                                                    view! {
                                                        <td
                                                            class:off=matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
                                                            class:today=d == today.get_untracked()
                                                            class:m1=d.day() == 1
                                                            title=format!("{worked} h on {}", format::day(d))
                                                        >
                                                            {(worked > 0).then(|| view! {
                                                                <i class="daybar" style=format!("height:{height}px;background:{colour}")></i>
                                                                <span class="daylabel">{format!("{worked}h")}</span>
                                                            })}
                                                        </td>
                                                    }
                                                }).collect_view()}
                                            </tr>
                                        }
                                    } />
                                </tbody>
                            </table>
                        </div>
                        <div
                            class="alloc-grip"
                            class:grabbing=move || dragging.get()
                            style=move || format!("left:{}px", name_width.get() - 14.0)
                            node_ref=grip
                            on:pointerdown=move |ev| {
                                dragging.set(true);
                                if let Some(g) = grip.get_untracked() {
                                    let _ = g.set_pointer_capture(ev.pointer_id());
                                }
                                ev.prevent_default();
                            }
                            on:pointermove=move |ev| if dragging.get_untracked() { drag_to(&ev) }
                            on:pointerup=move |ev| {
                                dragging.set(false);
                                if let Some(g) = grip.get_untracked() {
                                    let _ = g.release_pointer_capture(ev.pointer_id());
                                }
                                measure();
                            }
                            on:pointercancel=move |_| dragging.set(false)
                        ></div>
                    </Show>
                </div>
            </div>
        </div>
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_between_the_names_moves_to_where_a_side_has_what_it_needs() {
        // both need more than they get, so it is 65 to 35
        assert_eq!(task_column(200.0, 300.0, 300.0), 130.0);
        // short plan names leave the rest to the task names
        assert_eq!(task_column(200.0, 300.0, 40.0), 160.0);
        // short task names stop where they end
        assert_eq!(task_column(200.0, 50.0, 300.0), 50.0);
        assert_eq!(task_column(200.0, 50.0, 40.0), 50.0);
        assert_eq!(task_column(0.0, 50.0, 40.0), 0.0);
    }

    #[test]
    fn a_task_always_has_the_same_colour() {
        let id = Uuid::from_u128(12345);
        assert_eq!(colour_of(id), colour_of(id));
        assert!(COLOURS.contains(&colour_of(Uuid::from_u128(7))));
    }
}
// }}}
