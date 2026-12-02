//! The Gantt chart canvas and its pointer, wheel and touch handling.

// modules {{{
pub mod arrange;
pub mod draw;
pub mod info;
pub mod layers;
pub mod layout;
pub mod links;
pub mod pan;
pub mod pen;
pub mod scene;
pub mod shift;

use std::{collections::HashMap, time::Duration};

use chrono::NaiveDate;
use leptos::{html, prelude::*};
use plinko::planner::items::dependency::PlanNode;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{CanvasRenderingContext2d, PointerEvent, WheelEvent};

use crate::gantt::{
    arrange::{Arrangement, Mark},
    draw::{Frame, Hits, paint_header, paint_links, paint_marks, paint_names, paint_notes},
    layout::{Bounds, Rect, Viewport},
    links::{Anchor, Link, Role},
    scene::{Scene, Section},
    shift::{Drag, DragView, Editing, Grips, Handle, Held, Overlay, Pin, PinView},
};
// }}}

// constants {{{
/// Movement under this many pixels is a tap, not a drag
const TAP_MOUSE: f64 = 4.0;
const TAP_TOUCH: f64 = 10.0;
/// Fraction of a flick's speed kept each frame
const FRICTION: f64 = 0.85;
/// A pan with no movement for this long before it is let go does not flick
const STILL_MS: f64 = 100.0;
// }}}

/// An item whose handles show, and its picked dot: true for the right
pub type Gripped = (Mark, Option<bool>);

/// The unsaved state of the item being created or edited
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Staged {
    pub before: Vec<Mark>,
    pub after: Vec<Mark>,
    pub group: Option<Mark>,
    /// Not on the chart while it is new
    pub item: Option<Mark>,
    /// How far the days it actually ran are moved, as `start -1  end +2`
    pub days: Option<String>,
    pub pin: Option<Pin>,
    /// Whether the date constraint is set elsewhere, shown but not changed here
    pub fixed: bool,
    /// Whether the held day is being picked
    pub daying: bool,
    /// Whether its group is being picked
    pub grouping: bool,
    /// While picking, the day it would go on, moved by the pointer or the keys
    pub aim: Option<chrono::NaiveDate>,
    /// The dot that clicks on other items answer to: true for the right
    pub pick: Option<bool>,
    /// Where its days would be once saved, the day after the last, and what changed, while that
    /// differs from where it is
    pub preview: Option<(chrono::NaiveDate, chrono::NaiveDate, String)>,
}

#[derive(Default)]
struct Gesture {
    touches: HashMap<i32, (f64, f64)>,
    travelled: f64,
    velocity: (f64, f64),
    last_time: f64,
    touch: bool,
    /// Bumped by every new gesture, so a flick left over from an old one stops
    generation: u32,
}

// now {{{
fn now() -> f64 {
    js_sys::Date::now()
}
// }}}

