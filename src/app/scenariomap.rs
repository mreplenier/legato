//! The scenario map in the list's
//! place: what sets off what between the scenarios — a step that runs
//! another, a dataset one builds and another watches. Laid out in dss by the
//! flow's layered layout; drawn here at the coordinates it came with, shrunk
//! to the panel down to 0.9, past which the box scrolls. A node picked lights
//! what sets it off and what it sets off, and dims the rest.

use crate::i18n::tr;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use super::canvas;
use super::scenarios::paint;
use super::theme::{Palette, sans};
use crate::dss::scenariomap::{MapNode, ScenarioMap};

/// `line-height: 1.45` at 12 px.
const LINE: f32 = 12.0 * 1.45;
/// The SVG's own margin around the layout.
const PAD: f32 = 16.0;

/// What a click on the map asks of the panel.
pub enum Click {
    Scenario(String),
    Dataset(String),
}

#[derive(Default)]
pub struct Map {
    /// The node picked, kept across a reload.
    pub picked: Option<String>,
    scroll: Vec2,
    /// Picked since the last frame: bring it into view.
    reveal: bool,
}

impl Map {
    pub fn pick(&mut self, id: Option<String>) {
        self.reveal = id.is_some();
        self.picked = id;
    }

    /// The whole map from `top`, in `w`, with `room` to fill at
    /// most: the box gives first, down to 160 px. Answers its height.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, m: &ScenarioMap, x: f32, top: f32, w: f32, room: f32) -> (f32, Option<Click>) {
        // A press on the map's ground puts the pick down; a box's own press
        // is answered on top of it.
        let ground = ui.interact(Rect::from_min_size(pos2(x, top), vec2(w, room)), ui.scope_id().with("scen-map"), Sense::click());
        let mut clicked = None;
        if ground.clicked() {
            self.picked = None;
        }

        // What the reading cannot see, said once under the picture.
        let mut notes: Vec<Vec<(String, FontId, Color32)>> = vec![];
        if !m.alone.is_empty() {
            let s = if m.alone.len() > 1 { "s" } else { "" };
            notes.push(vec![(
                tr(
                    format!("{} scenario{s} with no link to another — neither run, nor running, nor triggered by what another builds: {}.", m.alone.len(), m.alone.join(", ")),
                    format!("{} scénario{s} sans lien avec un autre — ni lancé{s}, ni lançant, ni déclenché{s} par ce qu'un autre construit : {}.", m.alone.len(), m.alone.join(", ")),
                ),
                sans(12.0, 400),
                p.text_faint,
            )]);
        }
        notes.push(vec![
            (tr("Only declared links are drawn: a code step (", "Seuls les liens déclarés sont tracés : une étape en code (").into(), sans(12.0, 400), p.text_faint),
            ("≈".into(), sans(12.0, 600), p.warn),
            (tr(") can run other scenarios without saying so, and a recursive build can rebuild upstream a dataset a trigger watches.", ") peut lancer d'autres scénarios sans le dire, et une construction récursive peut reconstruire en amont un dataset qu'un déclencheur surveille.").into(), sans(12.0, 400), p.text_faint),
        ]);
        let notes_h = |painter: &egui::Painter, y: f32| -> f32 {
            let mut h = 0.0;
            for (k, n) in notes.iter().enumerate() {
                if k > 0 {
                    h += 4.0;
                }
                h += paint(painter, pos2(x + 4.0, y + h), w - 8.0, n, LINE);
            }
            h
        };

        if m.nodes.is_empty() {
            // Nothing to show: a paragraph with its 12 px above and below.
            let mut y = top + 12.0;
            y += paint(painter, pos2(x, y), w, &[(tr("No scenario runs or triggers another here.", "Aucun scénario n'en lance un autre ni n'en déclenche un autre ici.").into(), sans(12.0, 400), p.text_faint)], 18.0);
            y += 12.0 + 8.0;
            y += notes_h(painter, y);
            return (y - top, None);
        }

        // A key per kind of line.
        let mut lx = x + 4.0;
        let mid = top + LINE / 2.0;
        for (word, color, dashed) in [(tr("runs", "lance"), p.accent, false), (tr("builds / triggers", "construit / déclenche"), p.text_faint, false), (tr("off", "éteint"), p.text_faint, true)] {
            let stroke = Stroke::new(1.5, color);
            if dashed {
                painter.extend(egui::Shape::dashed_line(&[pos2(lx, mid), pos2(lx + 18.0, mid)], stroke, 3.0, 2.0));
            } else {
                painter.hline(lx..=lx + 18.0, mid, stroke);
            }
            let g = super::scenarios::layout(painter, f32::INFINITY, &[(word.into(), sans(12.0, 400), p.text_faint)], LINE);
            let gw = g.size().x;
            painter.galley(pos2(lx + 18.0 + 6.0, top), g, p.text_faint);
            lx += 18.0 + 6.0 + gw + 14.0;
        }

