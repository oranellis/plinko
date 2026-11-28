//! Shift-held mouse editing: the handles by the item near the pointer, and their drags.

// modules {{{
use crate::gantt::pen::Pen;
use chrono::NaiveDate;
use leptos::prelude::Callback;
use plinko::{common::dates::TimeConstraint, planner::items::dependency::PlanNode};

use crate::gantt::{arrange::Kind, layout::Rect, links::Link};
// }}}

// constants {{{
/// How close the pointer has to be to an item for its handles to show
pub const REACH: f64 = 22.0;
/// Dependency colours from the left edge (what comes before) and the right
const BEFORE: &str = "#fc1ef1";
const AFTER: &str = "#07fcd7";
const LIT: &str = "#ececf0";
const DARK: &str = "#3a3a3e";
/// Handles at rest: dim, but over a dark edge so they show on any bar
const DIM: &str = "#9a9aa0";
const HALO: &str = "rgba(18,18,20,0.85)";
const PIN: &str = "#c8e63c";
const PIN_BAND: &str = "rgba(200,230,60,0.13)";
const PIN_GONE: &str = "rgba(200,230,60,0)";
/// Length of the pinned mark along each edge
const TAG: f64 = 18.0;
const CORNER: f64 = 6.0;
/// Matching the page's button bars
const PANEL: &str = "#181818";
const LINE: &str = "#3a3a3c";
// }}}

// helpers {{{
/// Half the hit box's width and height, well beyond what is drawn
fn reach(handle: Handle) -> (f64, f64) {
    match handle {
        Handle::Move => (0.0, 0.0),
        Handle::Resize | Handle::Start => (9.0, 14.0),
        Handle::Hold(_) => (HOLD_BUTTON / 2.0, HOLD_BUTTON / 2.0),
        Handle::Link { .. } => (12.0, 12.0),
    }
}

fn direction(right: bool) -> &'static str {
    if right { AFTER } else { BEFORE }
}
// }}}
// constants {{{
/// The side of a hold button, including the room around it
pub const HOLD_BUTTON: f64 = 44.0;
/// How near the chart's edge a drag starts scrolling it
pub const EDGE: f64 = 36.0;
const COLOUR: &str = "#1e88e5";
// }}}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    /// A dependency from the item's edge to the item it is dropped on
    Link { right: bool },
    /// Into the group it is dropped on
    Move,
    /// Its duration, or the day it actually ended
    Resize,
    /// The day it actually started
    Start,
    /// Clicked, not dragged
    Hold(Held),
}

// Handle supporting types {{{
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Link {
        node: PlanNode,
        right: bool,
    },
    Move(PlanNode),
    Resize {
        node: PlanNode,
        last_day: i64,
        duration: u32,
    },
    Start {
        node: PlanNode,
        first_day: i64,
    },
    /// The held day, dragged to another
    Flag {
        node: PlanNode,
        end: bool,
    },
    /// A handle that is only clicked
    Press {
        node: PlanNode,
        handle: Handle,
    },
    /// A selection box from a shift drag on nothing
    Select,
}

/// The day an item is held to, by its first day or by its last when `end`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub day: NaiveDate,
    pub held: Held,
    pub end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Earliest,
    Latest,
    Fixed,
}

