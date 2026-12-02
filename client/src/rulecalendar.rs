//! A calendar for editing availability rules: hours for people and plans, allowed days for
//! affinities.

// modules {{{
use std::collections::HashMap;

use chrono::{Datelike, Days, NaiveDate, Weekday};
use leptos::{html, prelude::*};
use plinko::{
    availability::workload::Workload,
    availability::{
        day_value::DayValue,
        rule::{
            DEFAULT_RULE, DayOverride, Every, MAX_NAME, NewRule, Rule, RuleKind, RulePatch, Unit,
            WeeklySchedule,
        },
        rule_set::{RuleSet, RuleSetUpdate},
    },
    common::crud::Crud,
};
use uuid::Uuid;

use crate::{
    datepicker::DateInput,
    format::{self, use_preferences},
    keyscope::{Table, doc, marked},
    ui::{Field, Hours, KeyBadge, KeyLabel, Segmented, Select, use_today},
};
// }}}

/// What a rule gives a day, as a level from 0 to `MAX`
pub trait Value: DayValue + Send + Sync {
    const MAX: u8;
    fn level(&self) -> u8;
    fn from_level(level: u8) -> Self;
    /// As in `4 h`
    fn level_text(level: u8) -> String;
    /// The label for a holiday rule
    fn off_text() -> &'static str;
    /// The buttons that start a holiday, a change of a few days, and a change of the week
    const MAKES: [&'static str; 3];
}

// impl Value {{{
impl Value for Workload {
    const MAX: u8 = 8;
    fn level(&self) -> u8 {
        self.get()
    }
    fn from_level(level: u8) -> Self {
        Workload::new(level.min(<Self as Value>::MAX)).expect("kept within the hours of a day")
    }
    fn level_text(level: u8) -> String {
        format!("{level} h")
    }
    fn off_text() -> &'static str {
        "Time off"
    }
    const MAKES: [&'static str; 3] = ["Time Off", "Change Hours", "Change Schedule"];
}

impl Value for bool {
    const MAX: u8 = 1;
    fn level(&self) -> u8 {
        u8::from(*self)
    }
    fn from_level(level: u8) -> Self {
        level > 0
    }
    fn level_text(level: u8) -> String {
        if level > 0 { "allowed" } else { "not allowed" }.to_string()
    }
    fn off_text() -> &'static str {
        "Not allowed"
    }
    const MAKES: [&'static str; 3] = ["Not Allowed", "Change Days", "Change Schedule"];
}
// }}}

// helpers {{{
fn weekday(index: usize) -> Weekday {
    Weekday::try_from(index as u8).unwrap_or(Weekday::Mon)
}

const UNITS: [(Unit, &str, &str); 5] = [
    (Unit::Day, "day", "Day(s)"),
    (Unit::Week, "week", "Week(s)"),
    (Unit::Month, "month", "Month(s)"),
    (Unit::MonthAligned, "aligned", "Month(s) Aligned"),
    (Unit::Year, "year", "Year(s)"),
];

fn unit_name(unit: Unit) -> &'static str {
    UNITS.iter().find(|u| u.0 == unit).map_or("day", |u| u.1)
}

fn title<V: Value>(rule: &Rule<V>, off: &str) -> String {
    if *rule.id() == DEFAULT_RULE {
        return "Default week".to_string();
    }
    if !rule.name().is_empty() {
        return rule.name().to_string();
    }
    match rule.kind() {
        RuleKind::Weekly(_) => "Weekly schedule change",
        RuleKind::ResetWeekly => "Reset weekly schedule",
        RuleKind::Override(_) => "Day(s) override",
        RuleKind::Holiday => off,
    }
    .to_string()
}

fn when<V>(rule: &Rule<V>) -> String {
    if *rule.id() == DEFAULT_RULE {
        return String::new();
    }
    match rule.stop_day() {
        Some(stop) => format!(
            "{} to {}",
            format::day(rule.start_day()),
            format::day(stop.pred_opt().unwrap_or(stop))
        ),
        None => format!("from {}", format::day(rule.start_day())),
    }
}

// for_day {{{
/// Latest first and the default week last. Only the latest weekly change is listed, since it
/// replaces the earlier ones.
fn for_day<V: Value>(set: &RuleSet<V>, day: Option<NaiveDate>) -> Vec<&Rule<V>> {
    let weekly = |r: &Rule<V>| matches!(r.kind(), RuleKind::Weekly(_) | RuleKind::ResetWeekly);
    let mut rules: Vec<&Rule<V>> = match day {
        Some(day) => set.active_rules(day),
        None => set.rules().get(&DEFAULT_RULE).into_iter().collect(),
    };
    let latest_weekly = rules
        .iter()
        .filter(|r| weekly(r) && *r.id() != DEFAULT_RULE)
        .map(|r| (r.start_day(), *r.id()))
        .max();
    rules.retain(|r| {
        !weekly(r) || *r.id() == DEFAULT_RULE || Some((r.start_day(), *r.id())) == latest_weekly
    });
    rules.sort_by_key(|r| {
        (
            *r.id() == DEFAULT_RULE,
            std::cmp::Reverse(r.start_day()),
            *r.id(),
        )
    });
    rules
}
// }}}
// }}}

