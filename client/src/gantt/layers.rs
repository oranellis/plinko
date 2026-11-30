//! Cached background and item layers, so hovering only redraws the overlay. They are drawn larger
//! than the screen, so scrolling just moves them until the screen nears their edge.

// modules {{{
use std::rc::Rc;

use chrono::NaiveDate;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::gantt::{
    draw::{Found, Frame, Label, paint_back, paint_nodes},
    layout::Viewport,
    pen::Pen,
    scene::Scene,
};
// }}}

pub struct Layers {
    back: Image,
    nodes: Image,
    key: Key,
    /// The drawn area in chart pixels, which can be less than the canvas holds
    size: (f64, f64),
    ratio: f64,
    /// The size the canvases were allocated for
    room: (f64, f64),
    /// The drawn area's top left in chart pixels
    origin: (f64, f64),
    /// Positioned relative to the layers
    pub labels: Vec<Label>,
}

// constants {{{
/// Margin drawn past each side of the screen, as a share of it, capped
const SPARE: f64 = 0.5;
const SPARE_X: f64 = 600.0;
const SPARE_Y: f64 = 400.0;
/// Device pixels in a layer, under the most Safari draws in one canvas, 4096 squared
const MAX_PIXELS: f64 = 16_000_000.0;
// }}}

// Layers supporting types {{{
/// The layers are redrawn when any of this changes
#[derive(Clone, Copy, PartialEq)]
struct Key {
    /// The screen's size in device pixels
    pixels: (u32, u32),
    day_width: f64,
    generation: u64,
    today: NaiveDate,
}

struct Image {
    canvas: HtmlCanvasElement,
    pen: Rc<Pen>,
}
// }}}

// impl Image {{{
impl Image {
    fn new(width: u32, height: u32, ratio: f64) -> Option<Self> {
        let canvas = web_sys::window()?
            .document()?
            .create_element("canvas")
            .ok()?
            .dyn_into::<HtmlCanvasElement>()
            .ok()?;
        canvas.set_width(width);
        canvas.set_height(height);
        let ctx = canvas
            .get_context("2d")
            .ok()??
            .dyn_into::<CanvasRenderingContext2d>()
            .ok()?;
        let _ = ctx.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0);
        Some(Self {
            canvas,
            pen: Rc::new(Pen::new(ctx)),
        })
    }
}

/// A canvas waiting to be collected still holds its pixels, which a phone runs short of
impl Drop for Image {
    fn drop(&mut self) {
        self.canvas.set_width(0);
        self.canvas.set_height(0);
    }
}
// }}}

// fitted {{{
/// `room`, with its margin round the screen shrunk as far as it takes to fit `MAX_PIXELS` at
/// `ratio`
fn fitted(room: (f64, f64), (width, height): (f64, f64), ratio: f64) -> (f64, f64) {
    let most = MAX_PIXELS / (ratio * ratio);
    if room.0 * room.1 <= most {
        return room;
    }
    // the share s of the margin kept solves (width + s mx)(height + s my) = most
    let (mx, my) = (room.0 - width, room.1 - height);
    let (a, b, c) = (mx * my, width * my + height * mx, width * height - most);
    let s = match a > 0.0 {
        true => (-b + (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a),
        false if b > 0.0 => -c / b,
        false => 0.0,
    };
    let s = s.clamp(0.0, 1.0);
    (
        width + (s * mx / 2.0).floor() * 2.0,
        height + (s * my / 2.0).floor() * 2.0,
    )
}
// }}}

// impl Layers {{{
impl Layers {
    /// The layers' top left on screen
    pub fn at(&self, viewport: Viewport) -> (f64, f64) {
        (
            self.origin.0 - viewport.scroll_x,
            self.origin.1 - viewport.scroll_y,
        )
    }

    /// Whether they are up to date and still cover the screen
    pub fn serve(
        &self,
        viewport: Viewport,
        (width, height): (f64, f64),
        ratio: f64,
        generation: u64,
        today: NaiveDate,
    ) -> bool {
        let (x, y) = self.at(viewport);
        self.key == key((width, height), ratio, viewport, generation, today)
            && x <= 0.0
            && y <= 0.0
            && x + self.size.0 >= width
            && y + self.size.1 >= height
    }

    pub fn blit(&self, ctx: &Pen, at: (f64, f64), back: bool) {
        let image = if back { &self.back } else { &self.nodes };
        let _ = ctx.draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            &image.canvas,
            0.0,
            0.0,
            self.size.0 * self.ratio,
            self.size.1 * self.ratio,
            at.0,
            at.1,
            self.size.0,
            self.size.1,
        );
    }
}
// }}}