/// How far a pin's sign reaches each side of its edge
pub fn sign_reach(held: Held) -> (f64, f64) {
    match held {
        Held::Earliest => (4.0, 34.0),
        Held::Latest => (34.0, 4.0),
        Held::Fixed => (14.0, 14.0),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PinView {
    /// The held edge of the day
    pub x: f64,
    pub row: Rect,
    /// The day's header cell
    pub cell: Rect,
    pub height: f64,
    /// Placed where nothing else is
    pub sign_y: f64,
    pub held: Held,
    /// For an item that is only viewed, not edited
    pub faint: bool,
}

/// The page's answers to what the chart asks of the plan
#[derive(Clone, Copy)]
pub struct Editing {
    /// `(node, other, right)`: the other depends on the node for the right edge, else the node on it
    pub link: Callback<(PlanNode, PlanNode, bool)>,
    /// `(selected, other)`: drops the dependency between them, whichever way it goes
    pub unlink: Callback<(PlanNode, PlanNode)>,
    /// Into the group of the item it lands on, or out to the top for `None`
    pub moved: Callback<(PlanNode, Option<PlanNode>)>,
    /// Whether it has started, so its edges drag the days it actually ran
    pub dated: Callback<PlanNode, bool>,
    /// Whether it has an end draggable while edited: the day a task actually ended, or the last
    /// day of a buffer whose start is set
    pub ended: Callback<PlanNode, bool>,
    /// Moves the days it actually ran
    pub shift_dates: Callback<(PlanNode, i32)>,
    pub pin: Callback<PlanNode, Option<Pin>>,
    /// `(node, end, day)`: holds the first day to `day`, or the last for `end`
    pub constrain: Callback<(PlanNode, bool, NaiveDate)>,
    /// The day under the pointer while picking a held day
    pub aim: Callback<(PlanNode, NaiveDate)>,
    pub hold: Callback<(PlanNode, Held)>,
    /// A click on the held day, after which a click on another day moves it there
    pub daying: Callback<PlanNode>,
    /// Moves the day it actually started
    pub restart: Callback<(PlanNode, i32)>,
    /// Days more, or fewer when negative
    pub resize: Callback<(PlanNode, i32)>,
    pub duration: Callback<PlanNode, u32>,
    /// `(node, right)`: a click on an edge's dot, with no drag
    pub pick: Callback<(PlanNode, bool)>,
    pub chain: Callback<(PlanNode, PlanNode), Vec<Link>>,
}

impl Editing {
    pub fn none() -> Self {
        Self {
            link: Callback::new(|_| {}),
            unlink: Callback::new(|_| {}),
            moved: Callback::new(|_| {}),
            dated: Callback::new(|_| false),
            ended: Callback::new(|_| false),
            shift_dates: Callback::new(|_| {}),
            pin: Callback::new(|_| None),
            constrain: Callback::new(|_| {}),
            aim: Callback::new(|_| {}),
            hold: Callback::new(|_| {}),
            daying: Callback::new(|_| {}),
            restart: Callback::new(|_| {}),
            resize: Callback::new(|_| {}),
            duration: Callback::new(|_| 0),
            pick: Callback::new(|_| {}),
            chain: Callback::new(|_| Vec::new()),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Grips {
    rect: Rect,
    pub list: Vec<(Handle, (f64, f64))>,
}

pub struct Overlay {
    pub handles: Grips,
    pub pointer: (f64, f64),
    pub drag: Option<DragView>,
    /// Text above an item, when nothing is dragged
    pub note: Option<(Rect, String)>,
    /// Which edge's dot clicks on items answer to: true for the right
    pub picked: Option<bool>,
    pub pin: Option<Pin>,
}

pub enum DragView {
    Link {
        from: (f64, f64),
        over: Option<Rect>,
        right: bool,
    },
    /// A ghost following the pointer, with an outline left where it was
    Move {
        /// The box and name of the group it would join, `None` for the top level
        into: Option<(Rect, String)>,
        origin: Rect,
        by: (f64, f64),
        name: String,
    },
    Flag(PinView),
    Resize {
        label: String,
        origin: Rect,
        grown: Rect,
    },
}

/// The selection box being dragged
pub fn paint_select(ctx: &Pen, r: Rect) {
    ctx.save();
    ctx.set_fill_style_str("rgba(30,136,229,0.12)");
    ctx.fill_rect(r.x, r.y, r.w, r.h);
    ctx.set_stroke_style_str(COLOUR);
    ctx.set_line_width(1.0);
    let _ = ctx.set_line_dash(&js_sys::Array::of2(&4.0.into(), &3.0.into()));
    ctx.stroke_rect(r.x + 0.5, r.y + 0.5, r.w, r.h);
    let _ = ctx.set_line_dash(&js_sys::Array::new());
    ctx.restore();
}
// }}}

// impl Grips {{{
impl Pin {
    pub fn of(constraint: TimeConstraint, end: bool) -> Option<Self> {
        let (day, held) = match constraint {
            TimeConstraint::None => return None,
            TimeConstraint::Earliest(day) => (day, Held::Earliest),
            TimeConstraint::Latest(day) => (day, Held::Latest),
            TimeConstraint::Fixed(day) => (day, Held::Fixed),
        };
        Some(Self { day, held, end })
    }

    pub fn constraint(&self) -> TimeConstraint {
        match self.held {
            Held::Earliest => TimeConstraint::Earliest(self.day),
            Held::Latest => TimeConstraint::Latest(self.day),
            Held::Fixed => TimeConstraint::Fixed(self.day),
        }
    }
}

impl Grips {
    /// `started` adds a grip in the left edge for the day it actually started
    pub fn of(kind: Kind, rect: Rect, started: bool) -> Self {
        let middle = rect.y + rect.h / 2.0;
        let mut list = Vec::new();
        if started {
            list.push((Handle::Start, (rect.x + 6.0, middle)));
        }
        if matches!(kind, Kind::Task | Kind::Buffer) {
            list.push((Handle::Resize, (rect.x + rect.w - 6.0, middle)));
        }
        list.push((
            Handle::Link { right: true },
            (rect.x + rect.w + 12.0, middle),
        ));
        list.push((Handle::Link { right: false }, (rect.x - 12.0, middle)));
        list.push((Handle::Move, (rect.x + rect.w / 2.0, middle)));
        Self { rect, list }
    }

    /// Only the date grips of an item being edited: the left edge for the day a task actually
    /// started, the right for the day it ended or a set buffer ends
    pub fn dates(rect: Rect, started: bool, ended: bool) -> Self {
        let middle = rect.y + rect.h / 2.0;
        let start = started.then_some((Handle::Start, (rect.x + 6.0, middle)));
        let end = ended.then_some((Handle::Resize, (rect.x + rect.w - 6.0, middle)));
        Self {
            rect: Rect::default(),
            list: start.into_iter().chain(end).collect(),
        }
    }

    /// The other handles take precedence; the move handle is everywhere else on the item.
    pub fn at(&self, x: f64, y: f64) -> Option<Handle> {
        self.list
            .iter()
            .filter(|(h, _)| *h != Handle::Move)
            .find(|(h, (hx, hy))| {
                let (w, t) = reach(*h);
                (hx - x).abs() <= w && (hy - y).abs() <= t
            })
            .map(|(h, _)| *h)
            .or_else(|| (!self.list.is_empty() && self.rect.contains(x, y)).then_some(Handle::Move))
    }
}
// }}}

// helpers {{{
pub fn near(rect: Rect, x: f64, y: f64) -> bool {
    Rect {
        x: rect.x - REACH,
        y: rect.y - REACH / 2.0,
        w: rect.w + 2.0 * REACH,
        h: rect.h + REACH,
    }
    .contains(x, y)
}

/// The change in days and the new duration for dragging the end to `day`, snapped to the day
/// under it. A duration is never under a day.
pub fn resized(day: f64, last_day: i64, duration: u32) -> (i32, u32) {
    let wanted = i64::from(duration) + day.floor() as i64 - last_day;
    let new = wanted.clamp(1, i64::from(u32::MAX)) as u32;
    (new as i32 - duration as i32, new)
}

/// Like `+2 (6d)`
pub fn resize_label(delta: i32, duration: u32) -> String {
    if delta == 0 {
        format!("({duration}d)")
    } else {
        format!("{delta:+} ({duration}d)")
    }
}
// }}}

// paint {{{
pub fn paint(ctx: &Pen, overlay: &Overlay) {
    ctx.save();
    let dragging = overlay.drag.is_some();
    let hold_buttons: Vec<(f64, f64)> = overlay
        .handles
        .list
        .iter()
        .filter(|(h, _)| matches!(h, Handle::Hold(_)) && !dragging)
        .map(|(_, at)| *at)
        .collect();
    hold_bar(ctx, &hold_buttons);
    for (handle, (x, y)) in &overlay.handles.list {
        let lit = overlay.handles.at(overlay.pointer.0, overlay.pointer.1) == Some(*handle);
        if dragging {
            continue;
        }
        ctx.set_line_width(2.0);
        ctx.begin_path();
        match handle {
            Handle::Resize | Handle::Start => slot(ctx, *x, *y, lit),
            Handle::Hold(held) => {
                let active = overlay.pin.map(|p| p.held) == Some(*held);
                hold_button(ctx, *x, *y, *held, active, lit);
            }
            Handle::Move => grip(ctx, *x, *y, lit),
            Handle::Link { right } => {
                let picked = overlay.picked == Some(*right);
                ctx.set_fill_style_str(DARK);
                ctx.set_stroke_style_str(if lit || picked {
                    direction(*right)
                } else {
                    DIM
                });
                ctx.set_line_width(3.0);
                let _ = ctx.arc(*x, *y, 5.5, 0.0, std::f64::consts::TAU);
                ctx.fill();
                ctx.stroke();
            }
        }
    }
    match &overlay.drag {
        Some(DragView::Link { from, over, right }) => {
            let colour = direction(*right);
            highlight(ctx, *over, colour);
            link_line(ctx, *from, overlay.pointer, colour);
        }
        Some(DragView::Move {
            into,
            origin,
            by,
            name,
        }) => {
            leave_outline(ctx, *origin);
            match into {
                // the group lit, and the ghost in it at its own days, as moving keeps them
                Some((group, group_name)) => {
                    ctx.set_fill_style_str("rgba(30,136,229,0.12)");
                    ctx.fill_rect(group.x, group.y, group.w, group.h);
                    ctx.set_stroke_style_str(COLOUR);
                    ctx.set_line_width(2.5);
                    ctx.stroke_rect(group.x, group.y, group.w, group.h);
                    let inside = Rect {
                        y: (group.y + group.h - origin.h - 6.0).max(group.y + 4.0),
                        ..*origin
                    };
                    ghost(ctx, inside, name);
                    ctx.set_text_align("left");
                    said_at(
                        ctx,
                        &format!("Into {group_name}"),
                        group.x + 4.0,
                        group.y - 6.0,
                    );
                }
                None => {
                    let ghosted = Rect {
                        x: origin.x + by.0,
                        y: origin.y + by.1,
                        ..*origin
                    };
                    ghost(ctx, ghosted, name);
                    said(
                        ctx,
                        "Top level",
                        ghosted.x + ghosted.w / 2.0,
                        ghosted.y - 6.0,
                    );
                }
            }
        }
        Some(DragView::Flag(pin)) => paint_pin(ctx, pin),
        Some(DragView::Resize {
            label,
            origin,
            grown,
        }) => {
            leave_outline(ctx, *origin);
            ghost(ctx, *grown, "");
            said(ctx, label, grown.x + grown.w / 2.0, grown.y - 6.0);
        }
        None => {
            if let Some((r, note)) = &overlay.note {
                said(ctx, note, r.x + r.w / 2.0, r.y - 6.0);
            }
        }
    }
    ctx.restore();
}
// }}}

// helpers {{{
fn arrow(ctx: &Pen, from: f64, to: f64, y: f64, head: f64) {
    let back = if to > from { -head } else { head };
    ctx.begin_path();
    ctx.move_to(from, y);
    ctx.line_to(to, y);
    ctx.move_to(to + back, y - head * 0.85);
    ctx.line_to(to, y);
    ctx.line_to(to + back, y + head * 0.85);
    ctx.stroke();
}

/// Earliest: an arrow away from a tick. Latest: an arrow up to a tick. Fixed: a padlock.
fn held_sign(ctx: &Pen, x: f64, y: f64, held: Held, scale: f64) {
    let (tick, near, far, head) = (7.0 * scale, 6.0 * scale, 30.0 * scale, 7.0 * scale);
    ctx.set_line_cap("round");
    ctx.set_line_join("round");
    if held == Held::Fixed {
        let (wide, top, bow) = (8.0 * scale, y - scale, 5.0 * scale);
        ctx.begin_path();
        ctx.move_to(x - bow, top);
        ctx.line_to(x - bow, top - 4.0 * scale);
        let _ = ctx.arc(x, top - 4.0 * scale, bow, std::f64::consts::PI, 0.0);
        ctx.line_to(x + bow, top);
        ctx.stroke();
        ctx.stroke_rect(x - wide, top, 2.0 * wide, 11.0 * scale);
        ctx.begin_path();
        ctx.move_to(x, top + 4.5 * scale);
        ctx.line_to(x, top + 6.5 * scale);
        ctx.stroke();
        return;
    }
    ctx.begin_path();
    ctx.move_to(x, y - tick);
    ctx.line_to(x, y + tick);
    ctx.stroke();
    match held {
        Held::Earliest => arrow(ctx, x + near, x + far, y, head),
        _ => arrow(ctx, x - far, x - near, y, head),
    }
}

/// The pinned mark: the top left corner of the border when the first day is held, the top right
/// when the last is
/// The line dragged from a link handle; the editor card draws its own the same, see
/// `.draftcard-line`
pub const LINK_LINE: f64 = 1.5;
pub const LINK_DOT: f64 = 4.0;

fn link_line(ctx: &Pen, from: (f64, f64), to: (f64, f64), colour: &str) {
    ctx.set_stroke_style_str(colour);
    ctx.set_line_width(LINK_LINE);
    ctx.begin_path();
    ctx.move_to(from.0, from.1);
    ctx.line_to(to.0, to.1);
    ctx.stroke();
    ctx.set_fill_style_str(colour);
    ctx.begin_path();
    let _ = ctx.arc(to.0, to.1, LINK_DOT, 0.0, std::f64::consts::TAU);
    ctx.fill();
}

pub fn paint_tag(ctx: &Pen, rect: Rect, end: bool) {
    let (x, into) = match end {
        true => (rect.x + rect.w, -1.0),
        false => (rect.x, 1.0),
    };
    let fade = ctx.create_linear_gradient(x, rect.y, x + into * TAG * 0.5, rect.y + TAG * 0.5);
    let _ = fade.add_color_stop(0.0, PIN);
    let _ = fade.add_color_stop(0.35, PIN);
    let _ = fade.add_color_stop(1.0, PIN_GONE);
    ctx.set_stroke_style_canvas_gradient(&fade);
    ctx.set_line_width(3.0);
    ctx.set_line_cap("butt");
    ctx.begin_path();
    ctx.move_to(x, rect.y + TAG.min(rect.h / 2.0));
    let _ = ctx.arc_to(x, rect.y, x + into * CORNER, rect.y, CORNER);
    ctx.line_to(x + into * TAG.min(rect.w / 2.0), rect.y);
    ctx.stroke();
}

/// A pinned milestone's mark
pub fn paint_dot(ctx: &Pen, rect: Rect) {
    ctx.set_fill_style_str(PIN);
    ctx.begin_path();
    let _ = ctx.arc(
        rect.x + rect.w - 1.0,
        rect.y + 2.0,
        3.5,
        0.0,
        std::f64::consts::TAU,
    );
    ctx.fill();
}

pub fn paint_pin(ctx: &Pen, pin: &PinView) {
    ctx.save();
    ctx.set_global_alpha(if pin.faint { 0.45 } else { 1.0 });
    ctx.set_fill_style_str(PIN_BAND);
    ctx.fill_rect(pin.cell.x, pin.cell.y, pin.cell.w, pin.height - pin.cell.y);
    // the item being edited shows hold buttons instead of the sign
    if pin.faint {
        ctx.set_stroke_style_str(PIN);
        ctx.set_line_width(2.5);
        held_sign(ctx, pin.x, pin.sign_y, pin.held, 1.0);
    }
    ctx.restore();
}

fn round(ctx: &Pen, r: Rect, radius: f64) {
    let (x, y, right, bottom) = (r.x, r.y, r.x + r.w, r.y + r.h);
    ctx.begin_path();
    ctx.move_to(x + radius, y);
    let _ = ctx.arc_to(right, y, right, bottom, radius);
    let _ = ctx.arc_to(right, bottom, x, bottom, radius);
    let _ = ctx.arc_to(x, bottom, x, y, radius);
    let _ = ctx.arc_to(x, y, right, y, radius);
    ctx.close_path();
}

fn hold_bar(ctx: &Pen, buttons: &[(f64, f64)]) {
    let (Some(first), Some(last)) = (buttons.first(), buttons.last()) else {
        return;
    };
    let half = HOLD_BUTTON / 2.0 + 2.0;
    let bar = Rect {
        x: first.0 - half,
        y: first.1 - half,
        w: last.0 - first.0 + 2.0 * half,
        h: 2.0 * half,
    };
    round(ctx, bar, 8.0);
    ctx.set_fill_style_str(PANEL);
    ctx.fill();
    ctx.set_stroke_style_str(LINE);
    ctx.set_line_width(1.0);
    ctx.stroke();
}

fn hold_button(ctx: &Pen, x: f64, y: f64, held: Held, active: bool, lit: bool) {
    let half = HOLD_BUTTON / 2.0 - 2.0;
    let colour = match (active, lit) {
        (true, _) => PIN,
        (false, true) => "#d4d4d4",
        (false, false) => "#888",
    };
    let frame = Rect {
        x: x - half,
        y: y - half,
        w: half * 2.0,
        h: half * 2.0,
    };
    round(ctx, frame, 8.0);
    ctx.set_line_width(1.5);
    ctx.set_stroke_style_str(if active || lit { colour } else { LINE });
    ctx.stroke();
    ctx.set_stroke_style_str(colour);
    ctx.set_line_width(2.0);
    ctx.set_line_cap("round");
    match held {
        // offset so the arrow, not the tick, is centred
        Held::Earliest => held_sign(ctx, x - 9.0, y, held, 0.6),
        Held::Latest => held_sign(ctx, x + 9.0, y, held, 0.6),
        Held::Fixed => held_sign(ctx, x, y + 1.0, held, 0.85),
    }
}

fn said(ctx: &Pen, text: &str, x: f64, y: f64) {
    ctx.set_font("bold 13px sans-serif");
    ctx.set_text_align("center");
    ctx.set_text_baseline("alphabetic");
    ctx.set_fill_style_str("#fff");
    let _ = ctx.fill_text(text, x, y);
}

/// `said` set from its left rather than its middle
fn said_at(ctx: &Pen, text: &str, x: f64, y: f64) {
    ctx.set_font("bold 13px sans-serif");
    ctx.set_text_baseline("alphabetic");
    ctx.set_fill_style_str("#fff");
    let _ = ctx.fill_text(text, x, y);
    ctx.set_text_align("center");
}

fn leave_outline(ctx: &Pen, r: Rect) {
    ctx.set_stroke_style_str(COLOUR);
    ctx.set_line_width(1.5);
    let _ = ctx.set_line_dash(&js_sys::Array::of2(&4.0.into(), &3.0.into()));
    ctx.stroke_rect(r.x, r.y, r.w, r.h);
    let _ = ctx.set_line_dash(&js_sys::Array::new());
}

fn ghost(ctx: &Pen, r: Rect, name: &str) {
    ctx.set_fill_style_str("rgba(30,136,229,0.45)");
    ctx.fill_rect(r.x, r.y, r.w, r.h);
    ctx.set_stroke_style_str(COLOUR);
    ctx.set_line_width(2.0);
    ctx.stroke_rect(r.x, r.y, r.w, r.h);
    if !name.is_empty() {
        ctx.save();
        ctx.begin_path();
        ctx.rect(r.x, r.y, r.w, r.h);
        ctx.clip();
        ctx.set_font("14px sans-serif");
        ctx.set_text_align("left");
        ctx.set_text_baseline("middle");
        ctx.set_fill_style_str("#fff");
        let _ = ctx.fill_text(name, r.x + 6.0, r.y + r.h / 2.0);
        ctx.restore();
    }
}

/// The move handle
fn grip(ctx: &Pen, x: f64, y: f64, lit: bool) {
    ctx.set_line_cap("round");
    ctx.begin_path();
    for dy in [-4.0, 0.0, 4.0] {
        ctx.move_to(x - 4.0, y + dy);
        ctx.line_to(x + 4.0, y + dy);
    }
    haloed(ctx, lit, 2.5);
}

/// Strokes the path over a dark edge, lit or dim
fn haloed(ctx: &Pen, lit: bool, width: f64) {
    ctx.set_stroke_style_str(HALO);
    ctx.set_line_width(width + 2.5);
    ctx.stroke();
    ctx.set_stroke_style_str(if lit { LIT } else { DIM });
    ctx.set_line_width(width);
    ctx.stroke();
}

/// The duration handle
fn slot(ctx: &Pen, x: f64, y: f64, lit: bool) {
    ctx.set_line_cap("round");
    ctx.begin_path();
    ctx.move_to(x, y - 7.0);
    ctx.line_to(x, y + 7.0);
    haloed(ctx, lit, 3.0);
}

/// Marks the ends the keys are moving
pub fn paint_moving(ctx: &Pen, rect: Rect, start: bool, end: bool) {
    ctx.save();
    ctx.set_stroke_style_str(COLOUR);
    ctx.set_line_width(4.0);
    ctx.set_line_cap("round");
    let middle = rect.y + rect.h / 2.0;
    let reach = rect.h / 2.0 + 3.0;
    for (on, x) in [(start, rect.x), (end, rect.x + rect.w)] {
        if on {
            ctx.begin_path();
            ctx.move_to(x, middle - reach);
            ctx.line_to(x, middle + reach);
            ctx.stroke();
        }
    }
    ctx.restore();
}

/// Where an item is, outlined, and where it would be once saved
pub fn paint_preview(ctx: &Pen, origin: Rect, to: Rect, label: &str) {
    ctx.save();
    leave_outline(ctx, origin);
    ghost(ctx, to, "");
    said(ctx, label, to.x + to.w / 2.0, to.y - 6.0);
    ctx.restore();
}

fn highlight(ctx: &Pen, over: Option<Rect>, colour: &str) {
    if let Some(r) = over {
        ctx.set_stroke_style_str(colour);
        ctx.set_line_width(3.0);
        ctx.stroke_rect(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0);
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect {
            x: 100.0,
            y: 50.0,
            w: 120.0,
            h: 24.0,
        }
    }

    #[test]
    fn dragging_the_end_snaps_to_days_and_shows_the_change() {
        // four days ending on day 4, dragged two days on
        assert_eq!(resized(6.4, 4, 4), (2, 6));
        assert_eq!(resized(4.9, 4, 4), (0, 4));
        assert_eq!(resized(2.0, 4, 4), (-2, 2));
        // never under a day
        assert_eq!(resized(-3.0, 4, 4), (-3, 1));
        assert_eq!(resize_label(2, 6), "+2 (6d)");
        assert_eq!(resize_label(-3, 1), "-3 (1d)");
        assert_eq!(resize_label(0, 4), "(4d)");
    }

    #[test]
    fn only_tasks_and_buffers_can_be_resized() {
        let has = |kind| {
            Grips::of(kind, rect(), false)
                .list
                .iter()
                .any(|(h, _)| *h == Handle::Resize)
        };
        assert!(has(Kind::Task) && has(Kind::Buffer));
        assert!(!has(Kind::Milestone) && !has(Kind::Group));
    }

    #[test]
    fn the_whole_item_moves_except_the_right_edge_and_the_dots() {
        let grips = Grips::of(Kind::Task, rect(), false);
        // the item is x 100 to 220, y 50 to 74
        assert_eq!(grips.at(214.0, 62.0), Some(Handle::Resize));
        assert_eq!(grips.at(110.0, 52.0), Some(Handle::Move));
        assert_eq!(grips.at(160.0, 70.0), Some(Handle::Move));
        assert_eq!(grips.at(232.0, 62.0), Some(Handle::Link { right: true }));
        assert_eq!(grips.at(88.0, 62.0), Some(Handle::Link { right: false }));
        assert_eq!(grips.at(0.0, 0.0), None);
    }

    #[test]
    fn handles_show_only_near_an_item() {
        assert!(near(rect(), 90.0, 60.0));
        assert!(!near(rect(), 40.0, 60.0));
    }
}
// }}}