// Value supporting types {{{
#[derive(Clone, Copy)]
struct Draft {
    /// `None` for a new rule
    rule: Option<Uuid>,
    /// Picked on the calendar for a new rule, unless a day was selected
    start: RwSignal<Option<NaiveDate>>,
    kind: RwSignal<String>,
    name: RwSignal<String>,
    week: RwSignal<[u8; 7]>,
    days: RwSignal<String>,
    level: RwSignal<u8>,
    repeats: RwSignal<bool>,
    every: RwSignal<String>,
    unit: RwSignal<String>,
    from_end: RwSignal<bool>,
    until_on: RwSignal<bool>,
    until: RwSignal<NaiveDate>,
    /// A holiday's last day, picked on the calendar
    last: RwSignal<Option<NaiveDate>>,
}

/// Which day of the draft a click on the calendar picks
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picking {
    Start,
    Last,
}
// }}}

// impl Draft {{{
impl Draft {
    /// A new rule of `kind`, starting on `start` if a day is already chosen
    fn fresh<V: Value>(kind: &str, start: Option<NaiveDate>) -> Self {
        Self {
            rule: None,
            start: RwSignal::new(start),
            kind: RwSignal::new(kind.to_string()),
            name: RwSignal::new(String::new()),
            week: RwSignal::new(V::default_week().map(|v| v.level())),
            days: RwSignal::new("1".to_string()),
            level: RwSignal::new(0),
            repeats: RwSignal::new(false),
            every: RwSignal::new("1".to_string()),
            unit: RwSignal::new("week".to_string()),
            from_end: RwSignal::new(false),
            until_on: RwSignal::new(false),
            until: RwSignal::new(start.unwrap_or_default()),
            last: RwSignal::new(None),
        }
    }

    fn of<V: Value>(rule: &Rule<V>) -> Self {
        let start = rule.start_day();
        let draft = Self::fresh::<V>("override", Some(start));
        let draft = Self {
            rule: Some(*rule.id()),
            ..draft
        };
        draft.name.set(rule.name().to_string());
        if let Some(stop) = rule.stop_day() {
            let last = stop.pred_opt().unwrap_or(stop);
            draft.until_on.set(true);
            draft.until.set(last);
            draft.last.set(Some(last));
        }
        match rule.kind() {
            RuleKind::Weekly(w) => {
                draft.kind.set("weekly".to_string());
                draft
                    .week
                    .set(std::array::from_fn(|i| w.on(weekday(i)).level()));
            }
            RuleKind::Holiday => draft.kind.set("holiday".to_string()),
            RuleKind::ResetWeekly => draft.kind.set("reset".to_string()),
            RuleKind::Override(o) => {
                draft.days.set(o.days.to_string());
                draft.level.set(o.value.level());
                if let Some(e) = o.every {
                    draft.repeats.set(true);
                    draft.every.set(e.n.to_string());
                    draft.unit.set(unit_name(e.unit).to_string());
                    draft.from_end.set(e.from_end);
                }
            }
        }
        draft
    }

    fn number(text: RwSignal<String>) -> u32 {
        text.get_untracked().trim().parse().unwrap_or(1).max(1)
    }

    fn holiday(&self) -> bool {
        self.kind.with(|k| k == "holiday")
    }

    /// Whether its days are all chosen, so it can be saved
    fn ready(&self) -> bool {
        self.start.get().is_some() && (!self.holiday() || self.last.get().is_some())
    }

