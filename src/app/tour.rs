//! The guided tour (tour.js): a card that walks someone new through the
//! window, one step at a time, on a project of their own.
//!
//! Each step points at the real thing — a card of the flow, a button, a
//! panel — and most wait for the gesture itself; the step moves on when the
//! window sees it done, however it was done. The steps come from the server
//! (`Server::tour`), which picks the examples on the project; here is only
//! where the card goes and when it moves on. The window tells the tour what
//! it is showing each frame (`Scene`), by the page's selectors.

use crate::i18n::tr;
use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::Task;
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::ui::Server;
use crate::ui::tour::{TourResponse, TourStep};

/// The landing page's invitation reads it: absent until the tour has been
/// started or declined once.
pub const PREF: &str = "legato.tour";

/// Between the card and what it points at, and the window's edge.
const GAP: f32 = 12.0;
const EDGE: f32 = 12.0;
/// How long the card says "done" before moving on.
const DONE: f64 = 0.75;
/// The dock along the bottom, which a card about the flow keeps clear of.
const DOCK: f32 = 48.0;
/// `.tour`: `min(330px, 100vw - 24px)`, its padding 12 14 12 16.
const WIDTH: f32 = 330.0;
/// `.tour-body`'s `line-height: 1.55` at `--fs-sm`.
const BODY_LINE: f32 = 13.0 * 1.55;

/// What the window shows this frame, as the tour reads it off the page.
pub struct Scene<'a> {
    pub home: bool,
    /// The flow on screen, once it is in: its instance and project.
    pub flow: Option<(&'a str, &'a str)>,
    /// What can be pointed at, under its selector.
    pub spots: Vec<(&'static str, Rect)>,
    /// The panels up (`#columns`, `#editor`, `#palette`).
    pub shown: Vec<&'static str>,
    /// What happened this frame (`signal`).
    pub signals: Vec<&'static str>,
    /// The step's object on screen, when it points at one.
    pub node: Option<Rect>,
    /// Where a card about the flow may go.
    pub area: Rect,
    pub full: Rect,
}

/// What the tour asks of the window after a frame.
#[derive(Default)]
pub struct Out {
    pub end: bool,
    pub toast: Option<String>,
}

pub struct Tour {
    /// The read out, and the step to land on once it is in.
    read: Option<(Task<Result<TourResponse, String>>, Option<String>)>,
    project: Option<(String, String)>,
    steps: Vec<TourStep>,
    i: usize,
    /// The step to go back to once a project is open again, after the
    /// landing page interrupted the tour.
    resume: Option<String>,
    /// The gesture seen, since when.
    done: Option<f64>,
    /// When the step came on screen: the glide and the ring's pulse.
    since: f64,
    /// Where the card and the ring were when it did, to glide from.
    from: Option<(Pos2, Option<Rect>)>,
    /// As drawn last frame; none before the first.
    last: Option<(Pos2, Option<Rect>)>,
    /// When the card first appeared (`fade-in`).
    appeared: Option<f64>,
    /// The step's object to be framed, once.
    frame: bool,
}

impl Tour {
    /// `startTour`: on the project on screen, or at its first step from the
    /// landing page.
    pub fn start(server: &Server, ctx: &egui::Context, flow: Option<(&str, &str)>) -> Tour {
        if server.prefs.snapshot().get(PREF).is_none_or(|v| v != "done") {
            let _ = server.prefs.set(PREF, Some("seen".into()));
        }
        let mut t = Tour { read: None, project: None, steps: vec![], i: 0, resume: None, done: None, since: 0.0, from: None, last: None, appeared: None, frame: false };
        t.load(server, ctx, flow, None);
        t
    }

    fn load(&mut self, server: &Server, ctx: &egui::Context, flow: Option<(&str, &str)>, at: Option<String>) {
        let (s, i, p) = (server.clone(), flow.map_or("", |f| f.0).to_string(), flow.map_or("", |f| f.1).to_string());
        self.project = flow.map(|(i, p)| (i.to_string(), p.to_string()));
        self.read = Some((Task::spawn(ctx, async move { s.tour(&i, &p).await.map_err(|(_, e)| e.error) }), at));
    }

    fn step(&self) -> Option<&TourStep> {
        self.steps.get(self.i)
    }