// key {{{
fn key(
    (width, height): (f64, f64),
    ratio: f64,
    viewport: Viewport,
    generation: u64,
    today: NaiveDate,
) -> Key {
    Key {
        pixels: ((width * ratio) as u32, (height * ratio) as u32),
        day_width: viewport.day_width,
        generation,
        today,
    }
}
// }}}

// render {{{
/// Reuses the old canvases when they are the right size
pub fn render(
    old: Option<Layers>,
    (width, height): (f64, f64),
    ratio: f64,
    viewport: Viewport,
    scene: &Scene,
    generation: u64,
    today: NaiveDate,
) -> Option<(Layers, Found)> {
    let room = (
        width + 2.0 * (width * SPARE).min(SPARE_X).round(),
        height + 2.0 * (height * SPARE).min(SPARE_Y).round(),
    );
    // a canvas past what the browser allows draws nothing: the margin goes first, then sharpness
    let room = fitted(room, (width, height), ratio);
    let drawn_ratio = ratio.min((MAX_PIXELS / (room.0 * room.1)).sqrt());
    let margin = ((room.0 - width) / 2.0, (room.1 - height) / 2.0);
    // while zooming every step redraws anyway, so only a small margin is drawn
    let zooming = old
        .as_ref()
        .is_some_and(|l| l.key.day_width != viewport.day_width);
    let (spare_x, spare_y) = if zooming {
        (
            (width * 0.05).round().min(margin.0),
            (height * 0.05).round().min(margin.1),
        )
    } else {
        margin
    };
    let size = (width + 2.0 * spare_x, height + 2.0 * spare_y);
    let pixels = ((room.0 * drawn_ratio) as u32, (room.1 * drawn_ratio) as u32);
    let reusable = old.filter(|l| {
        l.room == room && l.back.canvas.width() == pixels.0 && l.back.canvas.height() == pixels.1
    });
    let (back, nodes) = match reusable {
        Some(l) => (l.back, l.nodes),
        None => (
            Image::new(pixels.0, pixels.1, drawn_ratio)?,
            Image::new(pixels.0, pixels.1, drawn_ratio)?,
        ),
    };
    let origin = (viewport.scroll_x - spare_x, viewport.scroll_y - spare_y);
    let window = Viewport {
        scroll_x: origin.0,
        scroll_y: origin.1,
        ..viewport
    };
    let frame = Frame {
        width: size.0,
        height: size.1,
        top: 0.0,
        viewport: window,
        scene,
        today,
        hover: None,
        selected: None,
        staged: None,
        nameless: None,
        ghosted: None,
        links: &[],
        flash: None,
        tip: None,
        label_left: 0.0,
        focus: None,
        also: &[],
    };
    let mut found = Found::default();
    paint_back(&back.pen, &frame, &mut found);
    // this layer is transparent, so the old drawing must be wiped
    nodes.pen.clear_rect(0.0, 0.0, room.0, room.1);
    paint_nodes(&nodes.pen, &frame, &mut found);
    let labels = std::mem::take(&mut found.labels);
    Some((
        Layers {
            back,
            nodes,
            key: key((width, height), ratio, viewport, generation, today),
            size,
            ratio: drawn_ratio,
            room,
            origin,
            labels,
        },
        found,
    ))
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_gives_up_margin_to_fit_a_canvas() {
        let spare = |(w, h): (f64, f64)| (w + 2.0 * SPARE_X, h + 2.0 * SPARE_Y);
        // small enough already
        assert_eq!(
            fitted(spare((800.0, 600.0)), (800.0, 600.0), 2.0),
            spare((800.0, 600.0))
        );
        // a large tablet's screen, and a desktop one, at twice the pixels
        for screen in [(1366.0, 1024.0), (1920.0, 1080.0)] {
            let room = fitted(spare(screen), screen, 2.0);
            assert!(room.0 * room.1 * 4.0 <= MAX_PIXELS, "{screen:?} {room:?}");
            assert!(
                room.0 > screen.0 && room.1 > screen.1,
                "{screen:?} {room:?}"
            );
            assert_eq!((room.0 - screen.0) % 2.0, 0.0);
        }
        // a screen too big to fit whole keeps no margin, and is drawn less sharp
        assert_eq!(
            fitted(spare((4000.0, 3000.0)), (4000.0, 3000.0), 2.0),
            (4000.0, 3000.0)
        );
    }
}
// }}}