    /// `None` until its days are chosen
    fn update<V: Value>(&self) -> Option<RuleSetUpdate<V>> {
        let start = self.start.get_untracked()?;
        let until = self.until.get_untracked().max(start);
        let repeats = self.repeats.get_untracked();
        let name: String = self
            .name
            .get_untracked()
            .trim()
            .chars()
            .take(MAX_NAME)
            .collect();
        let (kind, stop) = match self.kind.get_untracked().as_str() {
            "holiday" => {
                let last = self.last.get_untracked()?.max(start);
                (RuleKind::Holiday, Some(last + Days::new(1)))
            }
            "reset" => (RuleKind::ResetWeekly, None),
            "weekly" => (
                RuleKind::Weekly(WeeklySchedule::new(
                    self.week.get_untracked().map(V::from_level),
                )),
                None,
            ),
            _ => {
                let unit = self.unit.get_untracked();
                let every = repeats.then(|| Every {
                    n: Self::number(self.every),
                    unit: UNITS
                        .iter()
                        .find(|u| u.1 == unit)
                        .map_or(Unit::Day, |u| u.0),
                    from_end: self.from_end.get_untracked(),
                });
                let stop = (repeats && self.until_on.get_untracked()).then(|| until + Days::new(1));
                let value = V::from_level(self.level.get_untracked());
                (
                    RuleKind::Override(DayOverride {
                        days: Self::number(self.days),
                        value,
                        every,
                    }),
                    stop,
                )
            }
        };
        Some(RuleSetUpdate::Rule(match self.rule {
            Some(id) => Crud::Update(RulePatch {
                id,
                start_day: Some(start),
                stop_day: Some(stop),
                kind: Some(kind),
                name: Some(name),
            }),
            None => Crud::Add(NewRule {
                id: Uuid::nil(),
                start_day: start,
                stop_day: stop,
                kind,
                name,
            }),
        }))
    }
}
// }}}

// helpers {{{
/// Room for six weeks, so months have a fixed height and only those in view are drawn
const MONTH_HEIGHT: f64 = 310.0;
/// Months the calendar extends past the ones that matter
const SLACK: i32 = 6;

fn month_index(day: NaiveDate) -> i32 {
    day.year() * 12 + day.month0() as i32
}

fn month_start(index: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(index.div_euclid(12), index.rem_euclid(12) as u32 + 1, 1)
        .unwrap_or(NaiveDate::MIN)
}
// }}}