    /// The step's object, for the window to say where it is (`nodeOf`).
    pub fn wants(&self) -> Option<(&str, bool)> {
        self.step().filter(|s| points_at_node(s)).map(|s| (s.node.as_str(), s.on_selection))
    }

    /// Whether the step's object is to be framed now (`frame`), once a step.
    pub fn take_frame(&mut self) -> bool {
        std::mem::take(&mut self.frame)
    }

    fn show(&mut self, shown: &[&str], now: f64) {
        // The way back from a panel that is not open is no step at all.
        while self.i + 1 < self.steps.len() && self.steps[self.i].r#await.strip_prefix("hidden:").is_some_and(|sel| !shown.contains(&sel)) {
            self.i += 1;
        }
        self.done = None;
        self.since = now;
        self.from = self.last;
        self.frame = true;
    }

    /// `advance`: the next step, or the end — the tour finished.
    fn advance(&mut self, server: &Server, shown: &[&str], now: f64) -> bool {
        if self.i + 1 >= self.steps.len() {
            let _ = server.prefs.set(PREF, Some("done".into()));
            return true;
        }
        self.i += 1;
        self.show(shown, now);
        false
    }

    pub fn ui(&mut self, ui: &mut Ui, server: &Server, p: &Palette, scene: &Scene) -> Out {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        let mut out = Out::default();
        if let Some(got) = self.read.as_mut().and_then(|r| r.0.ready()).map(|g| std::mem::replace(g, Err(String::new()))) {
            let at = self.read.take().and_then(|r| r.1);
            match got {
                Ok(r) if r.steps.is_empty() => return Out { end: true, toast: None },
                Ok(r) => {
                    self.i = at.as_deref().and_then(|a| r.steps.iter().position(|s| s.id == a)).unwrap_or(0);
                    self.resume = if self.project.is_none() { at } else { None };
                    self.steps = r.steps;
                    self.show(&scene.shown, now);
                }
                Err(e) => return Out { end: true, toast: Some(e) },
            }
        }
        if self.read.is_none() && !self.steps.is_empty() {
            let id = self.steps[self.i].id;
            match scene.flow {
                // The landing page between two steps: the tour waits there
                // for a project, and picks up where it was once one is open.
                _ if scene.home && id != "open" && self.project.is_some() => {
                    self.resume = Some(id.to_string());
                    let resume = self.resume.clone();
                    self.load(server, &ctx, None, resume);
                }
                Some((inst, proj)) if id == "open" || self.project.as_ref().is_none_or(|(i, p)| i != inst || p != proj) => {
                    let at = self.resume.clone().or(Some(id.to_string()));
                    self.load(server, &ctx, Some((inst, proj)), at);
                }
                _ => {}
            }
        }
        let Some(s) = self.step() else { return out };
        // `check` and `signal`: the gesture seen, however it was made.
        if self.read.is_none() && self.done.is_none() && s.missing.is_empty() {
            let seen = match s.r#await.split_once(':') {
                Some(("shown", sel)) => scene.shown.contains(&sel),
                Some(("hidden", sel)) => !scene.shown.contains(&sel),
                _ => !s.r#await.is_empty() && scene.signals.contains(&s.r#await),
            };
            if seen {
                self.done = Some(now);
            }
        }
        if self.done.is_some_and(|d| now - d >= DONE) && self.advance(server, &scene.shown, now) {
            out.end = true;
            return out;
        }
        if self.done.is_some() {
            ctx.request_repaint();
        }
        if self.card(ui, server, p, scene, now) {
            out.end = true;
        }
        out
    }

    /// The ring on the target and the card beside it; answers the tour put
    /// away (×, or the last step's Finish).
    fn card(&mut self, ui: &mut Ui, server: &Server, p: &Palette, scene: &Scene, now: f64) -> bool {
        let steps = std::mem::take(&mut self.steps);
        let (close, next) = self.draw(ui, p, scene, now, &steps);
        self.steps = steps;
        close || (next && self.advance(server, &scene.shown, now))
    }

    /// Answers × and Next / Skip pressed.
    fn draw(&mut self, ui: &mut Ui, p: &Palette, scene: &Scene, now: f64, steps: &[TourStep]) -> (bool, bool) {
        let Some(s) = steps.get(self.i) else { return (false, false) };
        let painter = ui.painter().clone();
        let full = scene.full;
        let w = WIDTH.min(full.width() - 24.0);
        let inner_w = w - 2.0 - 16.0 - 14.0;
        let counted: Vec<&TourStep> = steps.iter().filter(|x| x.id != "open").collect();
        let at = counted.iter().position(|x| std::ptr::eq(*x, s));
        let waits = !s.r#await.is_empty() && s.missing.is_empty();
        let last = self.i + 1 == steps.len();

        // The card's contents, laid out before it is placed: its height is
        // what `beside` needs.
        let title = super::scenarios::layout(&painter, inner_w, &[(s.title.to_string(), sans(14.0, 600), p.text)], 14.0 * 1.45);
        let body = flow_text(&painter, p, &s.body, inner_w);
        let missing = (!s.missing.is_empty()).then(|| super::scenarios::layout(&painter, inner_w - 22.0, &[(s.missing.clone(), sans(12.0, 400), p.text_dim)], 12.0 * 1.5));
        let mut h = 1.0 + 12.0 + 24.0 + 10.0 + title.size().y + 5.0 + body.height;
        if let Some(m) = &missing {
            h += 10.0 + 1.0 + 7.0 + 11.0 * 1.5 + 3.0 + m.size().y + 7.0 + 1.0;
        }
        // A foot with no button is as tall as its line.
        let skip = waits && s.id != "open" && self.done.is_none();
        let foot_h = if !waits || skip { 27.0 } else { 12.0 * 1.45 };
        h += 12.0 + foot_h + 12.0 + 1.0;

        // `target` and `area`.
        let node_step = points_at_node(s);
        let target = if node_step {
            scene.node.filter(|_| !scene.home)
        } else if s.target.is_empty() {
            None
        } else {
            let sels: Vec<&str> = s.target.split(", ").collect();
            scene.spots.iter().filter(|(k, _)| sels.contains(k)).map(|(_, r)| *r).reduce(|a, b| a.union(b)).filter(|r| r.intersects(full))
        };
        let area = if node_step || s.target.is_empty() {
            let a = scene.area;
            Rect::from_min_max(pos2(a.left() + EDGE, a.top() + EDGE), pos2(a.right() - EDGE, a.bottom() - DOCK))
        } else {
            full.shrink(EDGE)
        };
        let ring = target.map(|t| {
            // A card of the flow at a small zoom is a few pixels: the ring
            // keeps a size that can be seen.
            let size = vec2((t.width() + 10.0).max(26.0), (t.height() + 10.0).max(26.0));
            Rect::from_center_size(t.center(), size)
        });
        let mut pos = match target {
            Some(t) => beside(t, area, vec2(w, h), full.height(), node_step),
            None => bottom(area, vec2(w, h)),
        };
        pos = pos.round();

        // Between two steps both glide from where they were; the rest of the
        // time they follow at once.
        // No glide under reduced motion (`.tour { transition: none }`).
        let g = if kit::still() { 1.0 } else { ((now - self.since) as f32 / kit::DUR_MORPH).min(1.0) };
        let glide = kit::ease_morph(g);
        if g < 1.0 {
            ui.ctx().request_repaint();
        }
        let (card_at, ring_at) = match self.from {
            Some((fp, fr)) if g < 1.0 => (fp + (pos - fp) * glide, match (fr, ring) {
                (Some(a), Some(b)) => Some(Rect::from_min_max(a.min + (b.min - a.min) * glide, a.max + (b.max - a.max) * glide)),
                (_, b) => b,
            }),
            _ => (pos, ring),
        };
        self.last = Some((pos, ring));
        let appeared = *self.appeared.get_or_insert(now);
        let alpha = ((now - appeared) as f32 / kit::DUR).min(1.0);
        if alpha < 1.0 {
            ui.ctx().request_repaint();
        }

        // `.tour-ring`: 2 px of the accent, 6 of its wash, outside the box;
        // its halo beats three times as the step opens.
        if let Some(r) = ring_at {
            let rp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("tour-ring")));
            rp.rect_stroke(r.expand(4.0), kit::RADIUS_LG + 4.0, Stroke::new(4.0, p.accent_soft.gamma_multiply(alpha)), egui::StrokeKind::Middle);
            rp.rect_stroke(r.expand(1.0), kit::RADIUS_LG + 1.0, Stroke::new(2.0, p.accent.gamma_multiply(alpha)), egui::StrokeKind::Middle);
            let beat = (now - self.since) as f32;
            if beat < 1.4 * 3.0 && !kit::still() {
                let k = kit::ease((beat % 1.4) / 1.4);
                let halo = Rect::from_center_size(r.center(), r.size() * (1.0 + 0.12 * k));
                rp.rect_stroke(halo.expand(1.0), (kit::RADIUS_LG + 1.0) * (1.0 + 0.12 * k), Stroke::new(2.0, p.accent.gamma_multiply(0.7 * (1.0 - k) * alpha)), egui::StrokeKind::Middle);
                ui.ctx().request_repaint();
            }
        }

        let mut close = false;
        let mut next = false;
        let card = Rect::from_min_size(card_at, vec2(w, h));
        egui::Area::new(egui::Id::unique("tour")).order(egui::Order::Tooltip).fixed_pos(card.min).show(ui.ctx(), |ui| {
            ui.set_opacity(alpha);
            ui.allocate_rect(card, Sense::click());
            let painter = ui.painter().clone();
            kit::lift_lg(&painter, p, card);
            painter.rect(card, kit::RADIUS_LG, p.bg_elevated, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
            let x = card.left() + 1.0 + 16.0;
            let right = card.right() - 1.0 - 14.0;
            let mut y = card.top() + 1.0 + 12.0;

            // `.tour-head`: the count, the bar, the ×.
            let mid = y + 12.0;
            let count = match at {
                Some(k) => tr(format!("{} of {}", k + 1, counted.len()), format!("{} sur {}", k + 1, counted.len())),
                None => tr("To begin", "Pour commencer").into(),
            };
            // `font-variant-numeric: tabular-nums`: every digit as wide as 0.
            let font = sans(11.0, 400);
            let zero = painter.layout_no_wrap("0".into(), font.clone(), p.text_faint).size().x;
            let mut cw = 0.0;
            for ch in count.chars() {
                let g = painter.layout_no_wrap(ch.to_string(), font.clone(), p.text_faint);
                let gw = if ch.is_ascii_digit() { zero } else { g.size().x };
                painter.galley(pos2(x + cw + (gw - g.size().x) / 2.0, mid - g.size().y / 2.0), g, p.text_faint);
                cw += gw;
            }
            // A hidden bar takes no room (`[hidden]` wins): the × follows the
            // count.
            let quit_x = if at.is_some() { right + 6.0 - 24.0 } else { x + cw + 10.0 };
            let quit = Rect::from_min_size(pos2(quit_x, y), vec2(24.0, 24.0));
            if let Some(now_at) = at {
                let (bx0, bx1) = (x + cw + 10.0, quit.left() - 10.0);
                let n = counted.len() as f32;
                let seg = ((bx1 - bx0) - 3.0 * (n - 1.0)) / n;
                for (k, step) in counted.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(bx0 + k as f32 * (seg + 3.0), mid - 1.5), vec2(seg, 3.0));
                    let ink = if k == now_at { p.accent } else if k < now_at { kit::mix(p.bg_active, p.accent, 0.55) } else { p.bg_active };
                    if step.missing.is_empty() {
                        painter.rect_filled(r, 2.0, ink);
                    } else {
                        painter.rect_stroke(r, 2.0, Stroke::new(1.0, if k == now_at { p.accent } else { p.border_strong }), egui::StrokeKind::Inside);
                    }
                }
            }
            let qr = ui.interact(quit, ui.scope_id().with("tour-quit"), Sense::click());
            let qh = kit::hover(ui, &qr);
            painter.rect_filled(quit, kit::RADIUS_SM, p.bg_hover.gamma_multiply(qh));
            let ink = kit::mix(p.text_dim, p.text, qh);
            let c = quit.center();
            for (a, b) in [(vec2(-3.0, -3.0), vec2(3.0, 3.0)), (vec2(3.0, -3.0), vec2(-3.0, 3.0))] {
                painter.line_segment([c + a, c + b], Stroke::new(1.4, ink));
            }
            if qr.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            close |= qr.clicked();
            y += 24.0 + 10.0;

            // `.tour-title`, `.tour-body`.
            let th = title.size().y;
            painter.galley(pos2(x, y), title, p.text);
            y += th + 5.0;
            body.paint(&painter, p, pos2(x, y));
            y += body.height;

            // `.tour-missing`: dashed, its label above what is missing.
            if let Some(m) = missing {
                y += 10.0;
                let mh = 1.0 + 7.0 + 11.0 * 1.5 + 3.0 + m.size().y + 7.0 + 1.0;
                let r = Rect::from_min_size(pos2(x, y), vec2(inner_w, mh));
                dashed(&painter, r, kit::RADIUS_SM, p.border_strong);
                let job = egui::text::LayoutJob::single_section(tr("NOT ON THIS PROJECT", "PAS SUR CE PROJET").into(), egui::TextFormat { font_id: sans(11.0, 500), color: p.text_faint, extra_letter_spacing: 0.04 * 11.0, ..Default::default() });
                let lg = painter.layout_job(job);
                painter.galley(pos2(x + 11.0, y + 8.0 + (11.0 * 1.5 - lg.size().y) / 2.0), lg, p.text_faint);
                painter.galley(pos2(x + 11.0, y + 8.0 + 11.0 * 1.5 + 3.0), m, p.text_dim);
                y += mh;
            }

            // `.tour-foot`: what the step waits for, Skip, Next.
            y += 12.0;
            let foot = Rect::from_min_max(pos2(x, y), pos2(right, y + foot_h));
            let mut bx = foot.right();
            if !waits {
                let label = if last { tr("Finish", "Terminer") } else { tr("Next", "Suivant") };
                let bw = 1.0 + 9.0 + painter.layout_no_wrap(label.into(), sans(13.0, 500), p.text).size().x + 9.0 + 1.0;
                let b = Rect::from_min_size(pos2(bx - bw, foot.top()), vec2(bw, 27.0));
                let r = ui.interact(b, ui.scope_id().with("tour-next"), Sense::click());
                let hh = kit::hover(ui, &r);
                painter.rect_filled(b, kit::RADIUS_SM, kit::mix(p.accent, kit::accent_hover(p), hh));
                painter.text(b.center(), Align2::CENTER_CENTER, label, sans(13.0, 500), Color32::WHITE);
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                next |= r.clicked();
                bx = b.left() - 6.0;
            }
            // Choosing a project is the one gesture there is no tour without.
            if skip {
                let bw = 1.0 + 9.0 + painter.layout_no_wrap(tr("Skip", "Passer").into(), sans(13.0, 450), p.text).size().x + 9.0 + 1.0;
                let b = Rect::from_min_size(pos2(bx - bw, foot.top()), vec2(bw, 27.0));
                let r = ui.interact(b, ui.scope_id().with("tour-skip"), Sense::click());
                let hh = kit::hover(ui, &r);
                painter.rect_filled(b, kit::RADIUS_SM, if r.is_pointer_button_down_on() { p.bg_active } else { p.bg_hover.gamma_multiply(hh) });
                painter.text(b.center(), Align2::CENTER_CENTER, tr("Skip", "Passer"), sans(13.0, 450), kit::mix(p.text_dim, p.text, hh));
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                next |= r.clicked();
            }
            let ok = kit::fade(ui, ui.scope_id().with("tour-ok"), self.done.is_some());
            let wait = if self.done.is_some() { tr("That's it.", "C'est ça.") } else if waits { tr("Your turn.", "À vous.") } else { "" };
            painter.text(pos2(x, foot.center().y), Align2::LEFT_CENTER, wait, sans(12.0, 400), kit::mix(p.text_faint, p.ok, ok));
        });
        (close, next)
    }
}