// Gantt {{{
#[component]
pub fn Gantt(
    scene: Signal<Scene>,
    today: Signal<NaiveDate>,
    /// `None` until it has been centred on today
    viewport: RwSignal<Option<Viewport>>,
    links: Callback<Mark, Vec<Link>>,
    #[prop(optional)] hovered: Option<RwSignal<Option<Mark>>>,
    /// An item whose handles show as with shift
    #[prop(optional, into)]
    gripped: Option<Signal<Option<Gripped>>>,
    /// An item whose days the keys are moving, and whether its start and its end move
    #[prop(optional, into)]
    moving: Option<Signal<Option<(Mark, bool, bool)>>>,
    violation: Callback<Mark, Vec<String>>,
    on_open: Callback<PlanNode>,
    /// On double click
    on_edit: Callback<PlanNode>,
    editing: Editing,
    /// Its dependency lines stay on show
    selected: Signal<Option<Mark>>,
    on_toggle: Callback<PlanNode>,
    /// A tap on nothing
    #[prop(optional)]
    on_blank: Option<Callback<()>>,
    /// Each increment jumps to today
    jump: RwSignal<u32>,
    /// An item to centre
    focus: RwSignal<Option<Mark>>,
    /// An item to centre, with an outline that fades away
    #[prop(optional)]
    reveal: Option<RwSignal<Option<Mark>>>,
    /// An item to scroll to only if it is off the chart, along whichever way it is off
    #[prop(optional)]
    keep_in_view: Option<RwSignal<Option<Mark>>>,
    /// Scrolls by this many days across and lanes down, then is cleared
    #[prop(optional)]
    nudge: Option<RwSignal<Option<(f64, f64)>>>,
    #[prop(optional, into)] staged: Option<Signal<Option<Staged>>>,
    /// Outlined as if hovered, for a drag that began off the chart
    #[prop(optional, into)]
    spot: Option<Signal<Option<Mark>>>,
    /// Set to a hit test by window position while the chart exists
    #[prop(optional)]
    probe: Option<crate::card::Probe>,
    #[prop(optional)] readonly: bool,
    /// How much of the header's left the page covers with its buttons
    #[prop(optional, into)]
    header_left: Option<Signal<f64>>,
    /// Selected with `selected`
    #[prop(optional, into)]
    also: Option<Signal<Vec<Mark>>>,
    /// A shift click on an item, which adds it to the selection or takes it out
    #[prop(optional)]
    on_shift_tap: Option<Callback<PlanNode>>,
    /// The items inside a selection box dragged with shift on nothing
    #[prop(optional)]
    on_box: Option<Callback<Vec<PlanNode>>>,
) -> impl IntoView {
    let open_person = crate::person::use_open_person();
    let canvas = NodeRef::<html::Canvas>::new();
    // the page scrolls this over `spacer`, the size of the whole chart, and the canvas stays put
    // inside it, so trackpads and wheels scroll it as the page's own scrolling does, momentum and
    // all; the viewport follows where it is (see `follow_native`)
    let scroller = NodeRef::<html::Div>::new();
    let spacer = NodeRef::<html::Div>::new();
    let gripped_by_page = gripped;
    let size = RwSignal::new((800.0, 600.0));
    let hover = RwSignal::new(None::<Mark>);
    let pointer = RwSignal::new((0.0, 0.0));
    let flash = RwSignal::new(None::<(Mark, f64, &'static str)>);
    let hits = StoredValue::new_local(Hits::default());
    let gesture = StoredValue::new_local(Gesture::default());
    let shift = RwSignal::new(false);
    let nearby = RwSignal::new(None::<PlanNode>);
    let drag = RwSignal::new(None::<Drag>);
    // so letting go without moving counts as a click
    let grabbed_at = StoredValue::new_local((0.0, 0.0));
    let grabbed_day = StoredValue::new_local(0.0);

    let bounds = Signal::derive(move || {
        let (width, height) = size.get();
        scene.with(|s| Bounds {
            width,
            height,
            lanes: s.arrangement.lanes,
            last_day: s.last_day,
        })
    });
    let current = move || viewport.get_untracked().unwrap_or_default();
    let today_offset = move || {
        let (start, today) = (scene.with_untracked(|s| s.origin), today.get_untracked());
        (today - start).num_days() as f64
    };

    // also runs from a timer and a window listener, after the chart may be gone
    let measure = move || {
        if let Some(Some(scroller)) = scroller.try_get_untracked() {
            let element: &web_sys::Element = scroller.as_ref();
            let (w, h) = (
                f64::from(element.client_width()),
                f64::from(element.client_height()),
            );
            if w > 0.0 && h > 0.0 {
                size.try_set((w, h));
            }
        }
    };
    crate::ui::window_listener("resize", move |_: web_sys::Event| measure());
    for (event, down) in [("keydown", true), ("keyup", false)] {
        crate::ui::window_listener(event, move |ev: web_sys::KeyboardEvent| {
            if ev.key() == "Shift" {
                shift.try_set(down);
                if !down {
                    drag.try_set(None);
                }
            }
        });
    }
    crate::ui::window_listener("blur", move |_: web_sys::Event| {
        shift.try_set(false);
        drag.try_set(None);
    });
    Effect::new(move |_| {
        if let Some(element) = scroller.get() {
            // the chart changes size when the pane beside it opens or closes
            let watch = Closure::<dyn FnMut()>::new(measure);
            if let Ok(observer) = web_sys::ResizeObserver::new(watch.as_ref().unchecked_ref()) {
                observer.observe(element.as_ref());
                // keeps the closure alive until the chart goes
                let kept = StoredValue::new_local((observer, watch));
                on_cleanup(move || kept.try_with_value(|(o, _)| o.disconnect()).unwrap_or(()));
            }
            measure();
            // the page may still be settling into its place
            set_timeout(measure, Duration::from_millis(60));
        }
    });

    Effect::new(move |_| {
        let (width, _) = size.get();
        if viewport.get_untracked().is_none() && canvas.get().is_some() && width > 0.0 {
            let mut vp = Viewport::default();
            vp.centre_on_day(today_offset(), bounds.get_untracked());
            viewport.set(Some(vp));
        }
    });
    Effect::new(move |previous: Option<u32>| {
        let count = jump.get();
        if previous.is_some() {
            let mut vp = Viewport::default();
            vp.centre_on_day(today_offset(), bounds.get_untracked());
            viewport.set(Some(vp));
        }
        count
    });

    Effect::new(move |_| {
        let Some(mark) = focus.get() else {
            return;
        };
        focus.set(None);
        let Some(found) = scene.with_untracked(|s| {
            let placed = s.arrangement.placed.iter().find(|p| p.mark == mark)?;
            Some(((placed.span.0 - s.origin).num_days() as f64, placed.lane))
        }) else {
            return;
        };
        let mut vp = current();
        let b = bounds.get_untracked();
        vp.centre_on_day(found.0, b);
        vp.centre_on_lane(found.1, b);
        viewport.set(Some(vp));
    });

    // the page's scrolling covers the whole chart and stands where the viewport does; it is only
    // moved when it differs, as moving it ends the momentum of a trackpad's scrolling
    Effect::new(move |_| {
        let (Some(vp), b) = (viewport.get(), bounds.get()) else {
            return;
        };
        let (Some(scroller), Some(spacer)) = (scroller.get(), spacer.get()) else {
            return;
        };
        let (wide, tall) = vp.extent(b);
        let style = web_sys::HtmlElement::style(&spacer);
        let _ = style.set_property("width", &format!("{wide}px"));
        let _ = style.set_property("height", &format!("{tall}px"));
        let (left, top) = vp.native(b);
        if f64::from(scroller.scroll_left()) != left {
            scroller.set_scroll_left(left as i32);
        }
        if f64::from(scroller.scroll_top()) != top {
            scroller.set_scroll_top(top as i32);
        }
    });
    // and the viewport follows the page's scrolling, by trackpad or wheel
    let follow_native = move |_| {
        let (Some(Some(vp)), Some(Some(scroller))) =
            (viewport.try_get_untracked(), scroller.try_get_untracked())
        else {
            return;
        };
        let mut next = vp;
        let (left, top) = (scroller.scroll_left(), scroller.scroll_top());
        next.take_native(f64::from(left), f64::from(top), bounds.get_untracked());
        if next != vp {
            viewport.set(Some(next));
        }
    };

    // scrolled by the page's keys: each press aims `pan::STEP` days across or lanes down, further
    // on from the aim under way, and the chart eases there
    if let Some(nudge) = nudge {
        let pan = StoredValue::new_local(pan::Pan::default());
        Effect::new(move |_| {
            let Some((days, lanes)) = nudge.get() else {
                return;
            };
            nudge.set(None);
            let vp = current();
            let at = (vp.scroll_x, vp.scroll_y);
            let from = pan.with_value(|p| p.aim(at));
            let mut aim = vp;
            aim.scroll_x = from.0 + days * pan::STEP * vp.day_width;
            aim.scroll_y = from.1 + lanes * pan::STEP * layout::ROW_HEIGHT;
            // held inside the chart, so the curve does not ease into an edge
            aim.scroll(0.0, 0.0, bounds.get_untracked());
            if reduced_motion() {
                pan.update_value(pan::Pan::stop);
                viewport.set(Some(aim));
                return;
            }
            let running = pan.with_value(pan::Pan::running);
            let to = (aim.scroll_x, aim.scroll_y);
            pan.update_value(|p| p.head(js_sys::Date::now(), at, to));
            if !running {
                request_animation_frame(move || ease(pan, viewport, bounds));
            }
        });
    }

    // the day picked for a date constraint stays on the chart as the keys move it; the pointer
    // only aims at days already on it
    let pointer_aim = StoredValue::new_local(None::<NaiveDate>);
    if let Some(staged) = staged {
        Effect::new(move |_| {
            let Some(aim) = staged.with(|s| s.as_ref().filter(|s| s.daying).and_then(|s| s.aim))
            else {
                return;
            };
            if pointer_aim.get_value() == Some(aim) {
                return;
            }
            let day = scene.with_untracked(|s| (aim - s.origin).num_days() as f64);
            let mut vp = current();
            let b = bounds.get_untracked();
            const MARGIN: f64 = 40.0;
            let (left, right) = (vp.x(day), vp.x(day + 1.0));
            let dx = if left < MARGIN {
                left - MARGIN
            } else if right > b.width - MARGIN {
                right - (b.width - MARGIN)
            } else {
                return;
            };
            vp.scroll(dx, 0.0, b);
            viewport.set(Some(vp));
        });
    }

    if let Some(show) = keep_in_view {
        Effect::new(move |_| {
            let Some(mark) = show.get() else {
                return;
            };
            show.set(None);
            let found = scene.with_untracked(|s| {
                let p = s.arrangement.placed.iter().find(|p| p.mark == mark)?;
                let day = |d: NaiveDate| (d - s.origin).num_days() as f64;
                Some((
                    day(p.span.0),
                    day(p.span.1).max(day(p.span.0) + 1.0),
                    p.lane,
                ))
            });
            let Some((from, to, lane)) = found else {
                return;
            };
            let mut vp = current();
            let b = bounds.get_untracked();
            const MARGIN: f64 = 40.0;
            let (left, right) = (vp.x(from), vp.x(to));
            if left < MARGIN || right > b.width - MARGIN {
                vp.centre_on_day((from + to) / 2.0, b);
            }
            let top = vp.lane_top(lane);
            if top < layout::LANES_TOP || top + layout::ROW_HEIGHT > b.height {
                vp.centre_on_lane(lane, b);
            }
            viewport.set(Some(vp));
        });
    }

    // delayed until the chart has its size
    Effect::new(move |_| {
        let Some(mark) = reveal.and_then(|r| r.get()) else {
            return;
        };
        if let Some(r) = reveal {
            r.set(None);
        }
        set_timeout(
            move || {
                // the chart may have gone by now
                let found = scene.try_with_untracked(|s| {
                    let placed = s.arrangement.placed.iter().find(|p| p.mark == mark)?;
                    Some(((placed.span.0 - s.origin).num_days() as f64, placed.lane))
                });
                let Some(found) = found.flatten() else {
                    return;
                };
                let (Some(current), Some(b)) =
                    (viewport.try_get_untracked(), bounds.try_get_untracked())
                else {
                    return;
                };
                let mut vp = current.unwrap_or_default();
                vp.centre_on_day(found.0, b);
                vp.centre_on_lane(found.1, b);
                viewport.try_set(Some(vp));
                fade_item(flash, mark, LIGHT);
            },
            Duration::from_millis(150),
        );
    });

    // rows scrolled up under the header are hidden by it
    let under_header = |y: f64| y < layout::HEADER_HEIGHT;
    let hit = move |x: f64, y: f64| {
        (!under_header(y))
            .then(|| hits.with_value(|h| h.hit(x, y)))
            .flatten()
    };
    if let Some(probe) = probe {
        probe.set(Some(Callback::new(move |(x, y): (f64, f64)| {
            let canvas = canvas.try_get_untracked()??;
            let rect = AsRef::<web_sys::Element>::as_ref(&canvas).get_bounding_client_rect();
            let inside = (rect.left()..=rect.right()).contains(&x)
                && (rect.top()..=rect.bottom()).contains(&y);
            let found = inside.then(|| hit(x - rect.left(), y - rect.top()));
            found.map(|item| item.map(|(mark, _)| mark))
        })));
        on_cleanup(move || {
            let _ = probe.try_set(None);
        });
    }
    // a group by its name strip
    let rect_of = move |mark: Mark| -> Option<Rect> {
        hits.with_value(|h| {
            h.items()
                .find(|(m, _)| *m == mark)
                .map(|(_, r)| r)
                .or_else(|| h.headers().find(|(m, ..)| *m == mark).map(|(_, r, _)| r))
        })
    };
    let pin_view = move |node: PlanNode, pin: Pin, faint: bool| -> Option<PinView> {
        // a new item is not on the chart yet but can still be pinned
        let row = rect_of(node).unwrap_or_default();
        let vp = viewport.get_untracked().unwrap_or_default();
        let day = scene.with_untracked(|s| (pin.day - s.origin).num_days()) as f64;
        Some(PinView {
            x: vp.x(day + 0.5),
            row,
            cell: Rect {
                x: vp.x(day),
                y: layout::MONTH_HEIGHT,
                w: vp.day_width,
                h: layout::HEADER_HEIGHT - layout::MONTH_HEIGHT,
            },
            height: size.get_untracked().1,
            sign_y: row.y - 9.0,
            held: pin.held,
            faint,
        })
    };
    let staged_of = move |node: PlanNode| {
        staged.and_then(|s| s.with_untracked(|s| s.clone().filter(|s| s.item == Some(node))))
    };
    let middles = StoredValue::new_local(None::<((i64, i64), f64, f64)>);
    // its grips, plus the hold buttons on the held day's band for the item being edited
    let handles_of = move |node: PlanNode, gripped: bool| {
        let kind = scene.with_untracked(|s| s.placed(node).map(|p| p.kind));
        let mut grips = match (kind, rect_of(node)) {
            // the item being edited shows them all, as shift does for others
            (Some(kind), Some(rect)) if gripped || !readonly && staged_of(node).is_some() => {
                Grips::of(kind, rect, editing.dated.run(node))
            }
            // without editing, only its date grips
            (Some(_), Some(rect)) => {
                let (started, ended) = (editing.dated.run(node), editing.ended.run(node));
                Grips::dates(rect, started, ended)
            }
            _ => Grips::default(),
        };
        let staged = staged_of(node);
        let held = staged.as_ref().filter(|s| !s.fixed).and_then(|s| s.pin);
        if let Some(view) = held.and_then(|p| pin_view(node, p, false)) {
            // a row on the band, half way down, kept inside the chart
            let (wide, high) = size.get_untracked();
            let reach = shift::HOLD_BUTTON * 1.5;
            let x = (view.cell.x + view.cell.w / 2.0).clamp(reach, (wide - reach).max(reach));
            // the cards round the chart move rarely, so where they leave room is kept a moment
            // rather than read from the page on every pointer move and frame
            let key = (x.round() as i64, high.round() as i64);
            let kept = middles
                .get_value()
                .filter(|(k, at, _)| *k == key && now() - at < 250.0);
            let y = match kept {
                Some((.., y)) => y,
                None => {
                    let y = free_middle(canvas.get_untracked(), x, reach, high);
                    middles.set_value(Some((key, now(), y)));
                    y
                }
            };
            for (i, way) in [Held::Earliest, Held::Fixed, Held::Latest]
                .into_iter()
                .enumerate()
            {
                let along = (i as f64 - 1.0) * shift::HOLD_BUTTON;
                grips.list.push((Handle::Hold(way), (x + along, y)));
            }
        }
        grips
    };
    // the pin on the day under `x`, keeping the item's kind of hold, or for a first pin earliest
    // for a start and latest for an end
    let flagged = move |node: PlanNode, end: bool, x: f64| -> Pin {
        let offset = viewport
            .get_untracked()
            .unwrap_or_default()
            .day_at(x)
            .floor() as i64;
        let day = scene.with_untracked(|s| s.origin + chrono::Duration::days(offset));
        let was = staged_of(node).and_then(|s| s.pin);
        let held = was.map_or(if end { Held::Latest } else { Held::Earliest }, |p| p.held);
        Pin { day, held, end }
    };

    // pinned items, and by which end
    let tags = Memo::new(move |_| {
        scene.with(|s| {
            let held = |p: &arrange::Placed| Some((p.mark, editing.pin.run(p.mark)?.end));
            s.arrangement
                .placed
                .iter()
                .filter_map(held)
                .collect::<Vec<_>>()
        })
    });
    // memoised so a pan or a pointer nudge does not recompute it
    let linked = Memo::new(move |_| {
        // with several selected, none of them is the one whose links show
        let several = also.is_some_and(|a| a.with(|a| !a.is_empty()));
        let (hovered, picked) = (hover.get(), selected.get().filter(|_| !several));
        // with something selected, the chain to the hovered item shows instead
        let chain = match (picked, hovered) {
            (Some(a), Some(b)) if a != b => editing.chain.run((a, b)),
            _ => Vec::new(),
        };
        // the selected item keeps its lines; hovering another only shows the chain to it
        let looked = picked.or(hovered);
        // the edited item shows its links as they would be once saved, plus its group links
        let staged = staged
            .and_then(|s| s.get())
            .and_then(|s| Some((s.item.filter(|item| Some(*item) == looked)?, s)));
        match (chain.is_empty(), staged) {
            (false, _) => chain,
            (true, Some((node, staged))) => {
                let before = staged.before.iter().map(|other| Link {
                    from: Anchor::End(*other),
                    to: Anchor::Start(node),
                    role: Role::Before,
                });
                let after = staged.after.iter().map(|other| Link {
                    from: Anchor::End(node),
                    to: Anchor::Start(*other),
                    role: Role::After,
                });
                let groups = links.run(node).into_iter().filter(|l| {
                    matches!(l.to, Anchor::End(PlanNode::TaskGroup(_)))
                        || matches!(l.from, Anchor::Start(PlanNode::TaskGroup(_)))
                });
                before.chain(after).chain(groups).collect()
            }
            (true, None) => looked.map(|m| links.run(m)).unwrap_or_default(),
        }
    });
    if let Some(out) = hovered {
        Effect::new(move |_| out.set(hover.get()));
    }

    let layers = StoredValue::new_local(None::<layers::Layers>);
    let names = StoredValue::new_local(draw::Names::default());
    let scene_gen = StoredValue::new_local(0u64);
    // bumps the generation only when the scene's drawing actually changes
    let drawn = StoredValue::new_local(None::<(NaiveDate, Arrangement, Vec<Section>)>);
    Effect::new(move |_| {
        scene.with(|s| {
            let same = drawn.with_value(|d| {
                d.as_ref().is_some_and(|(origin, arrangement, sections)| {
                    *origin == s.origin && *arrangement == s.arrangement && *sections == s.sections
                })
            });
            if !same {
                // days count from the first, so when that moves the view moves with it, keeping
                // each day where it was on the screen
                let before = drawn.with_value(|d| d.as_ref().map(|(origin, ..)| *origin));
                let moved = before.map_or(0, |before| (before - s.origin).num_days());
                if let Some(mut vp) = viewport.get_untracked().filter(|_| moved != 0) {
                    vp.scroll_x += moved as f64 * vp.day_width;
                    viewport.set(Some(vp));
                }
                drawn.set_value(Some((s.origin, s.arrangement.clone(), s.sections.clone())));
                scene_gen.update_value(|g| *g += 1);
            }
        });
    });
    // the canvas's size in device pixels and the pixel ratio its pen is set up for
    type Surface = ((u32, u32), f64, std::rc::Rc<pen::Pen>);
    let surface = StoredValue::new_local(None::<Surface>);
    let draw = move || {
        let Some((width, height)) = size.try_get_untracked() else {
            return;
        };
        let picked = selected.get();
        let staged = staged.and_then(|s| s.get());
        let (vp, hovered, flashed, today) = (
            viewport.get().unwrap_or_default(),
            hover.get().or_else(|| spot.and_then(|s| s.get())),
            flash.get(),
            today.get(),
        );
        let pointer_at = pointer.get();
        let (editing_shift, near, dragged) = (shift.get(), nearby.get(), drag.get());
        // the edited item keeps its handles; shift shows those of the item near the pointer
        let pinned = staged.as_ref().and_then(|s| s.item);
        let live = gripped_by_page.and_then(|h| h.get());
        let moved = moving.and_then(|m| m.get());
        let gripped = near
            .filter(|_| editing_shift)
            .or(live.map(|l| l.0))
            .or(pinned)
            .or(moved.map(|m| m.0));
        let Some(canvas) = canvas.get() else {
            return;
        };
        let ratio = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
        let pixels = ((width * ratio) as u32, (height * ratio) as u32);
        // resizing a canvas clears it and resets its settings, so only resize when the size
        // changes and the pen's remembered settings stay valid; a browser zoom can change the
        // ratio and the size in step, which leaves the pixels the same
        let kept = surface.with_value(|s| {
            s.as_ref()
                .filter(|(size, at, _)| *size == pixels && *at == ratio)
                .map(|(.., pen)| pen.clone())
        });
        let ctx = match kept {
            Some(pen) => pen,
            None => {
                canvas.set_width(pixels.0);
                canvas.set_height(pixels.1);
                let Some(Ok(ctx)) = canvas
                    .get_context("2d")
                    .ok()
                    .flatten()
                    .map(|c| c.dyn_into::<CanvasRenderingContext2d>())
                else {
                    return;
                };
                let _ = ctx.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0);
                let pen = std::rc::Rc::new(pen::Pen::new(ctx));
                surface.set_value(Some((pixels, ratio, pen.clone())));
                pen
            }
        };
        let ctx: &pen::Pen = &ctx;
        let linked = linked.get();
        let generation = scene_gen.get_value();
        let fresh = layers.with_value(|l| {
            l.as_ref()
                .is_some_and(|l| l.serve(vp, (width, height), ratio, generation, today))
        });
        if !fresh {
            let old = layers.try_update_value(Option::take).flatten();
            let made = scene.with(|scene| {
                layers::render(old, (width, height), ratio, vp, scene, generation, today)
            });
            if let Some((made, found)) = made {
                hits.set_value(found.hits);
                layers.set_value(Some(made));
            }
        }
        layers.with_value(|layers| {
            let Some(layers) = layers else {
                return;
            };
            let at = layers.at(vp);
            hits.update_value(|h| h.offset = at);
            scene.with(|scene| {
                let over_violation = hovered.filter(|m| {
                    hits.with_value(|h| {
                        h.violations()
                            .any(|(v, r)| v == *m && r.contains(pointer_at.0, pointer_at.1))
                    })
                });
                let tip = over_violation.map(|m| violation.run(m));
                let also_now = also.map(|a| a.get()).unwrap_or_default();
                // the selection's band, as its lines are the ones drawn, else the pointer's
                let focus = (!scene.sections.is_empty())
                    .then(|| {
                        let chosen = picked
                            .and_then(|m| scene.placed(m))
                            .and_then(|p| scene.section_at(p.lane));
                        chosen.or_else(|| {
                            hovered?;
                            let lane = (pointer_at.1 - layout::LANES_TOP + vp.scroll_y)
                                / layout::ROW_HEIGHT;
                            (lane >= 0.0)
                                .then(|| scene.section_at(lane as usize))
                                .flatten()
                        })
                    })
                    .flatten();
                let frame = Frame {
                    width,
                    height,
                    top: layout::HEADER_HEIGHT,
                    viewport: vp,
                    scene,
                    today,
                    hover: hovered,
                    selected: picked,
                    staged: staged.as_ref(),
                    nameless: gripped,
                    ghosted: pinned,
                    links: &linked,
                    flash: flashed,
                    tip: tip.as_deref().map(|lines| (lines, pointer_at)),
                    label_left: header_left.map_or(0.0, |l| l.get_untracked()),
                    focus,
                    also: &also_now,
                };
                // the links go between the background and the items
                layers.blit(ctx, at, true);
                draw::paint_selection(ctx, &frame);
                paint_links(ctx, &frame);
                layers.blit(ctx, at, false);
                paint_marks(ctx, &frame, &layers.labels, at);
                names.set_value(paint_names(ctx, &frame));
                paint_header(ctx, &frame);
                paint_notes(ctx, &frame);
                if dragged == Some(Drag::Select) {
                    let (from_x, from_y): (f64, f64) = grabbed_at.get_value();
                    shift::paint_select(
                        ctx,
                        Rect {
                            x: from_x.min(pointer_at.0),
                            y: from_y.min(pointer_at.1),
                            w: (pointer_at.0 - from_x).abs(),
                            h: (pointer_at.1 - from_y).abs(),
                        },
                    );
                }
            });
        });
        // space a pin's sign must avoid, measured only when a sign is drawn
        let taken = std::cell::OnceCell::<Vec<Rect>>::new();
        let taken = || {
            taken.get_or_init(|| {
                let mut taken: Vec<Rect> = hits.with_value(|h| {
                    let strips = h.headers().map(|(_, strip, _)| strip);
                    h.items().map(|(_, r)| r).chain(strips).collect()
                });
                taken.extend(pinned.and_then(rect_of));
                layers.with_value(|layers| {
                    let Some(layers) = layers else {
                        return;
                    };
                    let at = layers.at(vp);
                    for label in &layers.labels {
                        ctx.set_font(label.font);
                        taken.push(Rect {
                            x: label.x + at.0,
                            y: label.y + at.1 - 9.0,
                            w: ctx.text_width(&label.words),
                            h: 18.0,
                        });
                    }
                });
                taken
            })
        };
        // in the free row nearest its item
        let signed = |view: PinView| -> PinView {
            let (left, right) = shift::sign_reach(view.held);
            let free = |y: f64| {
                let (x0, x1, y0, y1) = (view.x - left, view.x + right, y - 9.0, y + 9.0);
                let clear = |r: &Rect| r.x >= x1 || r.x + r.w <= x0 || r.y >= y1 || r.y + r.h <= y0;
                y0 > layout::HEADER_HEIGHT && y1 < height && taken().iter().all(clear)
            };
            let middle = view.row.y + view.row.h / 2.0;
            let rows = (0..12).flat_map(|k| [-f64::from(k), f64::from(k)]);
            let found = rows
                .map(|k| middle + k * layout::ROW_HEIGHT)
                .find(|y| free(*y));
            PinView {
                sign_y: found.unwrap_or(view.sign_y),
                ..view
            }
        };
        // the edited item is marked as it would be once saved
        let staged_end = staged.as_ref().and_then(|s| s.pin).map(|p| p.end);
        let tag = |mark: Mark, end: bool| {
            let dot = scene.with_untracked(|s| {
                s.placed(mark)
                    .is_some_and(|p| p.kind == arrange::Kind::Milestone)
            });
            match rect_of(mark) {
                Some(rect) if dot => shift::paint_dot(ctx, rect),
                Some(rect) => shift::paint_tag(ctx, rect, end),
                None => {}
            }
        };
        tags.with(|tags| {
            for (mark, end) in tags.iter().filter(|(mark, _)| Some(*mark) != pinned) {
                tag(*mark, *end);
            }
        });
        if let Some((node, end)) = pinned.zip(staged_end) {
            tag(node, end);
        }
        // the hovered or selected item's pin faintly, then the edited item's
        if let Some(looked) = hovered.or(picked).filter(|n| Some(*n) != pinned) {
            let pin = editing
                .pin
                .run(looked)
                .and_then(|p| pin_view(looked, p, true))
                .map(signed);
            if let Some(pin) = pin {
                shift::paint_pin(ctx, &pin);
            }
        }
        let flag_dragged = matches!(dragged, Some(Drag::Flag { .. }));
        let held = staged
            .as_ref()
            .and_then(|s| s.pin)
            .filter(|_| !flag_dragged);
        // while picking, the band follows the aimed day
        let aim = staged.as_ref().and_then(|s| s.aim.filter(|_| s.daying));
        let held = held.map(|pin| Pin {
            day: aim.unwrap_or(pin.day),
            ..pin
        });
        if let Some(pin) = pinned.zip(held).and_then(|(n, p)| pin_view(n, p, false)) {
            shift::paint_pin(ctx, &signed(pin));
        }
        // the days it would have once saved, while they differ and nothing is dragged
        let preview = staged
            .as_ref()
            .and_then(|s| Some((s.item?, s.preview.clone()?)))
            .filter(|_| dragged.is_none());
        if let Some((node, (from, to, label))) = preview {
            let placed = scene.with_untracked(|s| {
                let p = s.placed(node)?;
                let offset = |d: NaiveDate| (d - s.origin).num_days() as f64;
                Some((p.lane, offset(from), offset(to)))
            });
            if let (Some((lane, from, to)), Some(origin)) = (placed, rect_of(node)) {
                shift::paint_preview(ctx, origin, vp.bar(from, to, lane), &label);
            }
        }
        if editing_shift || gripped.is_some() {
            // the ends the keys move are handles too, even on an item only selected
            let moving_it = moved.filter(|m| Some(m.0) == gripped);
            let shifted = editing_shift && near.is_some() || live.is_some() || moving_it.is_some();
            let handles = gripped
                .map(|node| handles_of(node, shifted))
                .unwrap_or_default();
            let note = staged
                .as_ref()
                .and_then(|s| Some((rect_of(s.item?)?, s.days.clone()?)));
            let target = |own: PlanNode| {
                hit(pointer_at.0, pointer_at.1)
                    .map(|(m, _)| m)
                    .filter(|m| *m != own)
                    .and_then(rect_of)
            };
            let view = dragged.and_then(|d| {
                Some(match d {
                    Drag::Press { .. } | Drag::Select => return None,
                    Drag::Link { node, right } => DragView::Link {
                        from: handles
                            .list
                            .iter()
                            .find(|(h, _)| *h == Handle::Link { right })
                            .map_or(pointer_at, |(_, p)| *p),
                        over: target(node),
                        right,
                    },
                    Drag::Move(node) => {
                        let (from_x, from_y) = grabbed_at.get_value();
                        let name = scene.with_untracked(|s| {
                            s.arrangement
                                .placed
                                .iter()
                                .find(|p| p.mark == node)
                                .map(|p| p.name.clone())
                                .unwrap_or_default()
                        });
                        let by = (pointer_at.0 - from_x, pointer_at.1 - from_y);
                        // a selected item takes the rest of the selection with it
                        let others = also.map(|a| a.get_untracked()).unwrap_or_default();
                        let with = picked == Some(node) || others.contains(&node);
                        let name = match others.len() {
                            n if with && n > 0 => format!("{name} (+{n})"),
                            _ => name,
                        };
                        // where a drop puts it: in a group dropped on, in the group of an item
                        // dropped on, or at the top level
                        let over = hit(pointer_at.0, pointer_at.1)
                            .map(|(m, _)| m)
                            .filter(|m| *m != node);
                        let into = scene.with_untracked(|s| {
                            let p = s.placed(over?)?;
                            let group = match p.kind {
                                arrange::Kind::Group => p,
                                _ => s.arrangement.placed.iter().find(|g| {
                                    g.kind == arrange::Kind::Group
                                        && g.depth + 1 == p.depth
                                        && (g.lane + 1..g.lane + g.lanes).contains(&p.lane)
                                        && g.span.0 <= p.span.0
                                        && p.span.1 <= g.span.1
                                })?,
                            };
                            let vp = viewport.get_untracked().unwrap_or_default();
                            Some((draw::group_rect(vp, s.origin, group), group.name.clone()))
                        });
                        DragView::Move {
                            into,
                            origin: rect_of(node).unwrap_or(Rect {
                                x: pointer_at.0,
                                y: pointer_at.1,
                                w: 0.0,
                                h: 0.0,
                            }),
                            by,
                            name,
                        }
                    }
                    Drag::Resize {
                        node,
                        last_day,
                        duration,
                    } => {
                        let vp = viewport.get_untracked().unwrap_or_default();
                        let (delta, new) =
                            shift::resized(vp.day_at(pointer_at.0), last_day, duration);
                        let origin = rect_of(node).unwrap_or(Rect {
                            x: pointer_at.0,
                            y: pointer_at.1,
                            w: 0.0,
                            h: 0.0,
                        });
                        DragView::Resize {
                            label: shift::resize_label(delta, new),
                            origin,
                            grown: Rect {
                                w: (origin.w + f64::from(delta) * vp.day_width)
                                    .max(layout::MIN_BAR_WIDTH),
                                ..origin
                            },
                        }
                    }
                    Drag::Flag { node, end } => {
                        match pin_view(node, flagged(node, end, pointer_at.0), false) {
                            Some(pin) => DragView::Flag(signed(pin)),
                            None => DragView::Link {
                                from: pointer_at,
                                over: None,
                                right: end,
                            },
                        }
                    }
                    Drag::Start { node, first_day } => {
                        let vp = viewport.get_untracked().unwrap_or_default();
                        let by = f64::from(day_shift(viewport, pointer_at.0, first_day as f64))
                            * vp.day_width;
                        let origin = rect_of(node).unwrap_or(Rect {
                            x: pointer_at.0,
                            y: pointer_at.1,
                            w: 0.0,
                            h: 0.0,
                        });
                        DragView::Resize {
                            label: format!(
                                "{:+}",
                                day_shift(viewport, pointer_at.0, first_day as f64)
                            ),
                            origin,
                            grown: Rect {
                                x: origin.x + by.min(origin.w - layout::MIN_BAR_WIDTH),
                                w: (origin.w - by).max(layout::MIN_BAR_WIDTH),
                                ..origin
                            },
                        }
                    }
                })
            });
            shift::paint(
                ctx,
                &Overlay {
                    handles,
                    pointer: pointer_at,
                    drag: view,
                    note,
                    pin: staged.as_ref().and_then(|s| s.pin),
                    picked: live
                        .and_then(|l| l.1)
                        .or(staged.as_ref().and_then(|s| s.pick)),
                    active: {
                        let mut active = Vec::new();
                        if let Some((_, start, end)) = moving_it {
                            active.extend(start.then_some(Handle::Start));
                            active.extend(end.then_some(Handle::Resize));
                        }
                        if staged.as_ref().is_some_and(|s| s.grouping) {
                            active.push(Handle::Move);
                        }
                        active
                    },
                },
            );
        }
    };
    let pinned = move || staged.and_then(|s| s.with_untracked(|s| s.as_ref()?.item));
    let due = StoredValue::new_local(false);
    Effect::new(move |_| {
        // any change to these asks for one draw on the next frame. Each is tracked before what
        // is made from it (see AGENTS.md): `scene` before `staged` and the page's `selected`,
        // and those before `linked` and `tags`.
        let _ = (scene.track(), staged.map(|s| s.track()));
        let hovered = hover.get();
        let (dragging, shifted) = (drag.get().is_some(), shift.get());
        let _ = (
            size.track(),
            selected.track(),
            viewport.track(),
            flash.track(),
            today.track(),
            nearby.track(),
            canvas.track(),
            spot.map(|s| s.track()),
            gripped_by_page.map(|h| h.track()),
            moving.map(|m| m.track()),
            header_left.map(|l| l.track()),
            also.map(|a| a.track()),
            linked.track(),
            tags.track(),
        );
        // the pointer only matters while something follows it
        let warns = hovered
            .is_some_and(|m| scene.with_untracked(|s| s.placed(m).is_some_and(|p| p.violated)));
        if dragging || shifted || warns || pinned().is_some() {
            pointer.track();
        }
        if !due.get_value() {
            due.set_value(true);
            request_animation_frame(move || {
                if due.try_set_value(false).is_none() {
                    untrack(draw);
                }
            });
        }
    });

    // the edited item's held day can be grabbed anywhere free on its band
    let band_at = move |x: f64, y: f64| {
        let node = pinned()?;
        let view = pin_view(node, staged_of(node)?.pin?, false)?;
        let within = (view.cell.x..view.cell.x + view.cell.w).contains(&x);
        let free = hit(x, y).is_none() && handles_of(node, false).at(x, y).is_none();
        (within && free).then_some(node)
    };
    let banded = RwSignal::new(false);
    let down = move |ev: PointerEvent| {
        // a handle edits instead of panning
        if ev.pointer_type() == "mouse" {
            let (x, y) = (f64::from(ev.offset_x()), f64::from(ev.offset_y()));
            let held = gripped_by_page.and_then(|h| h.get_untracked()).map(|h| h.0);
            let gripped = nearby
                .get_untracked()
                .filter(|_| ev.shift_key() && !readonly)
                .or(held)
                .or_else(pinned);
            let shifted =
                ev.shift_key() && !readonly && nearby.get_untracked().is_some() || held.is_some();
            let on_handle =
                gripped.and_then(|node| handles_of(node, shifted).at(x, y).map(|h| (node, h)));
            if let Some(node) = band_at(x, y).filter(|_| on_handle.is_none()) {
                if let Some(canvas) = canvas.get_untracked() {
                    let element: &web_sys::Element = canvas.as_ref();
                    let _ = element.set_pointer_capture(ev.pointer_id());
                }
                grabbed_at.set_value((x, y));
                let end = staged_of(node).and_then(|s| s.pin).is_some_and(|p| p.end);
                drag.set(Some(Drag::Flag { node, end }));
                edge_scroll(viewport, bounds, pointer, drag);
                return;
            }
            if let Some((node, handle)) = on_handle {
                if let Some(canvas) = canvas.get_untracked() {
                    let element: &web_sys::Element = canvas.as_ref();
                    let _ = element.set_pointer_capture(ev.pointer_id());
                }
                grabbed_at.set_value((x, y));
                grabbed_day.set_value(
                    viewport
                        .get_untracked()
                        .unwrap_or_default()
                        .day_at(x)
                        .floor(),
                );
                drag.set(Some(match handle {
                    Handle::Link { right } => Drag::Link { node, right },
                    Handle::Move => Drag::Move(node),
                    Handle::Hold(_) => Drag::Press { node, handle },
                    Handle::Start => {
                        let first = scene.with_untracked(|s| {
                            s.placed(node).map(|p| (p.span.0 - s.origin).num_days())
                        });
                        Drag::Start {
                            node,
                            first_day: first.unwrap_or(0),
                        }
                    }
                    Handle::Resize => {
                        let end = scene.with_untracked(|s| {
                            s.arrangement
                                .placed
                                .iter()
                                .find(|p| p.mark == node)
                                .map(|p| (s.origin, p.span.1))
                        });
                        let last_day = end.map_or(0, |(start, end)| (end - start).num_days() - 1);
                        Drag::Resize {
                            node,
                            last_day,
                            duration: editing.duration.run(node),
                        }
                    }
                }));
                edge_scroll(viewport, bounds, pointer, drag);
                return;
            }
        }
        // shift and a drag on nothing draws a selection box instead of panning
        if ev.pointer_type() == "mouse" && ev.shift_key() && !readonly && on_box.is_some() {
            let (x, y) = (f64::from(ev.offset_x()), f64::from(ev.offset_y()));
            if hit(x, y).is_none() {
                if let Some(canvas) = canvas.get_untracked() {
                    let element: &web_sys::Element = canvas.as_ref();
                    let _ = element.set_pointer_capture(ev.pointer_id());
                }
                grabbed_at.set_value((x, y));
                drag.set(Some(Drag::Select));
                return;
            }
        }
        if let Some(canvas) = canvas.get_untracked() {
            let element: &web_sys::Element = canvas.as_ref();
            let _ = element.set_pointer_capture(ev.pointer_id());
        }
        gesture.update_value(|g| {
            if g.touches.is_empty() {
                g.travelled = 0.0;
                g.velocity = (0.0, 0.0);
                g.touch = ev.pointer_type() != "mouse";
            }
            g.generation += 1;
            g.last_time = now();
            g.touches.insert(
                ev.pointer_id(),
                (f64::from(ev.client_x()), f64::from(ev.client_y())),
            );
        });
    };

    let moved = move |ev: PointerEvent| {
        let (x, y) = (f64::from(ev.offset_x()), f64::from(ev.offset_y()));
        pointer.set((x, y));
        // set only on a change, as each set redraws
        let shifted = ev.shift_key() && !readonly;
        if shift.get_untracked() != shifted {
            shift.set(shifted);
        }
        if drag.get_untracked().is_some() {
            return;
        }
        let aiming = pinned().and_then(|node| {
            let staged = staged_of(node).filter(|s| s.daying)?;
            Some((node, staged.pin?))
        });
        if let Some((node, pin)) = aiming.filter(|_| ev.pointer_type() == "mouse") {
            let day = flagged(node, pin.end, x).day;
            pointer_aim.set_value(Some(day));
            editing.aim.run((node, day));
        }
        let on_band = ev.pointer_type() == "mouse" && band_at(x, y).is_some();
        if banded.get_untracked() != on_band {
            banded.set(on_band);
        }
        if ev.shift_key() && !readonly {
            // the handles stay while the pointer is on one
            let on_handle = nearby
                .get_untracked()
                .is_some_and(|n| handles_of(n, true).at(x, y).is_some());
            if !on_handle {
                let found = hits.with_value(|h| {
                    h.items()
                        .chain(h.headers().map(|(m, r, _)| (m, r)))
                        .find(|(_, r)| shift::near(*r, x, y))
                        .map(|(m, _)| m)
                });
                let found = found.filter(|_| !under_header(y));
                if nearby.get_untracked() != found {
                    nearby.set(found);
                }
            }
        } else if nearby.with_untracked(Option::is_some) {
            nearby.set(None);
        }
        // a pan sweeps bars under the pointer, which are not being looked at
        let panning = gesture.with_value(|g| !g.touches.is_empty());
        if ev.pointer_type() == "mouse" && !panning {
            let over = hit(x, y).map(|(m, _)| m);
            if hover.get_untracked() != over {
                hover.set(over);
            }
        }
        let here = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let b = bounds.get_untracked();
        gesture.update_value(|g| {
            let Some(before) = g.touches.get(&ev.pointer_id()).copied() else {
                return;
            };
            let others: Vec<(f64, f64)> = g
                .touches
                .iter()
                .filter(|(id, _)| **id != ev.pointer_id())
                .map(|(_, p)| *p)
                .collect();
            let (dx, dy) = (here.0 - before.0, here.1 - before.1);
            g.travelled += dx.abs() + dy.abs();
            let mut vp = viewport.get_untracked().unwrap_or_default();
            match others.first() {
                None => {
                    vp.drag(dx, dy, b);
                    let dt = now() - g.last_time;
                    g.velocity = if dt > 0.0 {
                        (dx / dt, dy / dt)
                    } else {
                        (0.0, 0.0)
                    };
                }
                Some(other) => {
                    // pinch zoom
                    let old = (before.0 - other.0).hypot(before.1 - other.1);
                    let new = (here.0 - other.0).hypot(here.1 - other.1);
                    if old > 1.0 {
                        let middle = (here.0 + other.0) / 2.0;
                        let left = canvas.get_untracked().map_or(0.0, |c| {
                            AsRef::<web_sys::Element>::as_ref(&c)
                                .get_bounding_client_rect()
                                .left()
                        });
                        vp.zoom(middle - left, new / old, b);
                    }
                }
            }
            g.last_time = now();
            viewport.set(Some(vp));
            g.touches.insert(ev.pointer_id(), here);
        });
    };

    // shift-tapping an item linked to the selected one cuts the link
    let tap = move |x: f64, y: f64, shifted: bool| {
        // while picking the held day, a click anywhere sets it
        let picking = pinned().and_then(staged_of).filter(|s| s.daying);
        if let Some((node, pin)) = picking.and_then(|s| s.item.zip(s.pin)) {
            editing
                .constrain
                .run((node, pin.end, flagged(node, pin.end, x).day));
            return;
        }
        let person = names.with_value(|n| {
            n.people
                .iter()
                .find(|(_, pill)| pill.contains(x, y))
                .map(|(who, _)| *who)
        });
        let plan_row = names.with_value(|n| {
            n.plans
                .iter()
                .find(|(_, _, row)| row.contains(x, y))
                .map(|(mark, name, _)| (*mark, name.contains(x, y)))
        });
        let (person, plan_row) = match under_header(y) {
            true => (None, None),
            false => (person, plan_row),
        };
        if let Some(who) = person {
            open_person.run(who);
        } else if let Some((mark, on_name)) = plan_row {
            if on_name {
                on_open.run(mark);
            } else {
                on_toggle.run(mark);
            }
        } else if let Some((node, fold)) = hit(x, y) {
            let on_violation = hits.with_value(|h| h.violations().any(|(_, r)| r.contains(x, y)));
            let chosen = selected.get_untracked();
            match (fold, on_violation) {
                (_, true) => {}
                (true, false) => on_toggle.run(node),
                (false, false) => match on_shift_tap.filter(|_| shifted && chosen.is_some()) {
                    Some(add) => add.run(node),
                    None => on_open.run(node),
                },
            }
        } else if let Some(blank) = on_blank {
            blank.run(());
        }
    };

    let up = move |ev: PointerEvent| {
        let (x, y) = (f64::from(ev.offset_x()), f64::from(ev.offset_y()));
        if let Some(done) = drag.get_untracked() {
            drag.set(None);
            let (from_x, from_y) = grabbed_at.get_value();
            if let Drag::Press { node, handle } = done {
                match handle {
                    _ if handles_of(node, false).at(x, y) != Some(handle) => {}
                    Handle::Hold(way) => editing.hold.run((node, way)),
                    _ => {}
                }
                return;
            }
            if (from_x - x).hypot(from_y - y) < TAP_MOUSE {
                match done {
                    Drag::Link { node, right } => editing.pick.run((node, right)),
                    Drag::Flag { node, .. } => editing.daying.run(node),
                    _ => tap(x, y, ev.shift_key() && !readonly),
                }
                return;
            }
            let over = hit(x, y).map(|(m, _)| m);
            match done {
                Drag::Link { node, right } => {
                    if let Some(other) = over.filter(|o| *o != node) {
                        editing.link.run((node, other, right));
                    }
                }
                // the middle grip only moves it into a group or out of one; a started item's
                // days are dragged by its edges
                Drag::Move(node) => {
                    if over != Some(node) {
                        editing.moved.run((node, over));
                    }
                }
                Drag::Press { .. } => {}
                Drag::Select => {
                    let (x0, x1) = (from_x.min(x), from_x.max(x));
                    let (y0, y1) = (from_y.min(y), from_y.max(y));
                    let mut inside: Vec<PlanNode> = hits.with_value(|h| {
                        h.items()
                            .filter(|(_, r)| {
                                r.x >= x0 && r.x + r.w <= x1 && r.y >= y0 && r.y + r.h <= y1
                            })
                            .map(|(m, _)| m)
                            .collect()
                    });
                    // a task split across people is there once for each
                    let mut seen = std::collections::HashSet::new();
                    inside.retain(|n| seen.insert(*n));
                    if let Some(on_box) = on_box {
                        on_box.run(inside);
                    }
                }
                Drag::Flag { node, end } => {
                    editing
                        .constrain
                        .run((node, end, flagged(node, end, x).day));
                }
                Drag::Start { node, first_day } => {
                    let by = day_shift(viewport, x, first_day as f64);
                    if by != 0 {
                        editing.restart.run((node, by));
                    }
                }
                Drag::Resize {
                    last_day,
                    duration,
                    node,
                } => {
                    let day = viewport.get_untracked().unwrap_or_default().day_at(x);
                    let (delta, _) = shift::resized(day, last_day, duration);
                    if delta != 0 {
                        editing.resize.run((node, delta));
                    }
                }
            }
            return;
        }
        let (tapped, released, velocity, generation) = gesture
            .try_update_value(|g| {
                let limit = if g.touch { TAP_TOUCH } else { TAP_MOUSE };
                let count = g.touches.len();
                // a press the chart did not take as a pan, like a drag let go, is not one
                let released = g.touches.remove(&ev.pointer_id()).is_some();
                let tap = released && count == 1 && g.travelled < limit;
                // a pan held still before letting go has stopped
                let still = now() - g.last_time > STILL_MS;
                let velocity = match g.touches.is_empty() {
                    true => std::mem::take(&mut g.velocity),
                    false => g.velocity,
                };
                let velocity = if still { (0.0, 0.0) } else { velocity };
                (tap, released, velocity, g.generation)
            })
            .unwrap_or_default();
        if tapped {
            tap(x, y, ev.shift_key() && !readonly);
            return;
        }
        let empty = gesture.with_value(|g| g.touches.is_empty());
        if released && empty {
            flick(
                viewport,
                bounds,
                gesture,
                generation,
                (velocity.0 * 1000.0, velocity.1 * 1000.0),
            );
        }
    };

    // a drag the browser took away ends here, or its scrolling at the edge would go on
    let cancelled = move |ev: PointerEvent| {
        gesture.update_value(|g| {
            g.touches.remove(&ev.pointer_id());
        });
        if drag.with_untracked(Option::is_some) {
            drag.set(None);
        }
        hover.set(None);
    };

    // zooms with shift or ctrl; otherwise the page scrolls the chart itself
    let wheel = move |ev: WheelEvent| {
        let b = bounds.get_untracked();
        let x = f64::from(ev.offset_x());
        let zoom = if ev.shift_key() {
            // some browsers turn a shifted wheel sideways
            let delta = if ev.delta_y() != 0.0 {
                ev.delta_y()
            } else {
                ev.delta_x()
            };
            (delta != 0.0).then_some(if delta > 0.0 { 0.9 } else { 1.1 })
        } else if ev.ctrl_key() || ev.meta_key() {
            Some((-ev.delta_y() / 300.0).exp())
        } else {
            None
        };
        if let Some(factor) = zoom {
            ev.prevent_default();
            let mut vp = viewport.get_untracked().unwrap_or_default();
            vp.zoom(x, factor, b);
            viewport.set(Some(vp));
        }
    };

    view! {
        <div class="ganttscroll" node_ref=scroller on:scroll=follow_native>
        <div class="ganttspan" node_ref=spacer>
        <canvas
            class="gantt"
            node_ref=canvas
            style:width=move || format!("{}px", size.get().0)
            style:height=move || format!("{}px", size.get().1)
            style:cursor=move || match (banded.get(), hover.get()) {
                (true, _) => "ew-resize",
                (false, Some(_)) => "pointer",
                (false, None) => "default",
            }
            on:pointerdown=down
            on:pointermove=moved
            on:pointerup=up
            on:dblclick=move |ev| {
                if let Some((node, false)) = hit(f64::from(ev.offset_x()), f64::from(ev.offset_y())) {
                    on_edit.run(node);
                }
            }
            on:pointercancel=cancelled
            // after any pointerup, which has ended its drag already
            on:lostpointercapture=move |_| if drag.with_untracked(Option::is_some) { drag.set(None) }
            on:pointerleave=move |ev| {
                if ev.pointer_type() == "mouse" {
                    hover.set(None);
                }
            }
            on:wheel=wheel
        ></canvas>
        </div>
        </div>
    }
}
// }}}

// helpers {{{
/// One frame of the keys' pan, asking for the next while it lasts. It ends once it comes to rest,
/// once anything else moves the chart, or once the chart is gone.
fn ease(
    pan: StoredValue<pan::Pan, LocalStorage>,
    viewport: RwSignal<Option<Viewport>>,
    bounds: Signal<Bounds>,
) {
    let (Some(vp), Some(b)) = (viewport.try_get_untracked(), bounds.try_get_untracked()) else {
        return;
    };
    let mut vp = vp.unwrap_or_default();
    let now = js_sys::Date::now();
    let Some(Some(to)) = pan.try_update_value(|p| p.step(now, (vp.scroll_x, vp.scroll_y))) else {
        return;
    };
    (vp.scroll_x, vp.scroll_y) = to;
    vp.scroll(0.0, 0.0, b);
    viewport.set(Some(vp));
    let running = pan.try_update_value(|p| {
        p.placed((vp.scroll_x, vp.scroll_y));
        p.running()
    });
    if running == Some(true) {
        request_animation_frame(move || ease(pan, viewport, bounds));
    }
}

/// The system asks for as little movement as can be
fn reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| {
            w.match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten()
        })
        .is_some_and(|m| m.matches())
}