// RuleCalendar {{{
#[component]
pub fn RuleCalendar<V: Value>(
    #[prop(into)] rules: Signal<Option<RuleSet<V>>>,
    send: Callback<RuleSetUpdate<V>>,
) -> impl IntoView {
    // a draft outlives the view that was showing when it was made
    let owner = StoredValue::new(Owner::current());
    let within = move |f: &dyn Fn() -> Draft| match owner.get_value() {
        Some(owner) => owner.with(f),
        None => f(),
    };
    let week_start = use_preferences().week_start;
    let today = use_today();
    let selected = RwSignal::new(None::<NaiveDate>);
    // the one day tab stops on, which the arrows move
    let cursor = RwSignal::new(today.get_untracked());
    let editing = RwSignal::new(None::<Draft>);
    let picking = RwSignal::new(None::<Picking>);
    let scroller = NodeRef::<html::Div>::new();
    let scrolled = RwSignal::new(0.0);
    let height = RwSignal::new(600.0);
    // the default rule starts long before anything that matters, so it is left out
    let first = Memo::new(move |_| {
        let earliest = rules.with(|set| {
            set.as_ref()
                .into_iter()
                .flat_map(|s| s.rules().values())
                .filter(|r| *r.id() != DEFAULT_RULE)
                .map(Rule::start_day)
                .min()
        });
        earliest.map_or(month_index(today.get()), |e| {
            month_index(e.min(today.get()))
        }) - SLACK / 3
    });
    // extends past the last rule and the scroll position, and shrinks back when scrolled back
    let last_seen = move || ((scrolled.get() + height.get()) / MONTH_HEIGHT) as i32 + first.get();
    let last = Memo::new(move |_| {
        let latest = rules.with(|set| {
            set.as_ref()
                .into_iter()
                .flat_map(|s| s.rules().values())
                .filter(|r| *r.id() != DEFAULT_RULE)
                .map(|r| r.stop_day().unwrap_or(r.start_day()))
                .max()
        });
        let wanted = latest.map_or(0, month_index).max(month_index(today.get())) + 12;
        wanted.max(last_seen() + SLACK)
    });
    let in_view = Memo::new(move |_| {
        let top = (scrolled.get() / MONTH_HEIGHT).floor() as i32 + first.get();
        let bottom = ((scrolled.get() + height.get()) / MONTH_HEIGHT).floor() as i32 + first.get();
        (top.max(first.get()), bottom.min(last.get()))
    });
    let levels = Memo::new(move |_| {
        let Some(set) = rules.get() else {
            return HashMap::new();
        };
        let (top, bottom) = in_view.get();
        let (from, to) = (month_start(top - 1), month_start(bottom + 2));
        let calendar = set.calendar(from, to);
        from.iter_days()
            .take_while(|d| *d <= to)
            .filter_map(|d| Some((d, calendar.on(d)?.level())))
            .collect::<HashMap<_, _>>()
    });
    let rule_starts = Memo::new(move |_| {
        rules.with(|set| {
            set.iter()
                .flat_map(|s| s.rules().values())
                .filter(|r| *r.id() != DEFAULT_RULE)
                .map(Rule::start_day)
                .collect::<std::collections::HashSet<_>>()
        })
    });
    // the default week has a row of its own at the bottom
    let listed = Memo::new(move |_| {
        let Some(set) = rules.get() else {
            return Vec::new();
        };
        let Some(day) = selected.get() else {
            return Vec::new();
        };
        for_day(&set, Some(day))
            .into_iter()
            .filter(|r| *r.id() != DEFAULT_RULE)
            .map(|r| (*r.id(), title(r, V::off_text()), when(r)))
            .collect::<Vec<_>>()
    });
    let measure = move || {
        if let Some(element) = scroller.get_untracked() {
            scrolled.set(f64::from(element.scroll_top()));
            height.set(f64::from(element.client_height()));
        }
    };
    let on_arrow = move |ev: web_sys::KeyboardEvent| {
        let from = cursor.get_untracked();
        let Some(to) = crate::datepicker::arrowed(&ev.key(), from) else {
            return;
        };
        let month = month_index(to);
        if month < first.get_untracked() {
            return;
        }
        ev.prevent_default();
        cursor.set(to);
        let Some(element) = scroller.get_untracked() else {
            return;
        };
        // a month out of view is not drawn until scrolled to
        let (top, bottom) = in_view.get_untracked();
        if !(top..=bottom).contains(&month) {
            let at = f64::from(month - first.get_untracked()) * MONTH_HEIGHT;
            element.set_scroll_top(at as i32);
            measure();
        }
        crate::datepicker::focus_day(element.into(), to);
    };
    let to_today = move || {
        if let Some(element) = scroller.get_untracked() {
            let at = f64::from(month_index(today.get_untracked()) - first.get_untracked())
                * MONTH_HEIGHT;
            element.set_scroll_top(at as i32);
            measure();
        }
    };
    Effect::new(move |_| {
        if scroller.get().is_some() {
            to_today();
        }
    });
    let edit = move |id: Uuid| {
        let draft = rules.with_untracked(|set| {
            let rule = set.as_ref()?.rules().get(&id)?;
            Some(within(&|| Draft::of::<V>(rule)))
        });
        picking.set(None);
        editing.set(draft);
    };
    // a new rule starts on the selected day, or has its days picked on the calendar
    let create = move |kind: &'static str| {
        let start = selected.get_untracked();
        let draft = within(&|| Draft::fresh::<V>(kind, start));
        picking.set(match (start, kind) {
            (None, _) => Some(Picking::Start),
            (Some(_), "holiday") => Some(Picking::Last),
            _ => None,
        });
        editing.set(Some(draft));
    };
    // while a day is being picked a click picks it; otherwise it selects the day
    let on_day = Callback::new(move |day: NaiveDate| {
        let (Some(draft), Some(pick)) = (editing.get_untracked(), picking.get_untracked()) else {
            selected.set(Some(day));
            editing.set(None);
            picking.set(None);
            return;
        };
        match pick {
            Picking::Start => {
                draft.start.set(Some(day));
                draft.until.update(|u| *u = (*u).max(day));
                let later = draft.last.get_untracked().is_none_or(|l| l < day);
                picking.set((draft.holiday() && later).then_some(Picking::Last));
            }
            Picking::Last => {
                match draft.start.get_untracked() {
                    Some(start) if day < start => {
                        draft.last.set(Some(start));
                        draft.start.set(Some(day));
                    }
                    _ => draft.last.set(Some(day)),
                }
                picking.set(None);
            }
        }
    });
    // the days of the draft, shown on the calendar
    let drafted = Memo::new(move |_| {
        let draft = editing.get()?;
        let start = draft.start.get()?;
        let last = if draft.holiday() {
            draft.last.get()
        } else {
            None
        };
        Some((start, last.unwrap_or(start)))
    });
    crate::keyscope::listen_page((), |_| Some(&HOURS_KEYS));
    view! {
        <div class="rulecal">
            <div class="calcol">
                <div class="calbar">
                    <button type="button" data-key="t" on:click=move |_| to_today()><KeyLabel text="Today" key='T' /></button>
                </div>
                <div class="months" node_ref=scroller on:scroll=move |_| measure() on:keydown=on_arrow>
                    <div class="monthspace" style=move || {
                        // `first` before `last`, which is made from it (see AGENTS.md)
                        let first = first.get();
                        format!("height:{}px", f64::from(last.get() - first + 1) * MONTH_HEIGHT)
                    }>
                        <For
                            each=move || { let (top, bottom) = in_view.get(); top..=bottom }
                            key=|index| *index
                            children=move |index| {
                                let month = month_start(index);
                                let next = month_start(index + 1);
                                let blanks = move || week_start.get().offset(month);
                                let days: Vec<NaiveDate> = month.iter_days().take_while(|d| *d < next).collect();
                                view! {
                                    <section class="month" style=move || format!("top:{}px", f64::from(index - first.get()) * MONTH_HEIGHT)>
                                        <h3>{format!("{} {}", format::month(month), month.year())}</h3>
                                        <div class="days">
                                            {move || week_start.get().weekdays().into_iter().map(|n| view! { <span class="head">{n}</span> }).collect_view()}
                                            {move || (0..blanks()).map(|_| view! { <span></span> }).collect_view()}
                                            {days.into_iter().map(|day| day_cell::<V>(day, today, levels, rule_starts, Focus { selected, cursor }, drafted, on_day)).collect_view()}
                                        </div>
                                    </section>
                                }
                            }
                        />
                    </div>
                </div>
            </div>
            // a rule being made or changed takes the place of the list
            <aside class="rulepane" class:editing=move || editing.with(Option::is_some)>
                    <div class="rule-editor">
                        {move || match editing.get() {
                            None => view! {
                                <div class="rulekinds">
                                    <button type="button" data-key="o" on:click=move |_| create("holiday")><KeyLabel text=V::MAKES[0] key='o' /></button>
                                    <button type="button" data-key="a" on:click=move |_| create("override")><KeyLabel text=V::MAKES[1] key='a' /></button>
                                    <button type="button" data-key="s" on:click=move |_| create("weekly")><KeyLabel text=V::MAKES[2] key='S' /></button>
                                </div>
                                <p class="small">
                                    {move || if selected.get().is_some() {
                                        "A new rule starts on the selected day. Pick a rule below to change it."
                                    } else {
                                        "Pick a day to see its rules, or start a rule and pick its days."
                                    }}
                                </p>
                            }.into_any(),
                            Some(draft) => view! {
                                <RuleForm
                                    draft=draft
                                    picking=picking
                                    max=V::MAX
                                    makes=V::MAKES
                                    on_save=Callback::new(move |()| {
                                        if let Some(update) = draft.update::<V>() {
                                            send.run(update);
                                            editing.set(None);
                                            picking.set(None);
                                        }
                                    })
                                    on_cancel=Callback::new(move |()| {
                                        editing.set(None);
                                        picking.set(None);
                                    })
                                />
                            }.into_any(),
                        }}
                    </div>
                    <div class="rule-list">
                        <h3>{move || selected.get().map_or("No day picked".to_string(), format::day)}</h3>
                        <Show when=move || editing.with(|e| e.as_ref().is_some_and(|d| d.rule.is_none()))>
                            <div class="rule draft"><span>"New rule (not saved yet)"</span></div>
                        </Show>
                        <For each=move || listed.get() key=|r| format!("{r:?}") children=move |(id, name, from)| view! {
                            <div class="rule" class:picked=move || editing.with(|e| e.as_ref().is_some_and(|d| d.rule == Some(id)))>
                                <span><strong>{name}</strong><br /><span class="small">{from}</span></span>
                                <button type="button" class="plain" on:click=move |_| edit(id)>"Edit"</button>
                                <button type="button" class="plain" aria-label="Delete rule" on:click=move |_| {
                                    send.run(RuleSetUpdate::Rule(Crud::Remove(id)));
                                    editing.update(|e| if e.as_ref().is_some_and(|d| d.rule == Some(id)) { *e = None });
                                }>"✕"</button>
                            </div>
                        } />
                    </div>
                    <div class="rule-default">
                        <div class="rule" class:picked=move || editing.with(|e| e.as_ref().is_some_and(|d| d.rule == Some(DEFAULT_RULE)))>
                            <span><strong>"Default week"</strong><br /><span class="small">"Every week no rule changes"</span></span>
                            <button type="button" class="plain" data-key="d" on:click=move |_| edit(DEFAULT_RULE)>"Edit"<KeyBadge key="d" of=&HOURS_KEYS /></button>
                        </div>
                    </div>
            </aside>
        </div>
    }
}
// }}}

