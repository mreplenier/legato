//! The painted views of the top bar's island: « Compare »
//! (projectdiff.rs), « Durations » (timing.rs) and « Changes »
//! (changes.rs). Each paints every card of the flow and opens a list hung
//! from the island (`morphPop`, `openOnAnswer`); only one of them paints at
//! a time (`startCompare`, `showTimings`, `showChanges`).

use crate::i18n::tr;
use std::collections::HashMap;

use eframe::egui::{self, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::changes::Changes;
use super::kit::{self, Item};
use super::motion::{self, Look};
use super::projectdiff::ProjectDiff;
use super::theme::Palette;
use super::timing::Timing;
use crate::ui::Server;

/// `.diff-panel`: `min(46vw, 460px)`.
pub fn panel_width(full: f32) -> f32 {
    (full * 0.46).min(460.0)
}

/// What a click in a list asks of the flow.
pub enum Ask {
    /// Select this object and bring it to the middle (`onPick`).
    Pick(String),
    /// Light the longest chain, as a lineage (`onCritical`).
    Critical(Vec<String>),
    /// The object's history in its own panel (`onHistory`).
    History(String),
    /// A scenario in the seat, on its history or not.
    Scenario { id: String, history: bool },
    /// A scenario in the seat, on its comparison with `against`.
    ScenarioDiff { id: String, against: String },
}

/// A list hung from the island: the island growing into it and back, the
/// box that grows with what it holds, and its scroll.
#[derive(Default)]
pub struct Pop {
    pub open: bool,
    /// The island turning into the list (`true`) or back, since when.
    pop: Option<(bool, f64)>,
    /// What the content took last frame, scroll included.
    height: f32,
    /// `growPanel`: the box's height before a new answer, and since when.
    grow: Option<(f32, f64)>,
    shown_h: f32,
    pub scroll: f32,
}

impl Pop {
    pub fn set_open(&mut self, open: bool, now: f64) {
        if open != self.open {
            self.open = open;
            self.pop = Some((open, now));
            if open {
                self.scroll = 0.0;
            }
        }
    }

    /// Whether the island is drawn by the bar: not while it is this list,
    /// nor while it turns into it or back (`.pop-open`).
    /// At `now`: the bar draws the island before the list ends its fold
    /// (`PaletteState::island_hidden`).
    pub fn idle(&self, now: f64) -> bool {
        !self.open && self.pop.is_none_or(|(_, since)| ((now - since) as f32) >= kit::DUR_MORPH)
    }

    /// `growPanel`: the next contents' height travels from the box's.
    pub fn grow(&mut self, now: f64) {
        self.grow = Some((self.shown_h, now));
    }

    /// The island grown into the list, or folding back, with `content`
    /// painted inside at `(ui, panel, top)` — `top` already scrolled —
    /// answering where it ended. Answers whether a press landed outside.
    pub fn show(&mut self, ui: &mut Ui, p: &Palette, id: &str, island: Rect, items: &[Item], full: Rect, content: impl FnOnce(&mut Ui, Rect, f32) -> f32) -> bool {
        let now = ui.input(|i| i.time);
        let d = kit::DUR_MORPH;
        let t = self.pop.map_or(d, |(_, since)| (now - since) as f32);
        if t >= d {
            self.pop = None;
        } else {
            ui.ctx().request_repaint();
        }
        if !self.open && self.pop.is_none() {
            return false;
        }
        // `max-height: 66vh`, the height travelling after a new answer.
        let mut h = self.height.min(full.height() * 0.66);
        if let Some((from, since)) = self.grow {
            let g = ((now - since) as f32 / d).min(1.0);
            if g >= 1.0 {
                self.grow = None;
            } else {
                ui.ctx().request_repaint();
                h = kit::mix_f(from, h, kit::ease_morph(g));
            }
        }
        self.shown_h = h;
        let target = Rect::from_min_size(island.min, vec2(panel_width(full.width()), h));
        let (boxed, island_a, list_a) = match self.pop {
            Some((opening, _)) => motion::pop(opening, t, island, target),
            None => (target, 0.0, 1.0),
        };
        let mut bottom = 0.0;
        let shown = egui::Area::new(ui.scope_id().with(id)).order(egui::Order::Foreground).fixed_pos(boxed.min).show(ui.ctx(), |ui| {
            ui.allocate_rect(boxed, Sense::click());
            let painter = ui.painter().clone();
            kit::surface(&painter, boxed, kit::RADIUS_LG, p);
            painter.rect_stroke(boxed, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
            if island_a > 0.0 {
                let pic = motion::begin(ui, Look { opacity: island_a, clip: Some(boxed), blur: motion::pop_blur(matches!(self.pop, Some((false, _))), true, island_a), ..motion::STILL });
                kit::island(ui, p, island.min, items);
                motion::end(ui, pic);
            }
            let pic = motion::begin(ui, Look { opacity: list_a, clip: Some(boxed.shrink(1.0)), blur: motion::pop_blur(matches!(self.pop, Some((false, _))), false, list_a), ..motion::STILL });
            bottom = content(ui, target, target.top() + 1.0 + 8.0 - self.scroll);
            motion::end(ui, pic);
        });
        // The box is sized on what the content took last frame: one more
        // frame when that changed.
        let height = bottom + 8.0 + 1.0 + self.scroll - target.top();
        if (height - self.height).abs() > 0.1 {
            ui.ctx().request_repaint();
        }
        self.height = height;
        if ui.rect_contains_pointer(target) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (self.height - h).max(0.0));
        ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|o| !shown.response.rect.contains(o) && !island.contains(o)))
    }
}

