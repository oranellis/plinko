//! Stateless chart painting, returning where everything landed for hit testing.

// modules {{{
use std::collections::{HashMap, HashSet};

use crate::gantt::pen::Pen;
use chrono::{Datelike, NaiveDate, Weekday};
use plinko::planner::items::dependency::PlanNode;

use crate::{
    format,
    gantt::{
        arrange::{Kind, Mark, Placed},
        layout::{HEADER_HEIGHT, MONTH_HEIGHT, ROW_HEIGHT, Rect, Viewport},
        links::{Anchor, Link, Role},
        scene::{Load, Scene},
    },
    model::Look,
};
// }}}

// constants {{{
const BACKGROUND: &str = "#1e1e1e";
/// Round a selection of several items
const SELECTION: &str = "rgba(128,128,128,0.3)";
const HEADER: &str = "#252526";
const WEEKEND: &str = "#1e1e1e";
const BORDER: &str = "#3a3a3c";
const GRID: &str = "#2a2a2c";
const MONTH_LINE: &str = "#4a4a4e";
const TODAY_BAND: &str = "rgba(64,91,200,0.18)";
const TODAY_TEXT: &str = "#4a90d9";
const TARGET: &str = "#ffd600";
const HOVERED: &str = "#1e88e5";
const LOOKED: &str = "#8a8a8e";
const BEFORE: &str = "#fc1ef1";
const AFTER: &str = "#07fcd7";
const BEFORE_LINE: &str = "rgba(252,30,241,0.66)";
const CHAIN: &str = "#e53935";
const CHAIN_LINE: &str = "rgba(229,57,53,0.85)";
const INSIDE: &str = "#1255a5";
const AFTER_LINE: &str = "rgba(7,252,215,0.66)";
const PROBLEM: &str = "#e65100";
const GROUP_FILL: &str = "rgba(255,255,255,0.035)";
const GROUP_LINE: &str = "#4a4a4c";
const RADIUS: f64 = 6.0;
const BAND: &str = "rgba(255,255,255,0.045)";
/// Less than a lane, leaving a gap over the person's items
const BAND_HEIGHT: f64 = 32.0;
const BAND_LINE: &str = "#48484c";
const PLAN_LINE: &str = "rgba(255,255,255,0.09)";
const FOLDED: &str = "rgba(255,255,255,0.045)";
// }}}

// helpers {{{
fn look_colour(look: Look) -> &'static str {
    match look {
        Look::NotStarted => "#555555",
        Look::InProgress => "#f5a623",
        Look::OnHold => "#b39ddb",
        Look::Completed => "#66bb6a",
    }
}

fn milestone_colour(look: Look) -> &'static str {
    match look {
        Look::Completed => "#66bb6a",
        Look::InProgress => "#f5a623",
        _ => "#888888",
    }
}
// }}}

pub struct Frame<'a> {
    pub width: f64,
    pub height: f64,
    /// Rows above this are hidden under the header
    pub top: f64,
    pub viewport: Viewport,
    pub scene: &'a Scene,
    pub today: NaiveDate,
    pub hover: Option<Mark>,
    pub selected: Option<Mark>,
    /// The edited item's pending dependencies, outlined instead of what the links say
    pub staged: Option<&'a super::Staged>,
    /// A task drawn without its name, to leave its handles clear
    pub nameless: Option<Mark>,
    /// The item being edited, drawn faintly where it was
    pub ghosted: Option<Mark>,
    pub links: &'a [Link],
    /// The item, alpha and rgb of a flashing outline
    pub flash: Option<(Mark, f64, &'static str)>,
    /// The violation note's lines and the pointer
    pub tip: Option<(&'a [String], (f64, f64))>,
    /// How much of the header's left is under the page's buttons, kept clear by month names
    pub label_left: f64,
    /// When split by person, the band whose links are drawn: the pointer's, or the selection's
    pub focus: Option<usize>,
    /// Selected with `selected`, by shift clicks or a selection box
    pub also: &'a [Mark],
}

// Frame supporting types {{{
#[derive(Default)]
pub struct Hits {
    items: Vec<(Mark, Rect)>,
    violations: Vec<(Mark, Rect)>,
    /// A group's name strip, and the arrow in it that folds the group
    headers: Vec<(Mark, Rect, Rect)>,
    /// How far the layers they were found on have moved on screen since
    pub offset: (f64, f64),
}

/// Text drawn over the layers, since its colour depends on the pointer
pub struct Label {
    pub mark: Mark,
    pub words: String,
    pub x: f64,
    pub y: f64,
    pub font: &'static str,
    pub colour: &'static str,
    pub hovered: &'static str,
    pub clip: Option<Rect>,
}

#[derive(Default)]
pub struct Found {
    pub hits: Hits,
    pub labels: Vec<Label>,
}

/// Where lines meet an item
#[derive(Clone, Copy)]
struct Geometry {
    start: (f64, f64),
    end: (f64, f64),
}

/// What is outlined besides the hovered item
struct Marked {
    before: Vec<Mark>,
    after: Vec<Mark>,
    /// Everything inside the hovered group, in the order placed
    inside: Vec<Mark>,
    /// The same, to look up
    within: HashSet<Mark>,
    /// The group the edited item is in
    holds: Option<Mark>,
    chain: Vec<Mark>,
    /// The hovered and the selected milestone's copies in the other plans shown
    hovered_twins: Vec<Mark>,
    selected_twins: Vec<Mark>,
}

/// To outline an item again when something marks it
enum Shape {
    Round(Rect, f64),
    Diamond(f64, f64, f64),
}
// }}}

// impl Hits {{{
impl Hits {
    fn shifted(&self, r: Rect) -> Rect {
        Rect {
            x: r.x + self.offset.0,
            y: r.y + self.offset.1,
            ..r
        }
    }

    /// Warnings first, then items, then group names; the bool is whether it is on a group's
    /// fold arrow
    pub fn hit(&self, x: f64, y: f64) -> Option<(Mark, bool)> {
        let (x, y) = (x - self.offset.0, y - self.offset.1);
        let over = |list: &[(Mark, Rect)]| {
            list.iter()
                .rev()
                .find(|(_, r)| r.contains(x, y))
                .map(|(m, _)| *m)
        };
        over(&self.violations)
            .or_else(|| over(&self.items))
            .map(|m| (m, false))
            .or_else(|| {
                self.headers
                    .iter()
                    .rev()
                    .find(|(_, strip, _)| strip.contains(x, y))
                    .map(|(m, _, arrow)| (*m, arrow.contains(x, y)))
            })
    }

    pub fn items(&self) -> impl Iterator<Item = (Mark, Rect)> + '_ {
        self.items.iter().map(|(m, r)| (*m, self.shifted(*r)))
    }

    pub fn violations(&self) -> impl Iterator<Item = (Mark, Rect)> + '_ {
        self.violations.iter().map(|(m, r)| (*m, self.shifted(*r)))
    }

    pub fn headers(&self) -> impl Iterator<Item = (Mark, Rect, Rect)> + '_ {
        self.headers
            .iter()
            .map(|(m, strip, arrow)| (*m, self.shifted(*strip), self.shifted(*arrow)))
    }
}
// }}}