// keys {{{
pub static HOURS_KEYS: Table = Table {
    name: "Hours",
    rows: &[
        doc(
            &["↑", "↓", "←", "→"],
            "On the calendar, move between the days",
        ),
        doc(&["enter"], "Pick the day with focus"),
        marked(&["t"], "Show today"),
        marked(
            &["o", "a", "s"],
            "Start a rule: time off (or not allowed), a change of hours (or days), or a change of schedule",
        ),
        marked(&["d"], "Edit the default week"),
        doc(&["ctrl", "enter"], "Save the rule being made or changed"),
    ],
    parent: None,
    leave: None,
};

/// The keys of a week being set, while a rule is
pub static WEEK_KEYS: Table = Table {
    name: "Setting a week",
    rows: &[
        doc(&["a"], "Every day"),
        doc(&["n"], "No day"),
        doc(&["w"], "Weekdays only"),
    ],
    parent: None,
    leave: None,
};
// }}}

// day_cell {{{
/// The day picked, and the day tab stops on
#[derive(Clone, Copy)]
struct Focus {
    selected: RwSignal<Option<NaiveDate>>,
    cursor: RwSignal<NaiveDate>,
}

fn day_cell<V: Value>(
    day: NaiveDate,
    today: Memo<NaiveDate>,
    levels: Memo<HashMap<NaiveDate, u8>>,
    rule_starts: Memo<std::collections::HashSet<NaiveDate>>,
    focus: Focus,
    drafted: Memo<Option<(NaiveDate, NaiveDate)>>,
    on_day: Callback<NaiveDate>,
) -> impl IntoView {
    let Focus { selected, cursor } = focus;
    // so a day re-renders only when its own value changes
    let level = Memo::new(move |_| levels.with(|l| l.get(&day).copied()).unwrap_or(0));
    let picked = Memo::new(move |_| selected.get() == Some(day));
    let starts_rule = Memo::new(move |_| rule_starts.with(|m| m.contains(&day)));
    let in_draft = Memo::new(move |_| drafted.get().is_some_and(|(a, b)| (a..=b).contains(&day)));
    view! {
        <button
            type="button"
            class="day"
            data-day=day.to_string()
            tabindex=move || if cursor.get() == day { "0" } else { "-1" }
            on:focus=move |_| cursor.set(day)
            style=move || format!("--shade:{}", f32::from(level.get()) / f32::from(V::MAX))
            class:today=move || day == today.get()
            class:picked=move || picked.get()
            class:marked=move || starts_rule.get()
            class:drafted=move || in_draft.get()
            title=move || format!("{}: {}", format::day(day), V::level_text(level.get()))
            on:click=move |_| on_day.run(day)
        >
            {day.day()}
        </button>
    }
}
// }}}