fn day_shift(viewport: RwSignal<Option<Viewport>>, x: f64, grabbed: f64) -> i32 {
    (viewport
        .get_untracked()
        .unwrap_or_default()
        .day_at(x)
        .floor()
        - grabbed) as i32
}

// }}}

// edge_scroll {{{
/// Scrolls while a handle is dragged near the chart's edge
fn edge_scroll(
    viewport: RwSignal<Option<Viewport>>,
    bounds: Signal<Bounds>,
    pointer: RwSignal<(f64, f64)>,
    drag: RwSignal<Option<Drag>>,
) {
    let (Some(Some(_)), Some(b), Some((x, y))) = (
        drag.try_get_untracked(),
        bounds.try_get_untracked(),
        pointer.try_get_untracked(),
    ) else {
        return;
    };
    let push = |at: f64, size: f64, lead: f64| {
        if at < lead + shift::EDGE {
            12.0
        } else if at > size - shift::EDGE {
            -12.0
        } else {
            0.0
        }
    };
    let (dx, dy) = (
        push(x, b.width, 0.0),
        push(y, b.height, layout::HEADER_HEIGHT),
    );
    if dx != 0.0 || dy != 0.0 {
        let mut vp = viewport.try_get_untracked().flatten().unwrap_or_default();
        vp.drag(dx, dy, b);
        viewport.try_set(Some(vp));
    }
    request_animation_frame(move || edge_scroll(viewport, bounds, pointer, drag));
}
// }}}