fn points_at_node(s: &TourStep) -> bool {
    !s.node.is_empty() || s.on_selection
}

/// `beside`: a side of the target the card fits on whole — above or below
/// first for a card of the flow, below for what lines the top of the
/// window, above for what lines its bottom, beside the panels.
fn beside(t: Rect, a: Rect, size: egui::Vec2, window_h: f32, node: bool) -> Pos2 {
    let (w, h) = (size.x, size.y);
    let cy = (t.center().y - h / 2.0).clamp(a.top(), (a.bottom() - h).max(a.top()));
    let cx = (t.center().x - w / 2.0).clamp(a.left(), (a.right() - w).max(a.left()));
    let right = (pos2(t.right() + GAP, cy), t.right() + GAP + w <= a.right());
    let left = (pos2(t.left() - GAP - w, cy), t.left() - GAP - w >= a.left());
    let below = (pos2(cx, t.bottom() + GAP), t.bottom() + GAP + h <= a.bottom());
    let above = (pos2(cx, t.top() - GAP - h), t.top() - GAP - h >= a.top());
    let order = if t.bottom() < window_h * 0.3 {
        [below, right, left, above]
    } else if t.top() > window_h * 0.75 {
        [above, right, left, below]
    } else if node {
        [below, above, right, left]
    } else {
        [right, left, below, above]
    };
    order.iter().find(|s| s.1).map_or_else(|| bottom(a, size), |s| s.0)
}