// RuleForm {{{
#[component]
fn RuleForm(
    draft: Draft,
    picking: RwSignal<Option<Picking>>,
    max: u8,
    makes: [&'static str; 3],
    on_save: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let kind = draft.kind;
    let default = draft.rule == Some(DEFAULT_RULE);
    let level = Signal::derive(move || i64::from(draft.level.get()));
    let heading = move || match kind.get().as_str() {
        "holiday" => makes[0],
        "override" => makes[1],
        _ => makes[2],
    };
    let schedule = move || matches!(kind.get().as_str(), "weekly" | "reset");
    // a button that picks a day of the draft on the calendar, showing the day once picked
    let day_button = move |label: &'static str,
                           which: Picking,
                           day: RwSignal<Option<NaiveDate>>| {
        view! {
            <div class="field">
                <span>{label}</span>
                <button
                    type="button"
                    class="pickday"
                    class:on=move || picking.get() == Some(which)
                    on:click=move |_| picking.update(|p| *p = if *p == Some(which) { None } else { Some(which) })
                >
                    {move || match (picking.get() == Some(which), day.get()) {
                        (true, _) => "Click a day on the calendar…".to_string(),
                        (false, Some(d)) => format::day(d),
                        (false, None) => "Pick a day".to_string(),
                    }}
                </button>
            </div>
        }
    };
    view! {
        <form class="form" on:submit=move |ev| { ev.prevent_default(); on_save.run(()); }>
            <Show
                when=move || !default
                fallback=|| view! { <h3>"Default week"</h3> }
            >
                <h3>{heading}</h3>
                <Field label="Name (optional)">
                    <input
                        type="text"
                        maxlength=MAX_NAME.to_string()
                        placeholder="Shown instead of the kind of rule"
                        prop:value=move || draft.name.get()
                        on:input=move |ev| draft.name.set(event_target_value(&ev))
                    />
                </Field>
                <Show when=schedule>
                    <Field label="What">
                        <Segmented
                            value=kind
                            options=vec![("weekly", "Change"), ("reset", "Reset")]
                            on_change=Callback::new(move |v| kind.set(v))
                        />
                    </Field>
                </Show>
                {move || if draft.holiday() {
                    view! {
                        <div class="dayrange">
                            {day_button("First day", Picking::Start, draft.start)}
                            {day_button("Last day", Picking::Last, draft.last)}
                        </div>
                    }.into_any()
                } else {
                    day_button("Starts", Picking::Start, draft.start).into_any()
                }}
            </Show>
            // the rest of the rule once it has a day to start on
            <Show when=move || default || draft.start.get().is_some()>
                <Show when=move || kind.get() == "weekly">
                    <WeekPresets week=draft.week max=max />
                    <div class="weekrow">
                        {(0..7).map(|i| view! {
                            <div class="field">
                                <span>{format::WEEKDAYS[i]}</span>
                                <Hours
                                    max=max
                                    value=Signal::derive(move || draft.week.with(|w| i64::from(w[i])))
                                    on_change=Callback::new(move |l: u8| draft.week.update(|w| w[i] = l))
                                />
                            </div>
                        }).collect_view()}
                    </div>
                </Show>
                <Show when=move || kind.get() == "override">
                    <Field label="Number of days">
                        <input
                            type="number"
                            min="1"
                            prop:value=move || draft.days.get()
                            on:input=move |ev| draft.days.set(event_target_value(&ev))
                        />
                    </Field>
                    <div class="field">
                        <span>"Value"</span>
                        <Hours max=max value=level on_change=Callback::new(move |l| draft.level.set(l)) />
                    </div>
                    <label class="check">
                        <input type="checkbox" prop:checked=move || draft.repeats.get() on:change=move |ev| draft.repeats.set(event_target_checked(&ev)) />
                        "Recurring"
                    </label>
                    <Show when=move || draft.repeats.get()>
                        <div class="row">
                            <span>"Every:"</span>
                            <input
                                type="number"
                                min="1"
                                prop:value=move || draft.every.get()
                                on:input=move |ev| draft.every.set(event_target_value(&ev))
                            />
                            <Select
                                value=draft.unit
                                options=Signal::stored(UNITS.iter().map(|u| (u.1.to_string(), u.2.to_string())).collect::<Vec<_>>())
                                on_change=Callback::new(move |v| draft.unit.set(v))
                            />
                        </div>
                        <Show when=move || draft.unit.get() == "aligned">
                            <label class="check" title="Counts the weekday from the end of the month, so the last Monday and not the fourth">
                                <input type="checkbox" prop:checked=move || draft.from_end.get() on:change=move |ev| draft.from_end.set(event_target_checked(&ev)) />
                                "Align from month end"
                            </label>
                        </Show>
                        <label class="check">
                            <input type="checkbox" prop:checked=move || draft.until_on.get() on:change=move |ev| draft.until_on.set(event_target_checked(&ev)) />
                            "Until"
                        </label>
                        <Show when=move || draft.until_on.get()>
                            <DateInput day=draft.until />
                        </Show>
                    </Show>
                </Show>
            </Show>
            <div class="actions">
                <span class="grow"></span>
                <button type="button" on:click=move |_| on_cancel.run(())>"Cancel"</button>
                <button type="submit" class="primary" disabled=move || !default && !draft.ready()>"Save"</button>
            </div>
        </form>
    }
}
// }}}

// WeekPresets {{{
/// Sets every day of the week at once. "All" gives each day the highest level already on one,
/// or the most there is.
#[component]
fn WeekPresets(week: RwSignal<[u8; 7]>, max: u8) -> impl IntoView {
    let set = move |weekdays_only: bool| {
        week.update(|w| {
            let level = w.iter().copied().max().filter(|l| *l > 0).unwrap_or(max);
            for (i, day) in w.iter_mut().enumerate() {
                *day = if weekdays_only && i >= 5 { 0 } else { level };
            }
        });
    };
    let none = move || week.set([0; 7]);
    let scope = crate::keyscope::current();
    crate::ui::window_listener("keydown", move |ev: web_sys::KeyboardEvent| {
        if ev.default_prevented() || ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
            return;
        }
        if !scope.on_top() {
            return;
        }
        match ev.key().as_str() {
            "a" => set(false),
            "n" => none(),
            "w" => set(true),
            _ => return,
        }
        ev.prevent_default();
    });
    view! {
        <div class="weekpresets">
            <button type="button" class="plain" on:click=move |_| set(false)>
                <crate::ui::KeyLabel text="All" key='a' />
            </button>
            <button type="button" class="plain" on:click=move |_| none()>
                <crate::ui::KeyLabel text="None" key='n' />
            </button>
            <button type="button" class="plain" on:click=move |_| set(true)>
                <crate::ui::KeyLabel text="Weekdays" key='w' />
            </button>
        </div>
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2024, 1, day).unwrap()
    }

    fn set_with(rules: &[(u32, RuleKind<Workload>)]) -> (RuleSet<Workload>, Vec<Uuid>) {
        let mut set = RuleSet::<Workload>::default();
        let mut ids = Vec::new();
        for (day, kind) in rules {
            let id = Uuid::new_v4();
            let new = NewRule {
                name: String::new(),
                id,
                start_day: d(*day),
                stop_day: None,
                kind: kind.clone(),
            };
            set.apply_update(RuleSetUpdate::Rule(Crud::Add(new)))
                .unwrap();
            ids.push(id);
        }
        (set, ids)
    }

    #[test]
    fn rules_are_named_by_their_kind_unless_given_a_name() {
        let hours = Workload::new_const(4);
        let once = DayOverride {
            days: 3,
            value: hours,
            every: None,
        };
        let (set, ids) = set_with(&[(8, RuleKind::Override(once)), (9, RuleKind::ResetWeekly)]);
        let rule = |i: usize| &set.rules()[&ids[i]];
        assert_eq!(title(rule(0), "Time off"), "Day(s) override");
        assert_eq!(when(rule(0)), "from Mon 8 Jan");
        assert_eq!(title(rule(1), "Time off"), "Reset weekly schedule");
        assert_eq!(
            title(&set.rules()[&DEFAULT_RULE], "Time off"),
            "Default week"
        );
        assert_eq!(when(&set.rules()[&DEFAULT_RULE]), "");
        let patch = RulePatch {
            id: ids[0],
            start_day: None,
            stop_day: None,
            kind: None,
            name: Some("Dentist".to_string()),
        };
        let mut set = set;
        set.apply_update(RuleSetUpdate::Rule(Crud::Update(patch)))
            .unwrap();
        assert_eq!(title(&set.rules()[&ids[0]], "Time off"), "Dentist");
    }

    #[test]
    fn a_day_lists_latest_first_with_only_the_latest_weekly_change_and_the_default_last() {
        let week = |h| RuleKind::Weekly(WeeklySchedule::from_hours([h; 7]).unwrap());
        let hours = Workload::new_const(4);
        let once = RuleKind::Override(DayOverride {
            days: 30,
            value: hours,
            every: None,
        });
        let (set, ids) = set_with(&[
            (2, week(1)),
            (3, once),
            (4, week(2)),
            (5, RuleKind::ResetWeekly),
        ]);
        let listed: Vec<Uuid> = for_day(&set, Some(d(10))).iter().map(|r| *r.id()).collect();
        // the reset is the latest weekly change, so the two before it are left out
        assert_eq!(listed, [ids[3], ids[1], DEFAULT_RULE]);
        let before: Vec<Uuid> = for_day(&set, Some(d(4))).iter().map(|r| *r.id()).collect();
        assert_eq!(before, [ids[2], ids[1], DEFAULT_RULE]);
        let none: Vec<Uuid> = for_day(&set, None).iter().map(|r| *r.id()).collect();
        assert_eq!(none, [DEFAULT_RULE]);
    }

    #[test]
    fn a_draft_makes_the_rule_it_was_made_from() {
        let week = WeeklySchedule::from_hours([8, 8, 8, 8, 4, 0, 0]).unwrap();
        let mut set = RuleSet::<Workload>::default();
        let id = Uuid::from_u128(1);
        let new = NewRule {
            name: String::new(),
            id,
            start_day: d(8),
            stop_day: None,
            kind: RuleKind::Weekly(week.clone()),
        };
        set.apply_update(RuleSetUpdate::Rule(Crud::Add(new)))
            .unwrap();
        let draft = Draft::of(&set.rules()[&id]);
        let Some(RuleSetUpdate::Rule(Crud::Update(patch))) = draft.update::<Workload>() else {
            panic!("a patch");
        };
        assert_eq!(patch.kind, Some(RuleKind::Weekly(week)));
        assert_eq!(patch.start_day, Some(d(8)));
    }

    #[test]
    fn a_new_draft_is_one_day_that_does_not_repeat() {
        // with no day picked it cannot be saved yet
        assert!(
            Draft::fresh::<Workload>("override", None)
                .update::<Workload>()
                .is_none()
        );
        let draft = Draft::fresh::<Workload>("override", Some(d(5)));
        let Some(RuleSetUpdate::Rule(Crud::Add(new))) = draft.update::<Workload>() else {
            panic!("an addition");
        };
        assert_eq!(new.start_day, d(5));
        assert_eq!(new.stop_day, None);
        assert!(matches!(
            new.kind,
            RuleKind::Override(DayOverride {
                days: 1,
                every: None,
                ..
            })
        ));
        // time off needs its last day too, and ends the day after it
        draft.kind.set("holiday".to_string());
        assert!(draft.update::<Workload>().is_none());
        draft.last.set(Some(d(7)));
        let Some(RuleSetUpdate::Rule(Crud::Add(new))) = draft.update::<Workload>() else {
            panic!("an addition");
        };
        assert_eq!(new.stop_day, Some(d(8)));
    }
}
// }}}