// helpers {{{
fn path_round(ctx: &Pen, r: Rect, radius: f64) {
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
    ctx.begin_path();
    ctx.move_to(r.x + radius, r.y);
    ctx.line_to(r.x + r.w - radius, r.y);
    ctx.quadratic_curve_to(r.x + r.w, r.y, r.x + r.w, r.y + radius);
    ctx.line_to(r.x + r.w, r.y + r.h - radius);
    ctx.quadratic_curve_to(r.x + r.w, r.y + r.h, r.x + r.w - radius, r.y + r.h);
    ctx.line_to(r.x + radius, r.y + r.h);
    ctx.quadratic_curve_to(r.x, r.y + r.h, r.x, r.y + r.h - radius);
    ctx.line_to(r.x, r.y + radius);
    ctx.quadratic_curve_to(r.x, r.y, r.x + radius, r.y);
    ctx.close_path();
}

fn path_diamond(ctx: &Pen, cx: f64, cy: f64, r: f64) {
    ctx.begin_path();
    ctx.move_to(cx, cy - r);
    ctx.line_to(cx + r, cy);
    ctx.line_to(cx, cy + r);
    ctx.line_to(cx - r, cy);
    ctx.close_path();
}

fn text(ctx: &Pen, colour: &str, font: &str, words: &str, x: f64, y: f64) {
    ctx.set_fill_style_str(colour);
    ctx.set_font(font);
    let _ = ctx.fill_text(words, x, y);
}

fn clip_rect(ctx: &Pen, r: Rect) {
    ctx.begin_path();
    ctx.rect(r.x, r.y, r.w, r.h);
    ctx.clip();
}
// }}}

// impl Marked {{{
impl Marked {
    fn of(frame: &Frame) -> Self {
        let linked = |role: Role| frame.links.iter().filter(move |l| l.role == role);
        let placed = &frame.scene.arrangement.placed;
        let group = placed
            .iter()
            .find(|p| p.kind == Kind::Group && Some(p.mark) == frame.hover);
        // a link to a group's start or end is shown by its diamond, not by outlining the group
        let before = linked(Role::Before)
            .filter(|l| !matches!(l.from, Anchor::Start(PlanNode::TaskGroup(_))))
            .map(|l| mark_of(l.from));
        let after = linked(Role::After)
            .filter(|l| !matches!(l.to, Anchor::End(PlanNode::TaskGroup(_))))
            .map(|l| mark_of(l.to));
        let (before, after) = match frame.staged {
            Some(staged) => (staged.before.clone(), staged.after.clone()),
            None => (before.collect(), after.collect()),
        };
        // a group's block takes the lanes under its name over its days, and deeper; the lanes
        // are used by others before and after it
        let inside: Vec<Mark> = group
            .map(|g| {
                placed
                    .iter()
                    .filter(|p| p.lane > g.lane && p.lane < g.lane + g.lanes)
                    .filter(|p| p.depth > g.depth && p.span.0 >= g.span.0 && p.span.1 <= g.span.1)
                    .map(|p| p.mark)
                    .collect()
            })
            .unwrap_or_default();
        let twins = |of: Option<Mark>| {
            of.and_then(|m| frame.scene.shared.get(&m))
                .cloned()
                .unwrap_or_default()
        };
        Self {
            hovered_twins: twins(frame.hover),
            selected_twins: twins(frame.selected),
            holds: frame.staged.and_then(|s| s.group),
            before,
            after,
            chain: linked(Role::Chain)
                .flat_map(|l| [mark_of(l.from), mark_of(l.to)])
                .collect(),
            within: inside.iter().copied().collect(),
            inside,
        }
    }
}
// }}}

// border {{{
/// Colour, width, and whether to add a target glow, which a target gets when another outline
/// takes the place of its own
fn border(frame: &Frame, mark: Mark, target: bool, marked: &Marked) -> Option<(String, f64, bool)> {
    match frame.flash {
        Some((flashed, alpha, rgb)) if flashed == mark => {
            return Some((format!("rgba({rgb},{alpha})"), 4.0, false));
        }
        _ => {}
    }
    let hovered = frame.hover == Some(mark) || marked.hovered_twins.contains(&mark);
    let selected = frame.selected == Some(mark) || marked.selected_twins.contains(&mark);
    let (colour, width) = if marked.chain.contains(&mark) {
        (CHAIN, 3.5)
    } else if hovered && !selected && frame.selected.is_some() {
        // with something else selected, an item not chained to it is only looked at
        (LOOKED, 3.0)
    } else if hovered || selected || frame.also.contains(&mark) {
        (HOVERED, 3.5)
    } else if marked.within.contains(&mark) || marked.holds == Some(mark) {
        (INSIDE, 3.0)
    } else if marked.before.contains(&mark) {
        (BEFORE, 3.0)
    } else if marked.after.contains(&mark) {
        (AFTER, 3.0)
    } else if target {
        return Some((TARGET.to_string(), 3.0, false));
    } else {
        return None;
    };
    Some((colour.to_string(), width, target))
}
// }}}

// helpers {{{
fn mark_of(anchor: Anchor) -> Mark {
    match anchor {
        Anchor::Start(node) | Anchor::End(node) => node,
    }
}

fn visible(frame: &Frame, p: &Placed) -> bool {
    let vp = frame.viewport;
    let top = vp.lane_top(p.lane);
    if top + ROW_HEIGHT * p.lanes as f64 <= frame.top || top >= frame.height {
        return false;
    }
    // milestone names and warnings run past the item's end
    let long = p.violated || matches!(p.kind, Kind::Milestone);
    let reach = if long { 600.0 } else { 40.0 };
    let start = frame.scene.origin;
    let offset = |date: NaiveDate| (date - start).num_days() as f64;
    let (from, to) = (vp.x(offset(p.span.0)), vp.x(offset(p.span.1)));
    to + reach > 0.0 && from < frame.width + 40.0
}
// }}}

