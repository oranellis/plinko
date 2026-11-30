//! A canvas context that skips setting what is already set, saving a JavaScript call and a font
//! parse. Its methods shadow the context's own; the rest are reached through `Deref`.

// modules {{{
use std::{cell::RefCell, collections::HashMap, ops::Deref};

use wasm_bindgen::{JsValue, intern};
use web_sys::{CanvasGradient, CanvasRenderingContext2d};
// }}}

// changed {{{
fn changed<T: PartialEq + Clone>(field: &mut Option<T>, value: &T) -> bool {
    if field.as_ref() == Some(value) {
        return false;
    }
    *field = Some(value.clone());
    true
}

/// `changed` for text, which allocates only when it has changed
fn changed_str(field: &mut Option<String>, value: &str) -> bool {
    if field.as_deref() == Some(value) {
        return false;
    }
    *field = Some(value.to_string());
    true
}
// }}}

pub struct Pen {
    ctx: CanvasRenderingContext2d,
    state: RefCell<State>,
    saved: RefCell<Vec<State>>,
    /// Text widths by font, then text
    widths: RefCell<HashMap<String, HashMap<String, f64>>>,
    /// The free hours' shade on a pie, round the origin, by radius
    shades: RefCell<HashMap<u64, CanvasGradient>>,
}

// Pen supporting types {{{
#[derive(Clone, Default)]
struct State {
    fill: Option<String>,
    stroke: Option<String>,
    font: Option<String>,
    baseline: Option<String>,
    align: Option<String>,
    width: Option<f64>,
}
// }}}

// impl Pen {{{
impl Deref for Pen {
    type Target = CanvasRenderingContext2d;
    fn deref(&self) -> &CanvasRenderingContext2d {
        &self.ctx
    }
}

impl Pen {
    /// The context's settings must be the defaults, as after the canvas is resized
    pub fn new(ctx: CanvasRenderingContext2d) -> Self {
        Self {
            ctx,
            state: RefCell::default(),
            saved: RefCell::default(),
            widths: RefCell::default(),
            shades: RefCell::default(),
        }
    }

    /// The shade for a pie of `radius`, made once, centred on the origin: fill with it moved to
    /// the pie's centre
    pub fn pie_shade(&self, radius: f64) -> Option<CanvasGradient> {
        let key = radius.to_bits();
        if let Some(shade) = self.shades.borrow().get(&key) {
            return Some(shade.clone());
        }
        let shade = self
            .ctx
            .create_radial_gradient(0.0, 0.0, 0.0, 0.0, 0.0, radius)
            .ok()?;
        let _ = shade.add_color_stop(0.0, "#48484c");
        let _ = shade.add_color_stop(1.0, "#3b3b3e");
        self.shades.borrow_mut().insert(key, shade.clone());
        Some(shade)
    }

    pub fn set_fill_style_str(&self, colour: &str) {
        if changed_str(&mut self.state.borrow_mut().fill, colour) {
            self.ctx.set_fill_style_str(colour);
        }
    }

    pub fn set_stroke_style_str(&self, colour: &str) {
        if changed_str(&mut self.state.borrow_mut().stroke, colour) {
            self.ctx.set_stroke_style_str(colour);
        }
    }

    pub fn set_fill_style_canvas_gradient(&self, gradient: &CanvasGradient) {
        self.state.borrow_mut().fill = None;
        self.ctx.set_fill_style_canvas_gradient(gradient);
    }

    pub fn set_stroke_style_canvas_gradient(&self, gradient: &CanvasGradient) {
        self.state.borrow_mut().stroke = None;
        self.ctx.set_stroke_style_canvas_gradient(gradient);
    }

    pub fn set_font(&self, font: &str) {
        if changed_str(&mut self.state.borrow_mut().font, font) {
            self.ctx.set_font(intern(font));
        }
    }

    pub fn set_text_baseline(&self, baseline: &str) {
        if changed_str(&mut self.state.borrow_mut().baseline, baseline) {
            self.ctx.set_text_baseline(intern(baseline));
        }
    }

    pub fn set_text_align(&self, align: &str) {
        if changed_str(&mut self.state.borrow_mut().align, align) {
            self.ctx.set_text_align(intern(align));
        }
    }

    pub fn set_line_width(&self, width: f64) {
        if changed(&mut self.state.borrow_mut().width, &width) {
            self.ctx.set_line_width(width);
        }
    }

    /// Not interned, as names are many and the cache keeps every one for good
    pub fn fill_text(&self, text: &str, x: f64, y: f64) -> Result<(), JsValue> {
        self.ctx.fill_text(text, x, y)
    }

    pub fn text_width(&self, text: &str) -> f64 {
        let state = self.state.borrow();
        let font = state.font.as_deref().unwrap_or_default();
        let known = self
            .widths
            .borrow()
            .get(font)
            .and_then(|w| w.get(text))
            .copied();
        if let Some(width) = known {
            return width;
        }
        let width = self.ctx.measure_text(text).map_or(0.0, |m| m.width());
        let mut widths = self.widths.borrow_mut();
        if widths.values().map(HashMap::len).sum::<usize>() > 5000 {
            widths.clear();
        }
        let of_font = widths.entry(font.to_string()).or_default();
        of_font.insert(text.to_string(), width);
        width
    }

    pub fn save(&self) {
        self.saved.borrow_mut().push(self.state.borrow().clone());
        self.ctx.save();
    }

    pub fn restore(&self) {
        if let Some(state) = self.saved.borrow_mut().pop() {
            *self.state.borrow_mut() = state;
        }
        self.ctx.restore();
    }
}
// }}}
