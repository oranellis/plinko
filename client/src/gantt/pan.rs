//! The chart's keyboard panning: each press moves the aim and the chart eases there along an S
//! curve, starting at the speed it already has and coming to rest on the aim. A press while it
//! moves aims further on and starts a fresh curve from where it is, at the speed it has, so the
//! motion never jolts; one fast the other way overshoots a little and comes back.

// constants {{{
/// Milliseconds a curve takes, from the last press to rest
pub const DURATION: f64 = 250.0;
/// Days, or lanes, each press moves the aim
pub const STEP: f64 = 4.0;
// }}}

/// A point or a velocity in pixels, across and down
pub type Pair = (f64, f64);

// Curve {{{
/// A cubic Hermite curve from `from` at `speed` (pixels per millisecond) to `to` at rest, over
/// `DURATION` from `start`
#[derive(Clone, Copy, Debug, PartialEq)]
struct Curve {
    from: Pair,
    speed: Pair,
    to: Pair,
    start: f64,
}

impl Curve {
    /// Where it is and how fast it moves at `now`, held at the end once it is over
    fn at(&self, now: f64) -> (Pair, Pair) {
        let s = ((now - self.start) / DURATION).clamp(0.0, 1.0);
        let axis = |from: f64, speed: f64, to: f64| {
            let (s2, s3) = (s * s, s * s * s);
            let place = (2.0 * s3 - 3.0 * s2 + 1.0) * from
                + (s3 - 2.0 * s2 + s) * DURATION * speed
                + (3.0 * s2 - 2.0 * s3) * to;
            let rate = ((6.0 * s2 - 6.0 * s) * from
                + (3.0 * s2 - 4.0 * s + 1.0) * DURATION * speed
                + (6.0 * s - 6.0 * s2) * to)
                / DURATION;
            (place, rate)
        };
        let (x, vx) = axis(self.from.0, self.speed.0, self.to.0);
        let (y, vy) = axis(self.from.1, self.speed.1, self.to.1);
        ((x, y), (vx, vy))
    }

    fn done(&self, now: f64) -> bool {
        now - self.start >= DURATION
    }
}
// }}}

// Pan {{{
/// The curve under way, and where it last put the chart, so a move by anything else (a drag,
/// the wheel, a zoom) is seen and ends it
#[derive(Clone, Copy, Debug, Default)]
pub struct Pan {
    curve: Option<Curve>,
    placed: Option<Pair>,
}

impl Pan {
    /// Whether a curve is under way from where the chart is: nothing else has moved it since
    fn moving_from(&self, at: Pair) -> Option<Curve> {
        self.curve.filter(|_| self.placed == Some(at))
    }

    /// Where the next press aims from: the aim under way, or where the chart is
    pub fn aim(&self, at: Pair) -> Pair {
        self.moving_from(at).map_or(at, |c| c.to)
    }

    /// Eases from `at` to `to`, at the speed the curve under way has at `now`
    pub fn head(&mut self, now: f64, at: Pair, to: Pair) {
        let speed = self.moving_from(at).map_or((0.0, 0.0), |c| c.at(now).1);
        self.curve = Some(Curve {
            from: at,
            speed,
            to,
            start: now,
        });
        self.placed = Some(at);
    }

    /// Where the chart goes at `now`, if a curve is under way from `at`; `None` ends it
    pub fn step(&mut self, now: f64, at: Pair) -> Option<Pair> {
        let Some(curve) = self.moving_from(at) else {
            self.stop();
            return None;
        };
        if curve.done(now) {
            self.stop();
            return Some(curve.to);
        }
        Some(curve.at(now).0)
    }

    /// Where the chart was put, which may be short of the curve at an edge
    pub fn placed(&mut self, at: Pair) {
        self.placed = Some(at);
    }

    pub fn running(&self) -> bool {
        self.curve.is_some()
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn from_rest_it_eases_in_and_out_to_rest_on_the_aim() {
        let mut pan = Pan::default();
        pan.head(0.0, (0.0, 0.0), (100.0, 0.0));
        let curve = pan.curve.unwrap();
        let (start, end) = (curve.at(0.0), curve.at(DURATION));
        assert!(near(start.1.0, 0.0) && near(end.0.0, 100.0) && near(end.1.0, 0.0));
        // halfway in time is halfway there, and the fastest point
        let middle = curve.at(DURATION / 2.0);
        assert!(near(middle.0.0, 50.0));
        assert!(middle.1.0 > curve.at(DURATION / 4.0).1.0);
    }

    #[test]
    fn a_press_while_moving_keeps_the_speed_and_aims_further() {
        let mut pan = Pan::default();
        pan.head(0.0, (0.0, 0.0), (100.0, 0.0));
        let now = DURATION / 2.0;
        let at = pan.step(now, (0.0, 0.0)).unwrap();
        pan.placed(at);
        let speed = pan.curve.unwrap().at(now).1;
        assert_eq!(pan.aim(at), (100.0, 0.0));
        pan.head(now, at, (200.0, 0.0));
        let fresh = pan.curve.unwrap();
        assert!(near(fresh.at(now).1.0, speed.0) && speed.0 > 0.0);
        assert!(!fresh.done(now + DURATION - 1.0) && fresh.done(now + DURATION));
        assert!(near(fresh.at(now + DURATION).0.0, 200.0));
    }

    #[test]
    fn turning_back_fast_overshoots_and_returns() {
        let mut pan = Pan::default();
        pan.head(0.0, (0.0, 0.0), (100.0, 0.0));
        let now = DURATION / 2.0;
        let at = pan.step(now, (0.0, 0.0)).unwrap();
        pan.placed(at);
        pan.head(now, at, (0.0, 0.0));
        let curve = pan.curve.unwrap();
        let furthest = (0..=25)
            .map(|i| curve.at(now + DURATION * f64::from(i) / 25.0).0.0)
            .fold(f64::MIN, f64::max);
        assert!(furthest > at.0, "it carries on before turning back");
        assert!(near(curve.at(now + DURATION).0.0, 0.0));
    }

    #[test]
    fn anything_else_moving_the_chart_ends_the_curve() {
        let mut pan = Pan::default();
        pan.head(0.0, (0.0, 0.0), (100.0, 0.0));
        let at = pan.step(50.0, (0.0, 0.0)).unwrap();
        pan.placed(at);
        // dragged somewhere else
        assert_eq!(pan.step(60.0, (at.0 + 30.0, 0.0)), None);
        assert!(!pan.running());
        assert_eq!(pan.aim((5.0, 5.0)), (5.0, 5.0));
    }
}
// }}}