// paint_back {{{
/// The background, today, day lines and group boxes
pub fn paint_back(ctx: &Pen, frame: &Frame, found: &mut Found) {
    ctx.set_fill_style_str(BACKGROUND);
    ctx.fill_rect(0.0, 0.0, frame.width, frame.height);
    ctx.set_line_width(1.0);
    let start = frame.scene.origin;
    let vp = frame.viewport;
    let today_x = vp.x((frame.today - start).num_days() as f64);
    if today_x + vp.day_width > 0.0 && today_x < frame.width {
        ctx.set_fill_style_str(TODAY_BAND);
        ctx.fill_rect(today_x, 0.0, vp.day_width, frame.height);
    }
    // one path per colour
    let (first, last) = vp.visible_days(frame.width);
    let (mut days, mut months) = (Vec::new(), Vec::new());
    for offset in first..=last {
        let Some(date) = start.checked_add_signed(chrono::Duration::days(offset)) else {
            continue;
        };
        let x = vp.x(offset as f64);
        if date.day() == 1 {
            &mut months
        } else {
            &mut days
        }
        .push(x);
    }
    for (xs, colour) in [(days, GRID), (months, MONTH_LINE)] {
        ctx.set_stroke_style_str(colour);
        ctx.begin_path();
        for x in xs {
            ctx.move_to(x, 0.0);
            ctx.line_to(x, frame.height);
        }
        ctx.stroke();
    }
    paint_bands(ctx, frame);
    // a line over each open plan but the first of its run; folded plans are shaded strips
    // instead, apart from each other, with the day lines showing through
    ctx.set_stroke_style_str(PLAN_LINE);
    ctx.set_fill_style_str(FOLDED);
    ctx.begin_path();
    let mut above: Option<usize> = None;
    for band in &frame.scene.plan_bands {
        let top = vp.lane_top(band.lane);
        let follows = above == Some(band.lane);
        above = Some(band.lane + band.lanes);
        if top + ROW_HEIGHT < 0.0 || top > frame.height {
            continue;
        }
        if band.collapsed {
            ctx.fill_rect(0.0, top + 2.0, frame.width, ROW_HEIGHT - 4.0);
        } else if follows {
            ctx.move_to(0.0, top + 0.5);
            ctx.line_to(frame.width, top + 0.5);
        }
    }
    ctx.stroke();
    let marked = Marked::of(frame);
    for p in &frame.scene.arrangement.placed {
        if p.kind == Kind::Group && visible(frame, p) {
            let rect = group_box(frame, p);
            paint_group(ctx, frame, p, rect, &marked, found);
        }
    }
}
// }}}

// paint_bands {{{
fn paint_bands(ctx: &Pen, frame: &Frame) {
    let vp = frame.viewport;
    let start = frame.scene.origin;
    let (first, last) = vp.visible_days(frame.width);
    for section in &frame.scene.sections {
        let top = vp.lane_top(section.lane);
        let bottom = top + ROW_HEIGHT * section.lanes as f64;
        if bottom <= frame.top || top >= frame.height {
            continue;
        }
        ctx.set_fill_style_str(BAND);
        ctx.fill_rect(0.0, top, frame.width, BAND_HEIGHT);
        let skip = (section.from - start).num_days();
        let radius = (vp.day_width.min(BAND_HEIGHT) / 2.0 - 3.0).min(11.0);
        let booked_days = section
            .days
            .iter()
            .position(|d| d.booked > 0)
            .zip(section.days.iter().rposition(|d| d.booked > 0));
        if radius >= 3.0 {
            for offset in first.max(skip)..=last {
                let at = (offset - skip) as usize;
                let Some(load) = section.days.get(at) else {
                    continue;
                };
                if !has_pie(&section.days, booked_days, at) {
                    continue;
                }
                let cx = vp.x(offset as f64) + vp.day_width / 2.0;
                paint_pie(ctx, (cx, top + BAND_HEIGHT / 2.0), radius, *load);
            }
        }
    }
}

/// Whether a day has a pie: every working day from a person's first booked day to their last
fn has_pie(days: &[Load], booked: Option<(usize, usize)>, at: usize) -> bool {
    let (Some((first, last)), Some(day)) = (booked, days.get(at)) else {
        return false;
    };
    (first..=last).contains(&at) && (day.booked > 0 || day.capacity > 0)
}

/// Green when booked for exactly their hours, orange under, red over; hours past eight go round a ring
pub fn paint_pie(ctx: &Pen, (cx, cy): (f64, f64), radius: f64, load: Load) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let Load {
        booked,
        shown,
        capacity,
    } = load;
    let colour = match booked.cmp(&u32::from(capacity)) {
        std::cmp::Ordering::Greater => "#e57373",
        std::cmp::Ordering::Equal => "#43c463",
        std::cmp::Ordering::Less => "#c98a3c",
    };
    let over = booked.saturating_sub(8).min(8);
    let angle = |hours: u32| TAU * f64::from(hours.min(8)) / 8.0 - FRAC_PI_2;
    let full = radius + 2.0;
    let sector = |from: u32, to: u32, radius: f64| {
        ctx.begin_path();
        // a whole circle has no edges in to the centre
        if to.min(8) - from >= 8 {
            let _ = ctx.arc(cx, cy, radius, 0.0, TAU);
            return;
        }
        ctx.move_to(cx, cy);
        let _ = ctx.arc(cx, cy, radius, angle(from), angle(to));
        ctx.close_path();
    };
    // round from the top: this chart's hours, those on other plans hatched in an outline, the
    // hours still free in grey, and the hours the person does not have left clear
    let fillable = u32::from(capacity).min(8);
    if booked < fillable {
        sector(booked, fillable, full);
        // the path is set already, so moving the drawing only moves the shade
        ctx.save();
        let _ = ctx.translate(cx, cy);
        if let Some(shade) = ctx.pie_shade(full) {
            ctx.set_fill_style_canvas_gradient(&shade);
        }
        ctx.fill();
        ctx.restore();
    }
    if shown > 0 {
        sector(0, shown, full);
        ctx.set_fill_style_str(colour);
        ctx.fill();
    }
    if booked > shown && shown < 8 {
        ctx.save();
        sector(shown, booked, full - 1.0);
        ctx.clip();
        ctx.set_stroke_style_str("#66666c");
        ctx.set_line_width(1.8);
        ctx.begin_path();
        let mut x = cx - 2.0 * full;
        while x < cx + full {
            ctx.move_to(x, cy + full);
            ctx.line_to(x + 2.0 * full, cy - full);
            x += 5.5;
        }
        ctx.stroke();
        ctx.restore();
        // inset by half the line so the outline stays within the pie
        sector(shown, booked, full - 1.0);
        ctx.set_line_width(2.0);
        ctx.set_stroke_style_str("#7a7a80");
        ctx.stroke();
    }
    if over > 0 {
        ctx.set_line_width(1.5);
        ctx.set_stroke_style_str(colour);
        ctx.begin_path();
        let _ = ctx.arc(cx, cy, full + 2.5, -FRAC_PI_2, angle(over));
        ctx.stroke();
    }
    ctx.set_line_width(1.0);
}
// }}}

