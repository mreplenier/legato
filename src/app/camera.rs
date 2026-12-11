//! `_goTo` / `_stepCamera` (flow.js): the view travels to what it was asked
//! to frame rather than cutting to it. The point at the middle of the screen
//! moves in a straight line while the scale changes geometrically, over
//! MOTION.CAMERA_MS, easeInOut. The window's view is where the view *is*
//! during the travel, which is what hit testing needs; where it is going is
//! `target`.

use eframe::egui::{Pos2, Vec2};

use super::View;
use super::kit::{ease_in_out, still};

/// MOTION.CAMERA_MS.
const CAMERA_S: f64 = 0.42;

#[derive(Clone, Copy)]
pub struct Travel {
    from: View,
    pub target: View,
    /// Starts on the first frame that steps it.
    since: Option<f64>,
}

impl Travel {
    pub fn new(from: View, target: View) -> Travel {
        Travel { from, target, since: None }
    }

    /// `_stepCamera`: where the travel has got to, around the screen point
    /// `mid`, and whether it has further to go.
    pub fn step(&mut self, now: f64, mid: Pos2) -> (View, bool) {
        // Under reduced motion the view cuts to where it was going.
        if still() {
            return (self.target, false);
        }
        let since = *self.since.get_or_insert(now);
        let t = ((now - since) / CAMERA_S) as f32;
        if t >= 1.0 {
            return (self.target, false);
        }
        let e = ease_in_out(t.max(0.0));
        let under = |v: View| (mid.to_vec2() - v.offset) / v.zoom;
        let (a, b) = (under(self.from), under(self.target));
        let zoom = self.from.zoom * (self.target.zoom / self.from.zoom).powf(e);
        let at: Vec2 = a + (b - a) * e;
        (View { offset: mid.to_vec2() - at * zoom, zoom }, true)
    }
}