/// `bottom`: centred, at the bottom of where the card may go.
fn bottom(a: Rect, size: egui::Vec2) -> Pos2 {
    pos2((a.left() + a.right() - size.x) / 2.0, a.bottom() - size.y)
}

/// A rounded rectangle's border in 3 px dashes, as a browser draws 1px
/// dashed.
fn dashed(painter: &egui::Painter, r: Rect, radius: f32, color: Color32) {
    let r = r.shrink(0.5);
    let mut pts = vec![];
    let corners = [(r.right_top(), -90.0f32), (r.right_bottom(), 0.0), (r.left_bottom(), 90.0), (r.left_top(), 180.0)];
    for (k, (c, start)) in corners.iter().enumerate() {
        let sx = if k == 0 || k == 1 { -radius } else { radius };
        let sy = if k == 0 || k == 3 { radius } else { -radius };
        let centre = *c + vec2(sx, sy);
        for i in 0..=6 {
            let a = (start + 15.0 * i as f32).to_radians();
            pts.push(centre + vec2(a.cos(), a.sin()) * radius);
        }
    }
    pts.push(pts[0]);
    painter.extend(Shape::dashed_line(&pts, Stroke::new(1.0, color), 3.0, 3.0));
}

/// A run of the body: a word, a key chord, or a piece of a name.
enum Piece {
    Text(Arc<egui::Galley>),
    Keys(Vec<(String, f32)>),
}