        // The drawing, its border, the window's ground.
        let (ww, hh) = (m.width as f32 + PAD * 2.0, m.height as f32 + PAD * 2.0);
        let k = (w / ww).clamp(0.9, 1.0);
        let notes_g = notes_h(&painter.with_clip_rect(Rect::NOTHING), 0.0);
        let natural = hh * k + 2.0;
        let box_h = natural.min((room - LINE - 8.0 - 8.0 - notes_g).max(160.0));
        let boxed = Rect::from_min_size(pos2(x, top + LINE + 8.0), vec2(w, box_h));
        painter.rect_filled(boxed, super::kit::RADIUS, p.bg);
        painter.rect_stroke(boxed, super::kit::RADIUS, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let inner = boxed.shrink(1.0);
        let max = vec2((ww * k - inner.width()).max(0.0), (hh * k - inner.height()).max(0.0));
        if ui.rect_contains_pointer(inner) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta);
        }
        let at = |n: &MapNode| Rect::from_min_size(pos2(n.x as f32 + PAD, n.y as f32 + PAD) * k, vec2(n.w as f32, n.h as f32) * k);
        let picked = self.picked.as_ref().and_then(|id| m.nodes.iter().find(|n| &n.id == id));
        if self.reveal {
            // `scrollIntoView({ block: "nearest", inline: "nearest" })`.
            if let Some(n) = picked {
                let r = at(n);
                for (lo, hi, s, room) in [(r.left(), r.right(), &mut self.scroll.x, inner.width()), (r.top(), r.bottom(), &mut self.scroll.y, inner.height())] {
                    if lo < *s {
                        *s = lo;
                    } else if hi > *s + room {
                        *s = hi - room;
                    }
                }
            }
            self.reveal = false;
        }
        self.scroll = self.scroll.clamp(Vec2::ZERO, max);
        let origin = inner.min - self.scroll;
        let svg = painter.with_clip_rect(inner);
        let to = |q: Pos2| origin + q.to_vec2();

        // What is not lit stays, at 0.18.
        let lit: Option<Vec<&str>> = picked.map(|n| std::iter::once(n.id.as_str()).chain(n.up.iter().map(String::as_str)).chain(n.down.iter().map(String::as_str)).collect());
        let on = |id: &str| lit.as_ref().is_none_or(|l| l.contains(&id));

        for l in &m.links {
            let alpha = if on(&l.from) && on(&l.to) { 1.0 } else { 0.18 } * if l.off { 0.6 } else { 1.0 };
            let color = if l.kind == "runs" { p.accent } else { p.text_faint }.gamma_multiply(alpha);
            let stroke = Stroke::new(1.3 * k, color);
            let pts: Vec<Pos2> = l.points.iter().map(|q| to(pos2(q.x as f32 + PAD, q.y as f32 + PAD) * k)).collect();
            let line = curve(&pts);
            if l.off {
                svg.extend(egui::Shape::dashed_line(&line, stroke, 4.0 * k, 3.0 * k));
            } else {
                svg.add(egui::Shape::line(line, stroke));
            }
            // 7 px for an 8-unit box, in stroke widths,
            // its tip one unit past the end, along the last tangent.
            if let [.., a, b] = pts[..] {
                let dir = if b.x >= (a.x + b.x) / 2.0 { 1.0 } else { -1.0 };
                let u = 7.0 / 8.0 * 1.3 * k;
                let pt = |du: f32, dv: f32| b + vec2(dir * du * u, dv * u);
                svg.add(egui::Shape::convex_polygon(vec![pt(-7.0, -3.5), pt(0.5, 0.0), pt(-7.0, 3.5)], color, Stroke::NONE));
            }
        }

        for n in &m.nodes {
            let r = at(n).translate(origin.to_vec2());
            let alpha = if on(&n.id) { 1.0 } else { 0.18 };
            let resp = ui.interact(r.intersect(inner), ui.scope_id().with(("scen-map-node", &n.id)), Sense::click());
            let hover = resp.hovered();
            if hover && n.kind != "missing" {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let is_picked = picked.is_some_and(|x| x.id == n.id);
            let edge = |c: Color32| if hover || is_picked { p.accent } else { c }.gamma_multiply(alpha);
            let width = if is_picked { 2.0 } else { 1.0 } * k;
            let text = |q: Pos2, t: &str, size: f32, weight: u16, c: Color32, right: bool| baseline(&svg, to(q * k), t, sans(size * k, weight), c.gamma_multiply(alpha), right);
            let (x0, y0) = (n.x as f32 + PAD, n.y as f32 + PAD);
            let (nw, nh) = (n.w as f32, n.h as f32);
            match n.kind.as_str() {
                "dataset" => {
                    let rr = Rect::from_min_size(pos2(x0, y0 + 6.0) * k, vec2(nw, nh - 12.0) * k).translate(origin.to_vec2());
                    let rad = (nh - 12.0) / 2.0 * k;
                    svg.rect_filled(rr, rad, p.bg_panel.gamma_multiply(alpha));
                    let c = if hover || is_picked { p.accent } else { p.node_dataset.gamma_multiply(0.6) };
                    svg.rect_stroke(rr, rad, Stroke::new(width, c.gamma_multiply(alpha)), egui::StrokeKind::Middle);
                    text(pos2(x0 + 16.0, y0 + nh / 2.0 + 4.0), &n.label, 12.0, 500, p.text_dim, false);
                }
                "missing" => {
                    let pts = canvas::rounded_rect_points(r, 6.0 * k);
                    svg.extend(egui::Shape::dashed_line(&pts, Stroke::new(width, edge(p.warn)), 4.0 * k, 3.0 * k));
                    text(pos2(x0 + 14.0, y0 + 18.0), &n.label, 12.0, 500, p.text, false);
                    text(pos2(x0 + 14.0, y0 + 33.0), tr("not found here", "introuvable ici"), 11.0, 450, p.warn, false);
                }
                _ => {
                    svg.rect_filled(r, 6.0 * k, p.bg_elevated.gamma_multiply(alpha));
                    svg.rect_stroke(r, 6.0 * k, Stroke::new(width, edge(p.border_strong)), egui::StrokeKind::Middle);
                    svg.circle_filled(to(pos2(x0 + 12.0, y0 + 14.0) * k), 3.0 * k, if n.active { p.ok } else { p.text_faint }.gamma_multiply(alpha));
                    text(pos2(x0 + 22.0, y0 + 18.0), &n.label, 12.0, 500, if n.active { p.text } else { p.text_dim }, false);
                    text(pos2(x0 + 22.0, y0 + 33.0), &n.when, 11.0, 450, p.text_faint, false);
                    if n.partial {
                        text(pos2(x0 + nw - 14.0, y0 + 18.0), "≈", 12.0, 650, p.warn, true);
                    }
                }
            }
            if resp.clicked() {
                self.pick(Some(n.id.clone()));
                self.reveal = false;
                clicked = match n.kind.as_str() {
                    "scenario" => Some(Click::Scenario(n.r#ref.clone())),
                    "dataset" => Some(Click::Dataset(n.r#ref.clone())),
                    _ => None,
                };
            }
        }

        let y = boxed.bottom() + 8.0;
        let h = notes_h(painter, y);
        (y + h - top, clicked)
    }
}

/// The layout's polyline as the flow's kind of curve, horizontal
/// tangents at each bend, flattened for the painter.
fn curve(p: &[Pos2]) -> Vec<Pos2> {
    let mut out = p.first().copied().into_iter().collect::<Vec<_>>();
    for w in p.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mx = (a.x + b.x) / 2.0;
        let c = egui::epaint::CubicBezierShape::from_points_stroke([a, pos2(mx, a.y), pos2(mx, b.y), b], false, Color32::TRANSPARENT, Stroke::NONE);
        out.extend(c.flatten(Some(0.1)).into_iter().skip(1));
    }
    out
}

/// A text placed by its baseline, ending there when `right`.
fn baseline(painter: &egui::Painter, at: Pos2, text: &str, font: FontId, color: Color32, right: bool) {
    if text.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color, extra_letter_spacing: -0.006 * font.size, ..Default::default() });
    let g = painter.layout_job(job);
    let ascent = g.rows.first().and_then(|r| r.glyphs.first()).map_or(g.size().y * 0.8, |gl| gl.pos.y);
    let x = if right { at.x - g.size().x } else { at.x };
    painter.galley(pos2(x, at.y - ascent), g, color);
}