// paint_names {{{
/// People's names stick to the left edge, and to the top while their band is in sight
pub fn paint_names(ctx: &Pen, frame: &Frame) -> Names {
    let vp = frame.viewport;
    ctx.set_text_baseline("middle");
    let mut rows = Vec::new();
    let mut people = Vec::new();
    for band in &frame.scene.plan_bands {
        let top = vp.lane_top(band.lane);
        if top + ROW_HEIGHT <= frame.top || top >= frame.height {
            continue;
        }
        let cy = top + ROW_HEIGHT / 2.0;
        let font = "bold 13px sans-serif";
        ctx.set_font(font);
        let width = ctx.text_width(&band.name);
        let colour = if band.collapsed { "#8a8a8e" } else { "#d8d8d8" };
        text(ctx, colour, font, &band.name, 12.0, cy + 0.5);
        let arrow = if band.collapsed { "▸" } else { "▾" };
        text(
            ctx,
            "#8a8a8e",
            "12px sans-serif",
            arrow,
            12.0 + width + 8.0,
            cy + 0.5,
        );
        let mark = PlanNode::TaskGroup(crate::gantt::scene::plan_mark(band.id));
        let name = Rect {
            x: 6.0,
            y: top,
            w: width + 12.0,
            h: ROW_HEIGHT,
        };
        let row = Rect {
            x: 0.0,
            y: top,
            w: frame.width,
            h: ROW_HEIGHT,
        };
        rows.push((mark, name, row));
    }
    for section in &frame.scene.sections {
        let top = vp.lane_top(section.lane);
        let bottom = top + ROW_HEIGHT * section.lanes as f64;
        let y = top.max(frame.top).min(bottom - ROW_HEIGHT);
        if bottom <= frame.top || y >= frame.height {
            continue;
        }
        ctx.set_font("bold 13px sans-serif");
        let width = ctx.text_width(&section.name);
        let pill = Rect {
            x: 6.0,
            y: y + 3.0,
            w: width + if section.face { 44.0 } else { 24.0 },
            h: BAND_HEIGHT - 6.0,
        };
        let (cx, cy) = (pill.x + pill.h / 2.0, pill.y + pill.h / 2.0);
        if section.face {
            path_round(ctx, pill, pill.h / 2.0);
            ctx.set_fill_style_str("rgba(30,30,32,0.94)");
            ctx.fill();
            ctx.set_stroke_style_str(BAND_LINE);
            ctx.stroke();
        }
        // a name alone is set in line with the plan names, with no pill
        if !section.face {
            text(
                ctx,
                "#ddd",
                "bold 13px sans-serif",
                &section.name,
                12.0,
                cy + 0.5,
            );
            continue;
        }
        people.push((section.who, pill));
        ctx.begin_path();
        let _ = ctx.arc(cx, cy, pill.h / 2.0 - 3.0, 0.0, std::f64::consts::TAU);
        ctx.set_fill_style_str(crate::person::face_of(section.who));
        ctx.fill();
        ctx.set_text_align("center");
        text(
            ctx,
            "#fff",
            "bold 10px sans-serif",
            &crate::person::initials(&section.name),
            cx,
            cy + 0.5,
        );
        ctx.set_text_align("left");
        text(
            ctx,
            "#ddd",
            "bold 13px sans-serif",
            &section.name,
            pill.x + pill.h + 6.0,
            cy + 0.5,
        );
    }
    ctx.set_text_baseline("alphabetic");
    Names {
        plans: rows,
        people,
    }
}

/// Where the names drawn over the chart are, to click
#[derive(Default)]
pub struct Names {
    /// A plan row's mark, its name (which opens the plan) and the whole row (which folds it)
    pub plans: Vec<(Mark, Rect, Rect)>,
    /// A person's pill, which opens their window
    pub people: Vec<(uuid::Uuid, Rect)>,
}
// }}}

// paint_nodes {{{
pub fn paint_nodes(ctx: &Pen, frame: &Frame, found: &mut Found) {
    let start = frame.scene.origin;
    let offset = |date: NaiveDate| (date - start).num_days() as f64;
    let marked = Marked::of(frame);
    // what is in each lane, and the groups, for where milestones' names stop
    let mut lanes: HashMap<usize, Vec<&Placed>> = HashMap::new();
    let mut groups: Vec<&Placed> = Vec::new();
    for p in &frame.scene.arrangement.placed {
        match p.kind {
            Kind::Group => groups.push(p),
            _ => lanes.entry(p.lane).or_default().push(p),
        }
    }
    let around = Around { lanes, groups };
    for p in &frame.scene.arrangement.placed {
        if p.kind == Kind::Group || !visible(frame, p) {
            continue;
        }
        let (from, to) = (offset(p.span.0), offset(p.span.1));
        match (p.mark, p.kind) {
            (_, Kind::Milestone) => paint_milestone(ctx, frame, p, from, &marked, &around, found),
            _ => paint_bar(ctx, frame, p, (from, to), &marked, &mut found.hits),
        }
    }
}
// }}}

// impl Shape {{{
impl Shape {
    fn of(frame: &Frame, p: &Placed) -> Self {
        let start = frame.scene.origin;
        let offset = |date: NaiveDate| (date - start).num_days() as f64;
        let vp = frame.viewport;
        match p.kind {
            Kind::Group => Shape::Round(group_box(frame, p), 8.0),
            Kind::Milestone => {
                let (cx, cy) = vp.start_centre(offset(p.span.0), p.lane);
                Shape::Diamond(cx, cy, 10.0)
            }
            Kind::Task | Kind::Buffer => {
                Shape::Round(vp.bar(offset(p.span.0), offset(p.span.1), p.lane), RADIUS)
            }
        }
    }