// flick {{{
fn flick(
    viewport: RwSignal<Option<Viewport>>,
    bounds: Signal<Bounds>,
    gesture: StoredValue<Gesture, LocalStorage>,
    generation: u32,
    (vx, vy): (f64, f64),
) {
    let (vx, vy) = (vx * FRICTION, vy * FRICTION);
    let stale = gesture
        .try_with_value(|g| g.generation != generation)
        .unwrap_or(true);
    if stale || (vx.abs() < 0.5 && vy.abs() < 0.5) {
        return;
    }
    let (Some(current), Some(b)) = (viewport.try_get_untracked(), bounds.try_get_untracked())
    else {
        return;
    };
    let mut vp = current.unwrap_or_default();
    vp.drag(vx * 0.016, vy * 0.016, b);
    viewport.try_set(Some(vp));
    request_animation_frame(move || flick(viewport, bounds, gesture, generation, (vx, vy)));
}
// }}}

// constants {{{
/// `r,g,b` of the fading reveal outline
const LIGHT: &str = "200,200,205";
// }}}

// Gesture supporting types {{{
type Flash = RwSignal<Option<(Mark, f64, &'static str)>>;
// }}}

// helpers {{{
fn fade_item(flash: Flash, mark: Mark, rgb: &'static str) {
    fn fade(flash: Flash, mark: Mark, rgb: &'static str, alpha: f64) {
        if alpha <= 0.0 {
            flash.try_set(None);
            return;
        }
        flash.try_set(Some((mark, alpha, rgb)));
        set_timeout(
            move || fade(flash, mark, rgb, alpha - 0.06),
            Duration::from_millis(70),
        );
    }
    fade(flash, mark, rgb, 1.0);
}
// }}}

// free_middle {{{
/// The middle of the tallest stretch of the chart under the header, at `x` give or take `reach`,
/// that the editor's cards do not cover
fn free_middle(canvas: Option<web_sys::HtmlCanvasElement>, x: f64, reach: f64, high: f64) -> f64 {
    let top = layout::HEADER_HEIGHT;
    let fallback = (top + high) / 2.0;
    let Some(canvas) = canvas else {
        return fallback;
    };
    let origin = canvas.get_bounding_client_rect();
    let cards = ".contextbar.docked, .infopanel.docked, .workerwin, .editsheet";
    let Ok(found) = document().query_selector_all(cards) else {
        return fallback;
    };
    let mut covered: Vec<(f64, f64)> = (0..found.length())
        .filter_map(|i| found.item(i)?.dyn_into::<web_sys::Element>().ok())
        .map(|el| el.get_bounding_client_rect())
        .filter(|r| r.height() > 0.0)
        .filter(|r| r.left() - origin.left() < x + reach && r.right() - origin.left() > x - reach)
        .map(|r| (r.top() - origin.top(), r.bottom() - origin.top()))
        .collect();
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut best, mut from) = ((top, top), top);
    for (start, end) in covered.into_iter().chain([(high, high)]) {
        if start - from > best.1 - best.0 {
            best = (from, start.min(high));
        }
        from = from.max(end);
    }
    if best.1 - best.0 < shift::HOLD_BUTTON {
        return fallback;
    }
    (best.0 + best.1) / 2.0
}
// }}}
