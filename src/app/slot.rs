//! slot.js: widths pulled by hand from a panel's left edge. The seat's, for
//! the panels there that carry code — the recipe editor, a dataset's
//! settings, the variables, a scenario showing code — one width for them
//! all, as the page keeps it in `--slot-w`: whoever widens the editor wants
//! the settings wide too. And the reference recipe's, laid beside the seat
//! (`--ref-w`): it holds one recipe to read, and the two would not both fit
//! at the editor's. Remembered under the page's keys; a double click on the
//! edge gives the panel its own width back.

use crate::i18n::tr;
use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui::{self, Rect};

use super::theme::Palette;
use crate::ui::Server;

/// What is left to the flow, and the panels' `max-width: calc(100vw - 360px)`.
const KEEP: f32 = 360.0;

/// One width, and the floor under which it is not taken.
pub struct Width {
    key: &'static str,
    min: f32,
    /// In points, as `f32` bits; 0 for none.
    pulled: AtomicU32,
}

/// The seat's floor is the content's: below it the line numbers and the
/// code no longer sit side by side.
pub static SEAT: Width = Width { key: "legato.slot", min: 360.0, pulled: AtomicU32::new(0) };
/// Under 280 a line of SQL is not readable.
pub static REFERENCE: Width = Width { key: "legato.ref", min: 280.0, pulled: AtomicU32::new(0) };

/// `stored`: what the prefs hold, when it is a width at all.
pub fn load(server: &Server) {
    let prefs = server.prefs.snapshot();
    for w in [&SEAT, &REFERENCE] {
        let v = prefs.get(w.key).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite() && *v >= w.min);
        w.pulled.store(v.map_or(0, f32::to_bits), Ordering::Relaxed);
    }
}

/// The seat's `var(--slot-w, default)`. The panel bounds it by its
/// `max-width`, as the page leaves it to the stylesheet.
pub fn width(default: f32) -> f32 {
    SEAT.get(default)
}

/// The seat's grip, on `panel` 10 px from the window's right: pulled no
/// wider than leaves the flow 360.
pub fn grip(ui: &mut egui::Ui, p: &Palette, server: &Server, panel: Rect, full: Rect) {
    SEAT.pull(ui, p, server, panel, full.width() - KEEP);
}

/// The reference's grip: its right edge is where the seat ends, and the
/// flow keeps 360 left of it.
pub fn reference_grip(ui: &mut egui::Ui, p: &Palette, server: &Server, panel: Rect, full: Rect) {
    REFERENCE.pull(ui, p, server, panel, panel.right() - full.left() - KEEP);
}

impl Width {
    /// `var(--…-w, default)`: the width pulled, or the panel's own.
    pub fn get(&self, default: f32) -> f32 {
        let pulled = f32::from_bits(self.pulled.load(Ordering::Relaxed));
        if pulled > 0.0 { pulled } else { default }
    }

    /// `.slot-grip` on `panel`'s left edge, inside its border: the run
    /// sheet's pill (`.run-grip-v`) over 10 px of hold. Pulled, the panel
    /// follows the pointer from its right edge, between its floor and `max`,
    /// and is remembered when let go.
    fn pull(&self, ui: &mut egui::Ui, p: &Palette, server: &Server, panel: Rect, max: f32) {
        let resp = super::run::grip(ui, p, panel.shrink(1.0), true, ui.make_persistent_id(self.key));
        let resp = resp.on_hover_text(tr("Drag to widen · double-click to go back to the default", "Tirer pour élargir · double-clic pour revenir au défaut"));
        if resp.double_clicked() {
            self.pulled.store(0, Ordering::Relaxed);
            let _ = server.prefs.set(self.key, None);
        } else if resp.dragged()
            && let Some(at) = resp.interact_pointer_pos()
        {
            let want = panel.right() - at.x;
            self.pulled.store(want.min(max).max(self.min).round().to_bits(), Ordering::Relaxed);
        }
        let pulled = f32::from_bits(self.pulled.load(Ordering::Relaxed));
        if resp.drag_stopped() && pulled > 0.0 {
            let _ = server.prefs.set(self.key, Some(format!("{pulled}")));
        }
    }
}