/// The body as `marks` renders it — [Ctrl+K] a chord of keys, {NAME} an
/// object in mono, breakable after its separators — wrapped at `w`.
struct FlowText {
    pieces: Vec<(Pos2, Piece)>,
    height: f32,
}

impl FlowText {
    fn paint(&self, painter: &egui::Painter, p: &Palette, at: Pos2) {
        for (o, piece) in &self.pieces {
            let o = at + o.to_vec2();
            match piece {
                Piece::Text(g) => {
                    painter.galley(pos2(o.x, o.y + (BODY_LINE - g.size().y) / 2.0), g.clone(), p.text_dim);
                }
                // `.tour-keys kbd`: bordered, on --bg-panel, 1 px high.
                Piece::Keys(keys) => {
                    let mut x = o.x;
                    for (k, kw) in keys {
                        let r = Rect::from_min_size(pos2(x, o.y + (BODY_LINE - 18.0) / 2.0 - 1.0), vec2(*kw, 18.0));
                        painter.rect(r, 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                        painter.text(r.center(), Align2::CENTER_CENTER, k, sans(12.0, 400), p.text_dim);
                        x += kw + 2.0;
                    }
                }
            }
        }
    }
}

fn flow_text(painter: &egui::Painter, p: &Palette, text: &str, w: f32) -> FlowText {
    let word = |t: &str, font: egui::FontId, color: Color32| {
        let spacing = if font.family == egui::FontFamily::Monospace { 0.0 } else { -0.006 * font.size };
        painter.layout_job(egui::text::LayoutJob::single_section(t.to_string(), egui::TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() }))
    };
    let space = word("a a", sans(13.0, 400), p.text_dim).size().x - word("aa", sans(13.0, 400), p.text_dim).size().x;
    let mut out = FlowText { pieces: vec![], height: BODY_LINE };
    let (mut x, mut y) = (0.0f32, 0.0f32);
    // What goes on the line: a piece of `width`; `glued` when no space
    // came before it.
    let place = |piece: Piece, width: f32, x: &mut f32, y: &mut f32, out: &mut FlowText| {
        if *x > 0.0 && *x + width > w {
            *x = 0.0;
            *y += BODY_LINE;
        }
        out.pieces.push((pos2(*x, *y), piece));
        *x += width;
        out.height = *y + BODY_LINE;
    };
    let mut pending_space = false;
    for part in split_marks(text) {
        match part {
            Mark::Keys(chord) => {
                if pending_space && x > 0.0 {
                    x += space;
                }
                let keys: Vec<(String, f32)> = chord
                    .split('+')
                    .map(|k| {
                        let k = super::shortcuts::key(k).to_string();
                        let kw = (5.0 + painter.layout_no_wrap(k.clone(), sans(12.0, 400), p.text).size().x + 5.0).max(18.0);
                        (k, kw)
                    })
                    .collect();
                let width = keys.iter().map(|k| k.1).sum::<f32>() + 2.0 * (keys.len() as f32 - 1.0);
                place(Piece::Keys(keys), width, &mut x, &mut y, &mut out);
                pending_space = false;
            }
            Mark::Name(name) => {
                if pending_space && x > 0.0 {
                    x += space;
                }
                // `softBreak`: after each separator, never inside a word.
                let mut start = 0;
                for (i, c) in name.char_indices() {
                    if matches!(c, '_' | '.' | '-' | '/') {
                        let g = word(&name[start..i + 1], mono(12.0, 400), p.text);
                        let gw = g.size().x;
                        place(Piece::Text(g), gw, &mut x, &mut y, &mut out);
                        start = i + 1;
                    }
                }
                if start < name.len() {
                    let g = word(&name[start..], mono(12.0, 400), p.text);
                    let gw = g.size().x;
                    place(Piece::Text(g), gw, &mut x, &mut y, &mut out);
                }
                pending_space = false;
            }
            Mark::Text(t) => {
                for (k, wd) in t.split(' ').enumerate() {
                    if k > 0 {
                        pending_space = true;
                    }
                    if wd.is_empty() {
                        continue;
                    }
                    let g = word(wd, sans(13.0, 400), p.text_dim);
                    let gw = g.size().x;
                    let lead = if pending_space && x > 0.0 { space } else { 0.0 };
                    if x > 0.0 && x + lead + gw > w {
                        x = 0.0;
                        y += BODY_LINE;
                    } else {
                        x += lead;
                    }
                    place(Piece::Text(g), gw, &mut x, &mut y, &mut out);
                    pending_space = false;
                }
            }
        }
    }
    out
}