/// The three lists and what they paint.
#[derive(Default)]
pub struct Views {
    pub diff: ProjectDiff,
    pub timing: Timing,
    pub changes: Changes,
    /// « Compare this project with », in the island's place, and the instances in it.
    menu: Option<Vec<String>>,
}

impl Views {
    /// A press on the island's button `k` (0: Compare, 1: Durations,
    /// 2: Changements): `openCompareMenu` / `showTimings` / `showChanges`
    /// with `toggle`. The button toggles the list, not the painting; another
    /// view's painting is cleared first. Answers a toast.
    pub fn press(&mut self, k: usize, server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Option<String> {
        let now = ctx.input(|i| i.time);
        match k {
            0 if self.diff.pop.open => self.diff.pop.set_open(false, now),
            0 if self.diff.on() => self.diff.pop.set_open(true, now),
            // The button asks which instance first, and only then has an
            // answer to open on.
            0 => {
                let others = server.comparable(instance);
                if others.is_empty() {
                    return Some(tr("No other instance configured with a usable key.", "Aucune autre instance configurée avec une clé utilisable.").into());
                }
                self.menu = Some(others);
            }
            1 if self.timing.pop.open => self.timing.pop.set_open(false, now),
            1 if self.timing.on() => self.timing.pop.set_open(true, now),
            1 => {
                self.diff.clear(now);
                self.changes.clear(now);
                self.timing.load(server, ctx, instance, project);
            }
            2 if self.changes.pop.open => self.changes.pop.set_open(false, now),
            2 if self.changes.on() => self.changes.pop.set_open(true, now),
            2 => {
                self.diff.clear(now);
                self.timing.clear(now);
                self.changes.load(server, ctx, instance, project);
            }
            _ => {}
        }
        None
    }

    /// `startCompare`: the painted channel handed to a comparison.
    pub fn compare(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, against: &str) {
        let now = ctx.input(|i| i.time);
        self.menu = None;
        self.timing.clear(now);
        self.changes.clear(now);
        self.diff.load(server, ctx, instance, project, against);
    }

    /// Whether view `k`'s list is open: the palette shows a view rather
    /// than toggling it (`showTimings()` without `toggle`).
    pub fn is_open(&self, k: usize) -> bool {
        match k {
            0 => self.diff.pop.open,
            1 => self.timing.pop.open,
            _ => self.changes.pop.open,
        }
    }

    pub fn island_shown(&self, now: f64) -> bool {
        self.menu.is_none() && self.diff.pop.idle(now) && self.timing.pop.idle(now) && self.changes.pop.idle(now)
    }

    /// The room the island takes in the row: the list's width while open.
    pub fn slot(&self, island_w: f32, full_w: f32) -> f32 {
        if self.diff.pop.open || self.timing.pop.open || self.changes.pop.open { panel_width(full_w) } else { island_w }
    }

    /// The island's button dimmed while its read is out (`aria-busy`).
    pub fn busy(&self) -> Option<usize> {
        if self.diff.busy() {
            Some(0)
        } else if self.timing.busy() {
            Some(1)
        } else if self.changes.busy() {
            Some(2)
        } else {
            None
        }
    }

    /// The lists, under the island at `island`, and the menu of instances;
    /// an instance picked there is answered.
    pub fn ui(&mut self, ui: &mut Ui, p: &Palette, island: Rect, items: &[Item], full: Rect) -> (Option<Ask>, Option<String>) {
        let mut picked = None;
        if let Some(others) = &self.menu {
            let mut entries = vec![kit::Entry::Head(tr("Compare this project with", "Comparer ce projet à").into())];
            entries.extend(others.iter().map(kit::Entry::item));
            match kit::menu_from(ui, p, ui.make_persistent_id("diff-menu"), island, &entries) {
                Some(Some(i)) => picked = Some(others[i - 1].clone()),
                Some(None) => self.menu = None,
                None => {}
            }
        }
        let a = self.diff.ui(ui, p, island, items, full);
        let b = self.timing.ui(ui, p, island, items, full);
        let c = self.changes.ui(ui, p, island, items, full);
        (a.or(b).or(c), picked)
    }

    /// Escape: the menu, a list open, then the painting (`closers`).
    pub fn escape(&mut self, now: f64) -> bool {
        if self.menu.take().is_some() {
        } else if self.diff.pop.open {
            self.diff.pop.set_open(false, now);
        } else if self.changes.pop.open {
            self.changes.pop.set_open(false, now);
        } else if self.timing.pop.open {
            self.timing.pop.set_open(false, now);
        } else if self.diff.on() {
            self.diff.clear(now);
        } else if self.changes.on() {
            self.changes.clear(now);
        } else if self.timing.on() {
            self.timing.clear(now);
        } else {
            return false;
        }
        true
    }

    /// `heatLevels`: ref → 0..1 against the slowest object.
    pub fn heat(&self) -> Option<&HashMap<String, f32>> {
        self.timing.heat()
    }

    /// `diffStates` or `changeStates`: ref → only here or created
    /// (`true`), or changed.
    pub fn diff(&self) -> Option<&HashMap<String, bool>> {
        self.diff.states().or(self.changes.states())
    }

    /// `paintedView`: the dock's pill, named by its list's title.
    pub fn pill(&self) -> Option<String> {
        if self.diff.on() {
            Some(self.diff.title())
        } else if self.timing.on() {
            Some(self.timing.title())
        } else if self.changes.on() {
            Some(self.changes.title())
        } else {
            None
        }
    }

    /// The pill's ×.
    pub fn clear(&mut self, now: f64) {
        self.diff.clear(now);
        self.timing.clear(now);
        self.changes.clear(now);
    }

    /// `renderLegend` for the painted view: the ramp, or the marks present.
    pub fn legend(&self, p: &Palette) -> Option<Vec<Key>> {
        if self.timing.on() {
            return Some(vec![Key::Word(tr("fast", "rapide")), Key::Ramp, Key::Word(tr("slow", "lent")), Key::Dot(tr("longest path", "chemin le plus long"), p.accent)]);
        }
        // What only the other instance has is in the key though no card
        // carries it: the list holds more than the picture.
        if let Some(states) = self.diff.states() {
            let mut keys = vec![];
            if states.values().any(|&h| h) {
                keys.push(Key::Dot(tr("Only here", "Seulement ici"), p.ok));
            }
            if states.values().any(|&h| !h) {
                keys.push(Key::Dot(tr("Different", "Différent"), p.warn));
            }
            keys.push(Key::Ring(tr("Only there", "Seulement là-bas"), p.text_faint));
            return Some(keys);
        }
        let states = self.changes.states()?;
        let mut keys = vec![];
        if states.values().any(|&c| c) {
            keys.push(Key::Dot(tr("Created", "Créé"), p.ok));
        }
        if states.values().any(|&c| !c) {
            keys.push(Key::Dot(tr("Changed", "Modifié"), p.warn));
        }
        Some(keys)
    }
}

/// A `.legend-item`.
pub enum Key {
    Word(&'static str),
    /// `[data-hollow]`: a ring.
    Ring(&'static str, Color32),
    /// `.legend-ramp`: 78 × 6, green through amber to red.
    Ramp,
    Dot(&'static str, Color32),
}

/// `heatColour`: the theme's green, amber, red, by `t`.
pub fn heat_colour(p: &Palette, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { mix_rgb(p.ok, p.warn, t * 2.0) } else { mix_rgb(p.warn, p.danger, (t - 0.5) * 2.0) }
}

/// `mixHex`: channel by channel, rounded.
fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// `linear-gradient(90deg, var(--ok), var(--warn) 55%, var(--danger))` in
/// `r`, as a mesh of two bands.
pub fn ramp(painter: &egui::Painter, p: &Palette, r: Rect, opacity: f32) {
    let mid = r.left() + r.width() * 0.55;
    let mut mesh = egui::Mesh::default();
    for (x0, x1, c0, c1) in [(r.left(), mid, p.ok, p.warn), (mid, r.right(), p.warn, p.danger)] {
        let base = mesh.vertices.len() as u32;
        let (c0, c1) = (c0.gamma_multiply(opacity), c1.gamma_multiply(opacity));
        mesh.colored_vertex(pos2(x0, r.top()), c0);
        mesh.colored_vertex(pos2(x1, r.top()), c1);
        mesh.colored_vertex(pos2(x1, r.bottom()), c1);
        mesh.colored_vertex(pos2(x0, r.bottom()), c0);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    painter.add(mesh);
}