    fn trace(&self, ctx: &Pen) {
        match *self {
            Shape::Round(rect, radius) => path_round(ctx, rect, radius),
            Shape::Diamond(x, y, r) => path_diamond(ctx, x, y, r),
        }
    }

    fn shows(&self, width: f64, height: f64) -> bool {
        let (x, y, w, h) = match *self {
            Shape::Round(r, _) => (r.x, r.y, r.w, r.h),
            Shape::Diamond(x, y, r) => (x - r, y - r, 2.0 * r, 2.0 * r),
        };
        x + w > -4.0 && x < width + 4.0 && y + h > -4.0 && y < height + 4.0
    }
}
// }}}

// paint_selection {{{
/// A faint box round everything selected, when that is more than one item. It goes under the
/// items, and is kept to the chart below its header.
pub fn paint_selection(ctx: &Pen, frame: &Frame) {
    const PAD: f64 = 6.0;
    let marks: HashSet<Mark> = frame.also.iter().copied().chain(frame.selected).collect();
    if marks.len() < 2 {
        return;
    }
    let shown = frame.scene.arrangement.placed.iter();
    let edges = shown
        .filter(|p| marks.contains(&p.mark))
        .map(|p| match Shape::of(frame, p) {
            Shape::Round(r, _) => (r.x, r.y, r.x + r.w, r.y + r.h),
            Shape::Diamond(x, y, r) => (x - r, y - r, x + r, y + r),
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    let Some((left, top, right, bottom)) = edges else {
        return;
    };
    ctx.save();
    let chart = Rect {
        x: 0.0,
        y: frame.top,
        w: frame.width,
        h: (frame.height - frame.top).max(0.0),
    };
    clip_rect(ctx, chart);
    let around = Rect {
        x: left - PAD,
        y: top - PAD,
        w: right - left + 2.0 * PAD,
        h: bottom - top + 2.0 * PAD,
    };
    path_round(ctx, around, 10.0);
    ctx.set_fill_style_str(SELECTION);
    ctx.fill();
    ctx.restore();
}
// }}}

// paint_marks {{{
/// Outlines and label colours that depend on the pointer, selection and flash. `by` is how far
/// the layers have moved since they were drawn.
pub fn paint_marks(ctx: &Pen, frame: &Frame, labels: &[Label], by: (f64, f64)) {
    let marked = Marked::of(frame);
    let flashed = frame.flash.map(|f| f.0);
    let mut marks: Vec<Mark> = frame.also.to_vec();
    marks.extend(
        [
            frame.hover,
            frame.selected,
            flashed,
            marked.holds,
            frame.nameless,
        ]
        .into_iter()
        .flatten(),
    );
    for list in [&marked.chain, &marked.before, &marked.after] {
        marks.extend(list.iter().copied());
    }
    marks.extend(marked.inside.iter().copied());
    marks.extend(
        marked
            .hovered_twins
            .iter()
            .chain(&marked.selected_twins)
            .copied(),
    );
    // one pass over what is placed, as a hovered group can mark hundreds
    let mut copies: HashMap<Mark, Vec<&Placed>> = marks.iter().map(|m| (*m, Vec::new())).collect();
    for p in &frame.scene.arrangement.placed {
        if let Some(found) = copies.get_mut(&p.mark) {
            found.push(p);
        }
    }
    let mut seen: HashSet<Mark> = HashSet::new();
    for mark in marks {
        if !seen.insert(mark) {
            continue;
        }
        for p in copies.get(&mark).into_iter().flatten().copied() {
            let shape = Shape::of(frame, p);
            if !shape.shows(frame.width, frame.height) {
                continue;
            }
            // redraw the bar over the cached one to hide its name
            if frame.nameless == Some(mark) && p.kind == Kind::Task {
                let ghost = frame.ghosted == Some(mark);
                shape.trace(ctx);
                if ghost {
                    ctx.set_fill_style_str(BACKGROUND);
                    ctx.fill();
                    ctx.set_global_alpha(0.4);
                }
                ctx.set_fill_style_str(look_colour(p.look));
                ctx.fill();
                ctx.set_global_alpha(1.0);
            }
            shape.trace(ctx);
            stroke_border(ctx, border(frame, mark, p.target, &marked));
        }
    }
    ctx.save();
    ctx.translate(by.0, by.1).ok();
    for label in labels {
        let hovered = frame.hover == Some(label.mark);
        if let Some(clip) = label.clip {
            ctx.save();
            clip_rect(ctx, clip);
        }
        ctx.set_text_baseline("middle");
        text(
            ctx,
            if hovered { label.hovered } else { label.colour },
            label.font,
            &label.words,
            label.x,
            label.y,
        );
        if label.clip.is_some() {
            ctx.restore();
        }
    }
    ctx.restore();
    ctx.set_text_baseline("alphabetic");
}
// }}}

// paint_notes {{{
pub fn paint_notes(ctx: &Pen, frame: &Frame) {
    if let Some((lines, pointer)) = frame.tip {
        paint_tip(ctx, lines, pointer, frame.width, frame.height);
    }
}
// }}}

// paint_header {{{
pub fn paint_header(ctx: &Pen, frame: &Frame) {
    let start = frame.scene.origin;
    let vp = frame.viewport;
    ctx.set_fill_style_str(HEADER);
    ctx.fill_rect(0.0, 0.0, frame.width, HEADER_HEIGHT);
    let (first, last) = vp.visible_days(frame.width);
    let today = (frame.today - start).num_days();
    let mut month_from: Option<NaiveDate> = None;
    let day_row = HEADER_HEIGHT - MONTH_HEIGHT;
    for offset in first..=last {
        let Some(date) = start.checked_add_signed(chrono::Duration::days(offset)) else {
            continue;
        };
        let x = vp.x(offset as f64);
        let this_month = date.with_day(1).unwrap_or(date);
        if month_from != Some(this_month) {
            month_from = Some(this_month);
            paint_month(ctx, frame, start, this_month);
        }
        let weekend = matches!(date.weekday(), Weekday::Sat | Weekday::Sun);
        ctx.set_fill_style_str(if weekend { WEEKEND } else { HEADER });
        ctx.fill_rect(x, MONTH_HEIGHT, vp.day_width, day_row);
        let colour = if offset == today {
            TODAY_TEXT
        } else if weekend {
            "#555"
        } else {
            "#aaa"
        };
        if vp.day_width >= 18.0 {
            ctx.set_text_align("center");
            text(
                ctx,
                colour,
                "12px sans-serif",
                &date.day().to_string(),
                x + vp.day_width / 2.0,
                43.0,
            );
            ctx.set_text_align("left");
        }
        ctx.set_stroke_style_str(if date.day() == 1 { MONTH_LINE } else { GRID });
        ctx.begin_path();
        ctx.move_to(x, if date.day() == 1 { 0.0 } else { MONTH_HEIGHT });
        ctx.line_to(x, HEADER_HEIGHT);
        ctx.stroke();
    }
    ctx.set_stroke_style_str(BORDER);
    ctx.begin_path();
    ctx.move_to(0.0, HEADER_HEIGHT);
    ctx.line_to(frame.width, HEADER_HEIGHT);
    ctx.stroke();
}
// }}}

// paint_month {{{
/// Sticky at the chart's left edge until the month's end pushes it out
fn paint_month(ctx: &Pen, frame: &Frame, start: NaiveDate, month: NaiveDate) {
    let vp = frame.viewport;
    let next = month
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(month);
    let from = vp.x((month - start).num_days() as f64);
    let to = vp.x((next - start).num_days() as f64);
    let label = format!("{} {}", format::month(month), month.year());
    ctx.set_font("13px sans-serif");
    let width = ctx.measure_text(&label).map_or(0.0, |m| m.width());
    let x = (from + 4.0)
        .max(frame.label_left + 4.0)
        .min(to - width - 4.0);
    if x + width > 0.0 && x < frame.width && x >= from {
        text(ctx, "#888", "13px sans-serif", &label, x, 15.0);
    }
}
// }}}

// paint_group {{{
fn paint_group(
    ctx: &Pen,
    frame: &Frame,
    p: &Placed,
    rect: Rect,
    marked: &Marked,
    found: &mut Found,
) {
    path_round(ctx, rect, 8.0);
    ctx.set_fill_style_str(GROUP_FILL);
    ctx.fill();
    let line = Some((GROUP_LINE.to_string(), 1.0, false));
    stroke_border(ctx, border(frame, p.mark, p.target, marked).or(line));

    let lane_top = frame.viewport.lane_top(p.lane);
    let strip = Rect {
        x: rect.x,
        y: lane_top,
        w: rect.w,
        h: ROW_HEIGHT,
    };
    let arrow = Rect {
        x: rect.x + 4.0,
        y: lane_top + 4.0,
        w: 20.0,
        h: ROW_HEIGHT - 8.0,
    };
    let label = if p.collapsed {
        format!("▸  {} ({})", p.name, p.members)
    } else {
        format!("▾  {}", p.name)
    };
    found.labels.push(Label {
        mark: p.mark,
        words: label,
        x: rect.x + 8.0,
        y: lane_top + ROW_HEIGHT / 2.0,
        font: "13px sans-serif",
        colour: "#aaa",
        hovered: "#f5d040",
        clip: Some(Rect {
            x: rect.x + 4.0,
            y: lane_top,
            w: (rect.w - 8.0).max(0.0),
            h: ROW_HEIGHT,
        }),
    });
    found.hits.headers.push((p.mark, strip, arrow));
}
// }}}

// group_box {{{
/// Wider than its bar by nesting level, and as tall as its lanes
fn group_box(frame: &Frame, p: &Placed) -> Rect {
    group_rect(frame.viewport, frame.scene.origin, p)
}

pub fn group_rect(vp: Viewport, start: NaiveDate, p: &Placed) -> Rect {
    let offset = |date: NaiveDate| (date - start).num_days() as f64;
    let bar = vp.bar(offset(p.span.0), offset(p.span.1), p.lane);
    let expand = 4.0 + 4.0 * f64::from(p.levels);
    // nested groups share top and bottom lines; only the sides step out
    let inset = 2.0;
    Rect {
        x: bar.x - expand,
        y: vp.lane_top(p.lane) + inset,
        w: bar.w + 2.0 * expand,
        h: ROW_HEIGHT * p.lanes as f64 - 2.0 * inset,
    }
}
// }}}

// locate {{{
/// Where lines meet an item, and a group's box
/// Split by person, only within the focused band: links to other people are not drawn
fn locate(frame: &Frame, mark: Mark) -> Option<(Geometry, Option<Rect>)> {
    let p = frame.scene.placed_in(mark, frame.focus)?;
    if p.kind == Kind::Group {
        let rect = group_box(frame, p);
        let middle = rect.y + rect.h / 2.0;
        let geometry = Geometry {
            start: (rect.x, middle),
            end: (rect.x + rect.w, middle),
        };
        return Some((geometry, Some(rect)));
    }
    let start = frame.scene.origin;
    let offset = |date: NaiveDate| (date - start).num_days() as f64;
    let vp = frame.viewport;
    let geometry = Geometry {
        start: vp.start_centre(offset(p.span.0), p.lane),
        end: vp.end_centre(offset(p.span.1), p.lane),
    };
    Some((geometry, None))
}
// }}}

// paint_links {{{
pub fn paint_links(ctx: &Pen, frame: &Frame) {
    ctx.set_line_width(1.5);
    // where lines meet a group's edge
    let mut diamonds: Vec<(Mark, (f64, f64), &str)> = Vec::new();
    for link in frame.links {
        let (Some((from, _)), Some((to, _))) = (
            locate(frame, mark_of(link.from)),
            locate(frame, mark_of(link.to)),
        ) else {
            continue;
        };
        let from_point = match link.from {
            Anchor::Start(_) => from.start,
            Anchor::End(_) => from.end,
        };
        let to_point = match link.to {
            Anchor::Start(_) => to.start,
            Anchor::End(_) => to.end,
        };
        let (line, solid) = match link.role {
            Role::Before => (BEFORE_LINE, BEFORE),
            Role::After => (AFTER_LINE, AFTER),
            Role::Chain => (CHAIN_LINE, CHAIN),
        };
        ctx.set_stroke_style_str(line);
        ctx.begin_path();
        ctx.move_to(from_point.0, from_point.1);
        ctx.line_to(to_point.0, to_point.1);
        ctx.stroke();
        for (anchor, point) in [(link.from, from_point), (link.to, to_point)] {
            if matches!(
                anchor,
                Anchor::Start(PlanNode::TaskGroup(_)) | Anchor::End(PlanNode::TaskGroup(_))
            ) {
                diamonds.push((mark_of(anchor), point, solid));
            }
        }
    }
    // the group's border glows from the edge a line meets, fading over a quarter of its width,
    // unless it is hovered
    for (mark, (x, _), colour) in &diamonds {
        let (Some(group), false) = (
            locate(frame, *mark).and_then(|g| g.1),
            frame.hover == Some(*mark),
        ) else {
            continue;
        };
        let reach = group.w * 0.25;
        let left = (*x - group.x).abs() < (*x - group.x - group.w).abs();
        let inward = if left { *x + reach } else { *x - reach };
        let glow = ctx.create_linear_gradient(*x, 0.0, inward, 0.0);
        let _ = glow.add_color_stop(0.0, colour);
        let _ = glow.add_color_stop(1.0, &faded(colour));
        ctx.set_stroke_style_canvas_gradient(&glow);
        ctx.set_line_width(3.0);
        path_round(ctx, group, 8.0);
        ctx.stroke();
    }
    for (_, (x, y), colour) in diamonds {
        path_diamond(ctx, x, y, 5.0);
        ctx.set_fill_style_str(colour);
        ctx.fill();
    }
    ctx.set_line_width(1.0);
}
// }}}

// helpers {{{
/// `#rrggbb` at zero alpha, so a gradient fades out without going through black
fn faded(hex: &str) -> String {
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    format!("rgba({},{},{},0)", channel(1), channel(3), channel(5))
}

fn stroke_border(ctx: &Pen, outline: Option<(String, f64, bool)>) {
    if let Some((colour, width, glow)) = outline {
        if glow {
            ctx.set_global_alpha(0.55);
            ctx.set_stroke_style_str(TARGET);
            ctx.set_line_width(width + 6.0);
            ctx.stroke();
            ctx.set_global_alpha(1.0);
        }
        ctx.set_stroke_style_str(&colour);
        ctx.set_line_width(width);
        ctx.stroke();
        ctx.set_line_width(1.0);
    }
}
// }}}

// paint_bar {{{
fn paint_bar(
    ctx: &Pen,
    frame: &Frame,
    p: &Placed,
    (from, to): (f64, f64),
    marked: &Marked,
    hits: &mut Hits,
) {
    let rect = frame.viewport.bar(from, to, p.lane);
    if p.kind == Kind::Buffer {
        match p.mark {
            PlanNode::PlanDelay(_) => paint_delay(ctx, frame, p, rect, marked, hits),
            _ => paint_buffer(ctx, frame, p, rect, marked, hits),
        }
        return;
    }
    path_round(ctx, rect, RADIUS);
    ctx.set_fill_style_str(look_colour(p.look));
    ctx.fill();
    path_round(ctx, rect, RADIUS);
    stroke_border(ctx, border(frame, p.mark, p.target, marked));

    let colour = if p.look == Look::InProgress {
        "rgba(0,0,0,0.85)"
    } else {
        "rgba(255,255,255,0.9)"
    };
    ctx.set_font("16px sans-serif");
    // clipping is slow, so only when the name does not fit
    let clipped = ctx.text_width(&p.name) + 10.0 > rect.w;
    if clipped {
        ctx.save();
        clip_rect(
            ctx,
            Rect {
                x: rect.x + 4.0,
                y: rect.y,
                w: (rect.w - 8.0).max(0.0),
                h: rect.h,
            },
        );
    }
    ctx.set_text_baseline("middle");
    text(
        ctx,
        colour,
        "16px sans-serif",
        &p.name,
        rect.x + 6.0,
        rect.y + rect.h / 2.0,
    );
    ctx.set_text_baseline("alphabetic");
    if clipped {
        ctx.restore();
    }
    hits.items.push((p.mark, rect));
    if p.violated {
        paint_violation(
            ctx,
            p.mark,
            rect.x + rect.w + 10.0,
            rect.y + rect.h / 2.0,
            hits,
        );
    }
}
// }}}

// paint_buffer {{{
/// Dotted until its start day is set, then solid
fn paint_buffer(
    ctx: &Pen,
    frame: &Frame,
    p: &Placed,
    rect: Rect,
    marked: &Marked,
    hits: &mut Hits,
) {
    if !p.pinned {
        let _ = ctx.set_line_dash(&js_sys::Array::of2(&3.0.into(), &3.0.into()));
    }
    ctx.set_stroke_style_str("#8a8a8a");
    ctx.set_line_width(1.5);
    path_round(ctx, rect, RADIUS);
    ctx.stroke();
    let _ = ctx.set_line_dash(&js_sys::Array::new());
    ctx.set_line_width(1.0);
    ctx.set_font("13px sans-serif");
    let width = ctx.measure_text(&p.name).map_or(0.0, |m| m.width());
    if width + 6.0 < rect.w {
        ctx.set_text_baseline("middle");
        text(
            ctx,
            "#bbb",
            "13px sans-serif",
            &p.name,
            rect.x + (rect.w - width) / 2.0,
            rect.y + rect.h / 2.0,
        );
        ctx.set_text_baseline("alphabetic");
    }
    path_round(ctx, rect, RADIUS);
    stroke_border(ctx, border(frame, p.mark, p.target, marked));
    hits.items.push((p.mark, rect));
}
// }}}

// paint_delay {{{
fn paint_delay(ctx: &Pen, frame: &Frame, p: &Placed, rect: Rect, marked: &Marked, hits: &mut Hits) {
    let middle = rect.y + rect.h / 2.0;
    let reach = rect.h / 2.0;
    let _ = ctx.set_line_dash(&js_sys::Array::of2(&3.0.into(), &3.0.into()));
    ctx.set_stroke_style_str("#8a8a8a");
    ctx.set_line_width(1.5);
    ctx.begin_path();
    ctx.move_to(rect.x, middle);
    ctx.line_to(rect.x + rect.w, middle);
    for x in [rect.x, rect.x + rect.w] {
        ctx.move_to(x, middle - reach);
        ctx.line_to(x, middle + reach);
    }
    ctx.stroke();
    let _ = ctx.set_line_dash(&js_sys::Array::new());
    ctx.set_line_width(1.0);
    // the name breaks the line
    ctx.set_font("13px sans-serif");
    let width = ctx.measure_text(&p.name).map_or(0.0, |m| m.width());
    let label = Rect {
        x: rect.x + (rect.w - width) / 2.0 - 3.0,
        y: middle - 8.0,
        w: width + 6.0,
        h: 16.0,
    };
    if label.w < rect.w {
        ctx.set_fill_style_str(BACKGROUND);
        ctx.fill_rect(label.x, label.y, label.w, label.h);
        ctx.set_text_baseline("middle");
        text(
            ctx,
            "#bbb",
            "13px sans-serif",
            &p.name,
            label.x + 3.0,
            middle,
        );
        ctx.set_text_baseline("alphabetic");
    }
    path_round(ctx, rect, RADIUS);
    stroke_border(ctx, border(frame, p.mark, p.target, marked));
    hits.items.push((p.mark, rect));
}
// }}}

// paint_violation {{{
fn paint_violation(ctx: &Pen, mark: Mark, x: f64, y: f64, hits: &mut Hits) {
    ctx.set_text_align("center");
    ctx.set_text_baseline("middle");
    text(ctx, PROBLEM, "bold 16px sans-serif", "!", x, y);
    ctx.set_text_align("left");
    ctx.set_text_baseline("alphabetic");
    hits.violations.push((
        mark,
        Rect {
            x: x - 8.0,
            y: y - 10.0,
            w: 16.0,
            h: 20.0,
        },
    ));
}
// }}}

// paint_milestone {{{
/// Items by lane, and the groups, which span lanes
struct Around<'a> {
    lanes: HashMap<usize, Vec<&'a Placed>>,
    groups: Vec<&'a Placed>,
}

fn paint_milestone(
    ctx: &Pen,
    frame: &Frame,
    p: &Placed,
    from: f64,
    marked: &Marked,
    around: &Around,
    found: &mut Found,
) {
    let (cx, cy) = frame.viewport.start_centre(from, p.lane);
    let r = 10.0;
    path_diamond(ctx, cx, cy, r);
    ctx.set_fill_style_str(milestone_colour(p.look));
    ctx.fill();
    path_diamond(ctx, cx, cy, r);
    stroke_border(ctx, border(frame, p.mark, p.target, marked));
    // tied to an event of a spec's lifecycle: a dot above it
    if frame.scene.tied.contains(&p.mark) {
        ctx.begin_path();
        let _ = ctx.arc(cx, cy - r - 4.0, 3.0, 0.0, std::f64::consts::TAU);
        ctx.set_fill_style_str("#4a90d9");
        ctx.fill();
    }
    let x = cx + r + 6.0 + if p.violated { 20.0 } else { 0.0 };
    // the name runs on to the right until the next thing along its lane
    let vp = frame.viewport;
    let start = frame.scene.origin;
    let in_lane = around.lanes.get(&p.lane).into_iter().flatten();
    let next = in_lane
        .chain(&around.groups)
        .copied()
        .filter(|q| q.mark != p.mark && q.span.0 >= p.span.0)
        .filter_map(|q| {
            let left = match q.kind {
                Kind::Group if (q.lane..q.lane + q.lanes).contains(&p.lane) => {
                    group_box(frame, q).x
                }
                Kind::Group => return None,
                _ if q.lane != p.lane => return None,
                Kind::Milestone => {
                    vp.x((q.span.0 - start).num_days() as f64) + vp.day_width / 2.0 - 10.0
                }
                _ => vp.x((q.span.0 - start).num_days() as f64),
            };
            (left > cx).then_some(left)
        })
        .fold(f64::INFINITY, f64::min);
    found.labels.push(Label {
        mark: p.mark,
        words: p.name.clone(),
        x,
        y: cy,
        font: "14px sans-serif",
        colour: "#bbb",
        hovered: "#f5d040",
        clip: next.is_finite().then(|| Rect {
            x,
            y: cy - ROW_HEIGHT / 2.0,
            w: (next - 6.0 - x).max(0.0),
            h: ROW_HEIGHT,
        }),
    });
    found.hits.items.push((
        p.mark,
        Rect {
            x: cx - r,
            y: cy - r,
            w: r * 2.0,
            h: r * 2.0,
        },
    ));
    if p.violated {
        paint_violation(ctx, p.mark, cx + r + 10.0, cy, &mut found.hits);
    }
}
// }}}

// paint_tip {{{
fn paint_tip(ctx: &Pen, lines: &[String], (mx, my): (f64, f64), width: f64, height: f64) {
    let (pad, line_h) = (7.0, 17.0);
    ctx.set_font("12px sans-serif");
    let widest = lines
        .iter()
        .map(|l| ctx.measure_text(l).map_or(0.0, |m| m.width()))
        .fold(0.0, f64::max);
    let (w, h) = (
        widest + pad * 2.0,
        lines.len() as f64 * line_h + pad * 2.0 - 3.0,
    );
    let mut x = mx + 14.0;
    if x + w > width - 4.0 {
        x = mx - w - 10.0;
    }
    let y = (my - h / 2.0).clamp(4.0, (height - 4.0 - h).max(4.0));
    path_round(ctx, Rect { x, y, w, h }, 4.0);
    ctx.set_fill_style_str("rgba(18,18,18,0.95)");
    ctx.fill();
    ctx.set_stroke_style_str(PROBLEM);
    ctx.set_line_width(1.5);
    ctx.stroke();
    ctx.set_line_width(1.0);
    ctx.set_text_baseline("top");
    for (i, line) in lines.iter().enumerate() {
        text(
            ctx,
            "#e8a87c",
            "12px sans-serif",
            line,
            x + pad,
            y + pad + i as f64 * line_h,
        );
    }
    ctx.set_text_baseline("alphabetic");
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_follow_the_layers_to_where_they_are_on_the_screen() {
        let node = PlanNode::Task(uuid::Uuid::from_u128(1));
        let mut hits = Hits::default();
        hits.items.push((
            node,
            Rect {
                x: 100.0,
                y: 100.0,
                w: 50.0,
                h: 20.0,
            },
        ));
        // drawn where the screen was, then the chart scrolled 30 pixels left and 10 up
        assert_eq!(hits.hit(110.0, 110.0), Some((node, false)));
        hits.offset = (-30.0, -10.0);
        assert_eq!(hits.hit(110.0, 115.0), None);
        assert_eq!(hits.hit(80.0, 100.0), Some((node, false)));
        assert_eq!(
            hits.items().next().map(|(_, r)| (r.x, r.y)),
            Some((70.0, 90.0))
        );
    }
}
// }}}