enum Mark<'a> {
    Text(&'a str),
    Keys(&'a str),
    Name(&'a str),
}

/// `marks`' split: `[…]` a chord, `{…}` an object, the rest text.
fn split_marks(text: &str) -> Vec<Mark<'_>> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(k) = rest.find(['[', '{']) {
        let close = if rest[k..].starts_with('[') { ']' } else { '}' };
        let Some(e) = rest[k + 1..].find(close).map(|e| k + 1 + e).filter(|&e| e > k + 1) else { break };
        if k > 0 {
            out.push(Mark::Text(&rest[..k]));
        }
        let inner = &rest[k + 1..e];
        out.push(if close == ']' { Mark::Keys(inner) } else { Mark::Name(inner) });
        rest = &rest[e + 1..];
    }
    if !rest.is_empty() {
        out.push(Mark::Text(rest));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_split_as_the_page_reads_them() {
        let got: Vec<String> = split_marks("Sélectionnez {contrats_enrichis} et appuyez sur [Maj+L].")
            .iter()
            .map(|m| match m {
                Mark::Text(t) => format!("t:{t}"),
                Mark::Keys(k) => format!("k:{k}"),
                Mark::Name(n) => format!("n:{n}"),
            })
            .collect();
        assert_eq!(got, ["t:Sélectionnez ", "n:contrats_enrichis", "t: et appuyez sur ", "k:Maj+L", "t:."]);
        // [↑] [↓] are two chords; an unclosed bracket is text.
        assert_eq!(split_marks("[↑] [↓] puis [").len(), 4);
    }
}
