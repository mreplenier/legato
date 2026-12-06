//! A dataset's column lineage, as columns.js draws it on a canvas of its own:
//! tables wired row to row, every place given by the server
//! (layout/columns.rs). It takes over from the flow on the flow's own camera:
//! each card of the lineage grows into its table while the flow fades, and
//! the links then arrive from the table asked about, one layer at a time.
//! Leaving is the same motion reversed. A row under the pointer lights its
//! trail, up and down, and a card beside it says where it comes from and
//! how; a click holds the trail; a table's header recentres on it.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};

use super::View;
use super::canvas;
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::ui::lineage::{ColumnLineageResponse, LineageBox, LineageLink};

/// layout/columns.rs's measures: the header is a flow card's height, so a
/// card opening into a table keeps its name where it was.
const HEADER: f32 = 46.0;
const FOOT: f32 = 22.0;
const PAD_END: f32 = 6.0;
const RADIUS: f32 = 8.0;
const ICON: f32 = 26.0;
const ICON_X: f32 = 10.0;
const TEXT_X: f32 = 46.0;
const ROW_X: f32 = 16.0;
const TYPE_PAD: f32 = 14.0;
/// One hop of the wave.
const HOP_S: f64 = 0.28;
/// `MOTION.LAYOUT_MS`.
const MORPH_S: f64 = 0.56;
/// The scale the view frames at, and the margin it keeps.
const FRAME_MAX: f32 = 1.0;
const FRAME_MIN: f32 = 0.8;
const FRAME_PAD: f32 = 56.0;
const MIN_SCALE: f32 = 0.08;
const MAX_SCALE: f32 = 3.0;
/// Under this many pixels a row's text is a grey line, and not drawn.
const MIN_TEXT_PX: f32 = 5.0;

/// A row: its table and its name.
type At = (String, String);

/// What a row says of itself, cut once per lineage.
struct Row {
    label: String,
    ty: String,
    tag: &'static str,
}

struct Morph {
    t0: f64,
    /// Where each table starts, when coming from the flow or another lineage.
    from: Option<HashMap<String, Rect>>,
    /// Where each table ends, when going back to the flow.
    to: Option<HashMap<String, Rect>>,
    /// The tables of the lineage before, fading where they were.
    leaving: Vec<(LineageBox, Rect)>,
    /// The flow fading out under the tables, or back in.
    flow: Option<bool>,
    cam0: View,
    cam1: View,
}

/// The lit trail: its rows, its links with how many hops from the row and
/// which way, and when its wave started.
struct Lit {
    at: At,
    rows: HashSet<At>,
    links: HashMap<usize, (usize, bool)>,
    t0: f64,
}

/// What the view asks of the flow.
pub enum Ask {
    /// A table's header: its lineage in place of this one.
    Refocus(String),
    /// Back on the flow, the motion over.
    Closed,
}

pub struct Columns {
    pub dataset: String,
    pub data: ColumnLineageResponse,
    pub view: View,
    morph: Option<Morph>,
    wave: Option<f64>,
    titles: HashMap<String, (String, String)>,
    rows: HashMap<At, Row>,
    incoming: HashMap<At, Vec<usize>>,
    lit: Option<Lit>,
    hot: Option<At>,
    pinned: Option<At>,
    hover_header: Option<String>,
    drag: bool,
    /// The case column names are read in (`sqlNames`).
    case: String,
}

/// `key`: rows are matched without their case.
fn key(b: &str, c: &str) -> At {
    (b.to_string(), c.to_lowercase())
}

fn lerp_rect(a: Rect, b: Rect, e: f32) -> Rect {
    Rect::from_min_max(a.min + (b.min - a.min) * e, a.max + (b.max - a.max) * e)
}

impl Columns {
    /// `open`: from the flow's camera, each card of the lineage at `cards`
    /// travelling to its table.
    pub fn open(ctx: &egui::Context, data: ColumnLineageResponse, dataset: &str, flow: View, cards: HashMap<String, Rect>, usable: Rect, case: &str) -> Columns {
        let now = ctx.input(|i| i.time);
        let mut c = Columns {
            dataset: dataset.into(),
            data,
            view: flow,
            morph: None,
            wave: None,
            titles: HashMap::new(),
            rows: HashMap::new(),
            incoming: HashMap::new(),
            lit: None,
            hot: None,
            pinned: None,
            hover_header: None,
            drag: false,
            case: case.into(),
        };
        c.prepare(ctx);
        let cam1 = c.frame_for(usable);
        c.start(now, Some(cards), None, vec![], Some(true), cam1);
        c
    }

    /// `update`: another lineage in place of this one; the tables both have
    /// travel between them, the others fade.
    pub fn update(&mut self, ctx: &egui::Context, data: ColumnLineageResponse, dataset: &str, usable: Rect) {
        let now = ctx.input(|i| i.time);
        let mut from = HashMap::new();
        let mut leaving = vec![];
        for b in &self.data.boxes {
            let r = self.screen_of(b, self.view);
            if data.boxes.iter().any(|n| n.placed.id == b.placed.id) {
                from.insert(b.placed.id.clone(), r);
            } else {
                leaving.push((b.clone(), r));
            }
        }
        self.data = data;
        self.dataset = dataset.into();
        self.lit = None;
        self.hot = None;
        self.pinned = None;
        self.hover_header = None;
        self.prepare(ctx);
        let cam1 = self.frame_for(usable);
        self.start(now, Some(from), None, leaving, None, cam1);
    }

    /// `close`: every table shrinks to its card at `cards`, under the
    /// flow's camera, and the flow fades back in.
    pub fn close(&mut self, ctx: &egui::Context, flow: View, cards: HashMap<String, Rect>) {
        let now = ctx.input(|i| i.time);
        self.pinned = None;
        self.hot = None;
        self.lit = None;
        self.start(now, None, Some(cards), vec![], Some(false), flow);
    }

    /// `columnsLost`: the recipes that could not be read once each, then
    /// every row stopped for a reason of its own — a column born in its
    /// recipe is where it starts, not where the reading failed.
    fn lost(&self) -> Vec<(String, String, String, String)> {
        let mut out: Vec<_> = self.data.stops.iter().map(|s| {
            let n = s.columns;
            (s.table.clone(), s.column.clone(), format!("\u{1}{}\u{1} · {} · {n} {}{}", s.recipe, s.label, tr("column", "colonne"), if n > 1 { "s" } else { "" }), s.reason.clone())
        }).collect();
        for b in &self.data.boxes {
            for (col, list) in &b.ends {
                for e in list.iter().filter(|e| !e.end.origin && !e.stop) {
                    out.push((b.placed.id.clone(), col.clone(), format!("{}.\u{1}{}\u{1} · {}", b.placed.id, super::sample::col_name(col, &self.case), e.end.recipe), e.end.reason.clone()));
                }
            }
        }
        out
    }

    /// The dock's button: how many impasses, or that the lineage was cut;
    /// none when there is nothing to say.
    pub fn lost_label(&self) -> Option<String> {
        let n = self.lost().len();
        match (n, self.data.partial.is_empty()) {
            (0, true) => None,
            (0, false) => Some(tr("Lineage cut", "Lineage coupé").into()),
            _ => Some(format!("{n} impasse{}", if n > 1 { "s" } else { "" })),
        }
    }

    /// `#columns-lost-panel`, hanging up from `at`: where the reading
    /// stopped, and why. An entry brings its row to the middle, lit.
    /// Answers true when "Close" was pressed.
    pub fn lost_ui(&mut self, ui: &mut egui::Ui, p: &Palette, at: Pos2, screen: Rect, usable: Rect) -> bool {
        use egui::text::{LayoutJob, TextFormat};
        let w = (screen.width() * 0.46).min(460.0);
        let inner = w - 2.0 - 16.0;
        let ctx = ui.ctx().clone();
        let item = |col: &str, why: &str| {
            let mut j = LayoutJob::default();
            for (k, part) in col.split('\u{1}').enumerate() {
                let bold = k % 2 == 1;
                j.append(part, 0.0, TextFormat { font_id: mono(12.0, if bold { 550 } else { 400 }), color: if bold { p.text } else { p.text_dim }, line_height: Some(12.0 * 1.45), extra_letter_spacing: kit::TRACK, ..Default::default() });
            }
            // Inside its amber edge, its 9 px and its 4.
            j.wrap.max_width = inner - 15.0;
            j.wrap.break_anywhere = false;
            let mut wj = LayoutJob::single_section(kit::unbreakable(why), TextFormat { font_id: sans(11.0, 400), color: p.text_faint, line_height: Some(11.0 * 1.45), extra_letter_spacing: kit::TRACK, ..Default::default() });
            wj.wrap.max_width = inner - 15.0;
            ctx.fonts_mut(|f| (f.layout_job(j), f.layout_job(wj)))
        };
        let mut rows = vec![];
        if !self.data.partial.is_empty() {
            rows.push((None, item("", &self.data.partial)));
        }
        for (table, col, text, why) in self.lost() {
            rows.push((Some((table, col)), item(&text, &why)));
        }
        let head_h = 2.0 + 20.0 + 7.0;
        let heights: Vec<f32> = rows.iter().map(|(_, (a, b))| 7.0 + if a.size().y > 0.0 { a.size().y + 2.0 } else { 0.0 } + b.size().y + 7.0 + 1.0).collect();
        let h = (1.0 + 8.0 + head_h + heights.iter().sum::<f32>() - 1.0 + 8.0 + 1.0).min(screen.height() * 0.66);
        let panel = Rect::from_min_size(pos2(at.x, at.y - 7.0 - h), vec2(w, h));
        let mut closed = false;
        let mut center = None;
        egui::Area::new(ui.make_persistent_id("col-lost")).order(egui::Order::Foreground).fixed_pos(panel.min).show(&ctx, |ui| {
            let _ = ui.allocate_rect(panel, Sense::click());
            let painter = ui.painter().clone();
            kit::lift_md(&painter, p, panel, kit::RADIUS_LG);
            painter.rect(panel, kit::RADIUS_LG, p.bg_panel, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
            let (left, right) = (panel.left() + 1.0 + 8.0, panel.right() - 1.0 - 8.0);
            let mid = panel.top() + 1.0 + 8.0 + 2.0 + 10.0;
            painter.text(pos2(left + 4.0, mid), Align2::LEFT_CENTER, tr("Where the reading stops", "Où la lecture s'arrête"), sans(12.0, 500), p.text_dim);
            let fw = kit::tiny_width(&painter, p, tr("Close", "Fermer"));
            if kit::tiny(ui, &painter, p, Rect::from_min_size(pos2(right - 4.0 - fw, mid - 10.0), vec2(fw, 20.0)), ui.make_persistent_id("col-lost-close"), tr("Close", "Fermer"), false) {
                closed = true;
            }
            let body = Rect::from_min_max(pos2(left, panel.top() + 1.0 + 8.0 + head_h), pos2(right, panel.bottom() - 1.0 - 8.0));
            let clip = painter.with_clip_rect(body);
            let mut y = body.top();
            let n = rows.len();
            for (k, ((target, (col, why)), rh)) in rows.into_iter().zip(heights).enumerate() {
                let r = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), rh - 1.0));
                y += rh;
                if target.is_some() {
                    let resp = ui.interact(r.intersect(body), ui.make_persistent_id(("col-lost", k)), Sense::click());
                    if resp.hovered() {
                        clip.rect_filled(r, 0.0, p.bg_hover);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        center = target.clone();
                    }
                }
                clip.rect_filled(Rect::from_min_size(r.min, vec2(2.0, r.height())), 0.0, p.warn);
                let mut ty = r.top() + 7.0;
                if col.size().y > 0.0 {
                    let ch = col.size().y;
                    clip.galley(pos2(r.left() + 2.0 + 9.0, ty), col, p.text_dim);
                    ty += ch + 2.0;
                }
                clip.galley(pos2(r.left() + 2.0 + 9.0, ty), why, p.text_faint);
                if k + 1 < n {
                    clip.hline(r.x_range(), r.bottom() + 0.5, Stroke::new(1.0, p.border));
                }
            }
        });
        if let Some((table, col)) = center {
            self.center_on(&table, &col, usable, ctx.input(|i| i.time));
        }
        closed
    }

    /// `centerOn`: a row to the middle of what is in sight, its trail lit.
    fn center_on(&mut self, table: &str, col: &str, usable: Rect, now: f64) {
        let Some(b) = self.data.boxes.iter().find(|b| b.placed.id == table) else { return };
        let row = b.placed.rows.iter().find(|r| r.name == col);
        let y = row.map_or(b.placed.y + b.placed.h / 2.0, |r| r.y) as f32;
        let z = self.view.zoom;
        self.view.offset = vec2(usable.center().x - (b.placed.x + b.placed.w / 2.0) as f32 * z, usable.center().y - y * z);
        if row.is_some() {
            self.pinned = Some(key(table, col));
            self.light(now);
        }
    }

    /// `fit`, at rest only.
    pub fn fit(&mut self, usable: Rect) {
        if self.morph.is_none() {
            self.view = self.frame_for(usable);
        }
    }

    pub fn closing(&self) -> bool {
        self.morph.as_ref().is_some_and(|m| m.to.is_some())
    }

    fn start(&mut self, now: f64, from: Option<HashMap<String, Rect>>, to: Option<HashMap<String, Rect>>, leaving: Vec<(LineageBox, Rect)>, flow: Option<bool>, cam1: View) {
        // The links wait for the tables: a wire to a row still on its way
        // would be drawn to the wrong place.
        self.wave = to.is_none().then_some(now + MORPH_S);
        self.morph = Some(Morph { t0: now, from, to, leaving, flow, cam0: self.view, cam1 });
    }

    /// `_frameFor`: all of it if it reads whole, else centred on the table
    /// asked about.
    fn frame_for(&self, usable: Rect) -> View {
        let (w, h) = (self.data.width.max(1.0) as f32, self.data.height.max(1.0) as f32);
        let fit = ((usable.width() - FRAME_PAD * 2.0) / w).min((usable.height() - FRAME_PAD * 2.0) / h);
        let zoom = fit.clamp(FRAME_MIN, FRAME_MAX);
        if fit >= FRAME_MIN {
            return View { zoom, offset: vec2(usable.left() + (usable.width() - w * zoom) / 2.0, usable.top() + (usable.height() - h * zoom) / 2.0) };
        }
        let Some(f) = self.focus() else { return View { zoom, offset: usable.min.to_vec2() } };
        let (fx, fy, fw, fh) = (f.placed.x as f32, f.placed.y as f32, f.placed.w as f32, f.placed.h as f32);
        let cy = fy + fh.min(usable.height() / zoom - FRAME_PAD * 2.0) / 2.0;
        View { zoom, offset: vec2(usable.center().x - (fx + fw / 2.0) * zoom, usable.center().y - cy * zoom) }
    }

    fn focus(&self) -> Option<&LineageBox> {
        self.data.boxes.iter().find(|b| b.focus).or(self.data.boxes.first())
    }

    /// `_prepare`: the labels cut once per lineage, not per frame — a
    /// table's room does not change with the zoom.
    fn prepare(&mut self, ctx: &egui::Context) {
        let measure = |t: &str, f: egui::FontId| ctx.fonts_mut(|fo| fo.layout_no_wrap(t.into(), f, Color32::WHITE).size().x);
        self.incoming.clear();
        for (i, l) in self.data.links.iter().enumerate() {
            if !l.stop && !l.to_col.is_empty() {
                self.incoming.entry(key(&l.to, &l.to_col)).or_default().push(i);
            }
        }
        self.titles.clear();
        self.rows.clear();
        for b in &self.data.boxes {
            let room = b.placed.w as f32 - TEXT_X - 14.0;
            let title = canvas::truncate_middle(if b.title.is_empty() { &b.placed.id } else { &b.title }, room, |t| measure(t, mono(12.0, 500)));
            let sub = canvas::truncate_middle(&b.sub, room, |t| measure(t, sans(12.0, 400)));
            self.titles.insert(b.placed.id.clone(), (title, sub));
            for r in &b.placed.rows {
                let ins: Vec<&LineageLink> = self.incoming.get(&key(&b.placed.id, &r.name)).map_or(vec![], |v| v.iter().map(|&i| &self.data.links[i]).collect());
                // A row reached only by name says so on itself.
                let tag = match ins.iter().find(|l| l.derived) {
                    Some(d) if d.kind == "agg" => "Σ",
                    Some(_) => "ƒ",
                    None if !ins.is_empty() && ins.iter().all(|l| l.by_name) => "≈",
                    None => "",
                };
                let ty = if r.r#type.is_empty() { String::new() } else { canvas::truncate_middle(&r.r#type, 90.0, |t| measure(t, mono(11.0, 500))) };
                let type_w = if ty.is_empty() { 0.0 } else { measure(&ty, mono(11.0, 500)) + 10.0 };
                let tag_w = if tag.is_empty() { 0.0 } else { 16.0 };
                let room = b.placed.w as f32 - ROW_X - TYPE_PAD - type_w - tag_w;
                let label = canvas::truncate_middle(&super::sample::col_name(&r.name, &self.case), room, |t| measure(t, mono(12.0, 500)));
                self.rows.insert(key(&b.placed.id, &r.name), Row { label, ty, tag });
            }
        }
    }

    fn screen_of(&self, b: &LineageBox, v: View) -> Rect {
        Rect::from_min_size(v.to_screen(b.placed.x, b.placed.y), vec2(b.placed.w as f32, b.placed.h as f32) * v.zoom)
    }

    /// `_trail`: what a row is made of all the way up, and what is made of
    /// it all the way down — never sideways. Breadth first, so a link
    /// reached by two paths counts the shorter.
    fn trail(&self, at: &At, now: f64) -> Lit {
        let mut rows = HashSet::from([at.clone()]);
        let mut links = HashMap::new();
        for up in [true, false] {
            let mut front = vec![at.clone()];
            let mut hop = 0;
            while !front.is_empty() {
                let mut next = vec![];
                for k in &front {
                    for (i, l) in self.data.links.iter().enumerate() {
                        let here = if up { key(&l.to, &l.to_col) } else { key(&l.from, &l.from_col) };
                        if &here != k || links.contains_key(&i) {
                            continue;
                        }
                        links.insert(i, (hop, up));
                        let far = if up { key(&l.from, &l.from_col) } else { key(&l.to, &l.to_col) };
                        rows.insert(far.clone());
                        next.push(far);
                    }
                }
                front = next;
                hop += 1;
            }
        }
        Lit { at: at.clone(), rows, links, t0: now }
    }

    /// `_light`: a trail not already lit starts its wave; the same one stays.
    fn light(&mut self, now: f64) {
        let at = self.pinned.clone().or(self.hot.clone());
        let t0 = self.lit.as_ref().filter(|l| Some(&l.at) == at.as_ref()).map(|l| l.t0);
        self.lit = at.map(|a| {
            let mut l = self.trail(&a, now);
            l.t0 = t0.unwrap_or(now);
            l
        });
    }

    /// `_hit`: a header, a row, or a stub standing for its row.
    fn hit(&self, at: Pos2) -> Option<(String, Option<String>)> {
        let (x, y) = self.view.to_flow(at);
        for b in &self.data.boxes {
            let p = &b.placed;
            if x < p.x || x > p.x + p.w || y < p.y || y > p.y + p.h {
                continue;
            }
            if y < p.y + HEADER as f64 {
                return Some((p.id.clone(), None));
            }
            return p.rows.iter().find(|r| (r.y - y).abs() <= 12.0).map(|r| (p.id.clone(), Some(r.name.clone())));
        }
        self.data.links.iter().find(|l| l.stop && x >= l.placed.x1.min(l.placed.x2) && x <= l.placed.x1.max(l.placed.x2) && (y - l.placed.y1).abs() <= 8.0).map(|l| {
            if l.to_col.is_empty() { (l.from.clone(), Some(l.from_col.clone())) } else { (l.to.clone(), Some(l.to_col.clone())) }
        })
    }

    /// Draws the view over `full`, under the top bar; `flow` paints the flow
    /// as it was left, at the opacity asked, for the motion between the two.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, full: Rect, usable: Rect, lane_names: &HashMap<String, String>, flow: impl FnOnce(&egui::Painter, f32)) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        let mut asked = None;

        // The camera, between its two ends during a motion.
        let mut t = 1.0;
        if let Some(m) = &self.morph {
            t = (((now - m.t0) / MORPH_S) as f32).clamp(0.0, 1.0);
            let e = kit::ease_in_out(t);
            self.view = View { zoom: m.cam0.zoom * (m.cam1.zoom / m.cam0.zoom).powf(e), offset: m.cam0.offset + (m.cam1.offset - m.cam0.offset) * e };
            ui.ctx().request_repaint();
        }

        // Input, only at rest.
        let resp = ui.interact(full, ui.make_persistent_id("col-lineage"), Sense::click_and_drag());
        if self.morph.is_none() {
            if resp.dragged() {
                self.view.offset += resp.drag_delta();
                self.drag = true;
            }
            if let Some(at) = resp.hover_pos() {
                let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                let factor = pinch * (scroll * 0.0015).exp();
                if factor != 1.0 {
                    let next = (self.view.zoom * factor).clamp(MIN_SCALE, MAX_SCALE);
                    let (x, y) = self.view.to_flow(at);
                    self.view = View { zoom: next, offset: at.to_vec2() - vec2(x as f32, y as f32) * next };
                }
            }
            let hit = resp.hover_pos().filter(|_| !resp.dragged()).and_then(|at| self.hit(at));
            let header = hit.as_ref().filter(|(b, c)| c.is_none() && *b != self.dataset).map(|(b, _)| b.clone());
            if header.is_some() || hit.as_ref().is_some_and(|(_, c)| c.is_some()) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            self.hover_header = header.clone();
            let hot = hit.as_ref().and_then(|(b, c)| c.as_ref().map(|c| key(b, c)));
            if hot != self.hot {
                self.hot = hot;
                self.light(now);
            }
            if resp.clicked() && !std::mem::take(&mut self.drag) {
                if let Some(h) = header {
                    asked = Some(Ask::Refocus(h));
                } else {
                    // A click holds the trail under the pointer while it goes
                    // to read the far end; again, or anywhere else, lets go.
                    let at = hit.clone().and_then(|(b, c)| c.map(|c| key(&b, &c)));
                    self.pinned = if at.is_some() && at == self.pinned { None } else { at };
                    self.light(now);
                }
            }
            if resp.drag_stopped() {
                self.drag = false;
            }
            if resp.double_clicked() && hit.is_none() {
                self.view = self.frame_for(usable);
            }
        }

        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, p.bg);
        canvas::ground(&painter, p, self.view, full);
        // The flow as it was left, going out as the tables leave it, or back
        // in as they return.
        if let Some(Some(out)) = self.morph.as_ref().map(|m| m.flow) {
            let a = if out { 1.0 - (t / 0.45).clamp(0.0, 1.0) } else { ((t - 0.55) / 0.45).clamp(0.0, 1.0) };
            if a > 0.0 {
                flow(&painter, a);
            }
        }

        // The links under the tables, so a wire runs into a row's edge and
        // not across its text.
        let closing = self.closing();
        let link_alpha = if closing { 1.0 - (t / 0.3).clamp(0.0, 1.0) } else if self.morph.is_some() { 0.0 } else { 1.0 };
        if link_alpha > 0.0 && self.links(&painter, p, now, link_alpha) {
            ui.ctx().request_repaint();
        }

        let e = kit::ease_in_out(t);
        let mut drawn: Vec<(&LineageBox, Rect, f32, f32)> = vec![];
        for b in &self.data.boxes {
            let end = self.screen_of(b, self.view);
            let (mut rect, mut alpha) = (end, 1.0);
            let mut open = 1.0;
            if let Some(m) = &self.morph {
                match (&m.from, &m.to) {
                    (Some(from), _) => match from.get(&b.placed.id) {
                        Some(a) => rect = lerp_rect(*a, end, e),
                        None => alpha = (t * 2.0 - 1.0).clamp(0.0, 1.0),
                    },
                    (None, Some(to)) => match to.get(&b.placed.id) {
                        Some(z) => rect = lerp_rect(self.screen_of(b, m.cam0), *z, e),
                        None => alpha = 1.0 - (t * 2.0).clamp(0.0, 1.0),
                    },
                    _ => {}
                }
                // The rows open as a card leaves the flow, close as it returns.
                open = if m.to.is_some() { 1.0 - t } else if m.flow == Some(true) { t } else { 1.0 };
            }
            if alpha > 0.0 {
                drawn.push((b, rect, alpha, open));
            }
        }
        if let Some(m) = &self.morph {
            for (b, r) in &m.leaving {
                let alpha = 1.0 - (t * 2.0).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    drawn.push((b, *r, alpha, 1.0));
                }
            }
        }
        // Every table on the zones' lift, all the shadows down first.
        let lift: &[(i8, u8, f32)] = if p.dark { &[(1, 3, 0.30), (12, 32, 0.38)] } else { &[(1, 3, 0.05), (12, 32, 0.08)] };
        let tint = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
        for (b, r, a, _) in &drawn {
            let cr = (RADIUS * r.width() / b.placed.w as f32).round().clamp(0.0, 255.0) as u8;
            for &(y, blur, sa) in lift {
                painter.add(egui::epaint::Shadow { offset: [0, y], blur, spread: 0, color: tint.gamma_multiply(sa * a * a * a) }.as_shape(*r, cr));
            }
        }
        for (b, r, a, open) in &drawn {
            self.paint_box(&painter, p, b, *r, *a, *open);
        }

        // The flow's lanes, coming in with the tables and going with them.
        let lane_alpha = match &self.morph {
            None => 1.0,
            Some(m) if m.to.is_some() => 1.0 - (t / 0.3).clamp(0.0, 1.0),
            Some(m) if m.flow == Some(true) => (t * 2.0 - 1.0).clamp(0.0, 1.0),
            _ => 1.0,
        };
        if lane_alpha > 0.0 {
            self.lanes(&painter.with_clip_rect(full), p, full, lane_alpha, lane_names);
        }

        if let Some(at) = resp.hover_pos().filter(|_| self.morph.is_none() && !resp.dragged())
            && let Some(hot) = &self.hot
        {
            self.card(ui, p, hot, at, full);
        }

        if t >= 1.0
            && let Some(m) = self.morph.take()
            && m.to.is_some()
        {
            asked = Some(Ask::Closed);
        }
        asked
    }

    /// `showColCard`: beside the pointer, where the row comes from and how,
    /// where its reading stopped, and what it feeds — kept to the hops into
    /// it, since what it feeds is lit on screen already.
    fn card(&self, ui: &egui::Ui, p: &Palette, at: &At, pointer: Pos2, screen: Rect) {
        use egui::text::{LayoutJob, TextFormat};
        let Some(b) = self.data.boxes.iter().find(|b| b.placed.id == at.0) else { return };
        let Some(row) = b.placed.rows.iter().find(|r| r.name.to_lowercase() == at.1) else { return };
        let ins: Vec<&LineageLink> = self.incoming.get(at).map_or(vec![], |v| v.iter().map(|&i| &self.data.links[i]).collect());
        let outs = self.data.links.iter().filter(|l| !l.stop && l.from == b.placed.id && l.from_col.to_lowercase() == at.1).count();
        let source = !self.data.links.iter().any(|l| l.to == b.placed.id);
        let ends = b.ends.get(&row.name).map_or(&[][..], Vec::as_slice);
        let fmt = |font: egui::FontId, color: Color32| TextFormat { line_height: Some(font.size * 1.45), font_id: font, color, ..Default::default() };
        let name = |n: &str| super::sample::col_name(n, &self.case);

        // Each part with the room above it; laid out once at its natural
        // width to size the card, then again wrapped to it.
        let mut parts: Vec<(f32, LayoutJob, Option<Color32>)> = vec![];
        let word = ins.iter().find(|l| l.derived).or(ins.iter().find(|l| !l.by_name)).or(ins.first()).map(|l| hop_word(l)).unwrap_or("");
        let kind_color = if ins.iter().any(|l| l.derived) || (!ins.is_empty() && ins.iter().all(|l| l.by_name)) { p.warn } else { p.accent };
        for l in ins.iter().take(4) {
            let mut j = LayoutJob::default();
            j.append(&format!("{} {}.", tr("from", "de"), l.from), 0.0, fmt(mono(12.0, 400), p.text_dim));
            j.append(&name(&l.from_col), 0.0, fmt(mono(12.0, 550), p.text));
            // The space between is the markup's, in the line's own face.
            j.append(" ", 0.0, fmt(mono(12.0, 400), p.text_dim));
            let via = if ins.len() > 1 { format!("· {} · {}", l.recipe, hop_word(l)) } else { format!("· {}", l.recipe) };
            j.append(&via, 0.0, fmt(sans(11.0, 400), p.text_faint));
            parts.push((8.0, j, None));
            if !l.expr.is_empty() {
                let mut j = LayoutJob::single_section(l.expr.clone(), TextFormat { line_height: Some(11.0 * 1.5), ..fmt(mono(11.0, 400), p.text) });
                j.wrap.break_anywhere = true;
                parts.push((4.0, j, Some(p.bg_elevated)));
            }
            if !l.note.is_empty() {
                parts.push((6.0, LayoutJob::single_section(l.note.clone(), fmt(sans(11.0, 400), p.text_faint)), None));
            }
        }
        if ins.len() > 4 {
            parts.push((6.0, LayoutJob::single_section(tr(format!("and {} other sources", ins.len() - 4), format!("et {} autres sources", ins.len() - 4)), fmt(sans(11.0, 400), p.text_faint)), None));
        }
        let mut stops = vec![];
        for e in ends {
            // A recipe that could not be read has no box to name it.
            let label = if e.stop { self.data.stops.iter().find(|s| s.recipe == e.end.recipe).map_or("", |s| s.label.as_str()) } else { "" };
            let recipe = if label.is_empty() { e.end.recipe.clone() } else { format!("{} ({label})", e.end.recipe) };
            let side = if e.side == "up" { "En amont" } else { "En aval" };
            stops.push((parts.len(), e.end.origin));
            parts.push((8.0, LayoutJob::single_section(format!("{side}, {recipe} : {}", e.end.reason), fmt(sans(11.0, 400), p.text_faint)), None));
        }
        if source && !ends.iter().any(|e| e.side == "up") {
            parts.push((6.0, LayoutJob::single_section(tr("No recipe of the project writes it: it is a source.", "Aucune recipe du projet ne l'écrit : c'est une source.").into(), fmt(sans(11.0, 400), p.text_faint)), None));
        }
        let hint = if outs > 0 { let s = if outs > 1 { "s" } else { "" }; tr(format!("Feeds {outs} column{s} downstream · "), format!("Alimente {outs} colonne{s} en aval · ")) } else { String::new() };
        parts.push((6.0, LayoutJob::single_section(format!("{hint}{}", tr("click to keep the trace lit", "clic pour garder la trace allumée")), fmt(sans(11.0, 400), p.text_faint)), None));

        let ctx = ui.ctx();
        let lay = |mut j: LayoutJob, w: f32| {
            j.wrap.max_width = w;
            ctx.fonts_mut(|f| f.layout_job(j))
        };
        let head_name = lay(LayoutJob::single_section(name(&row.name), fmt(mono(12.0, 550), p.text)), f32::INFINITY);
        let head_word = (!word.is_empty()).then(|| {
            let mut j = LayoutJob::single_section(word.to_uppercase(), fmt(sans(11.0, 400), kind_color));
            j.sections[0].format.extra_letter_spacing = 0.22;
            lay(j, f32::INFINITY)
        });
        let pad_of = |i: usize, bg: Option<Color32>| if bg.is_some() { 16.0 } else if stops.iter().any(|(k, _)| *k == i) { 8.0 } else { 0.0 };
        let natural = parts.iter().enumerate().map(|(i, (_, j, bg))| lay(j.clone(), f32::INFINITY).size().x + pad_of(i, *bg)).fold(head_name.size().x + head_word.as_ref().map_or(0.0, |g| 12.0 + g.size().x), f32::max);
        let inner = natural.min(420.0f32.min(screen.width() - 24.0) - 24.0);
        let galleys: Vec<_> = parts.into_iter().enumerate().map(|(i, (gap, j, bg))| (gap, lay(j, inner - pad_of(i, bg)), bg, stops.iter().find(|(k, _)| *k == i).map(|(_, o)| *o))).collect();
        let h = 1.0 + 9.0 + head_name.size().y + galleys.iter().map(|(gap, g, bg, _)| gap + g.size().y + if bg.is_some() { 12.0 } else { 0.0 }).sum::<f32>() + 9.0 + 1.0;
        let w = inner + 24.0;
        let mut x = pointer.x + 14.0;
        if x + w > screen.right() - 12.0 {
            x = pointer.x - w - 14.0;
        }
        let mut y = pointer.y + 14.0;
        if y + h > screen.bottom() - 12.0 {
            y = (screen.bottom() - h - 12.0).max(screen.top() + 12.0);
        }
        let card = Rect::from_min_size(pos2(x.max(screen.left() + 12.0), y), vec2(w, h));

        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.make_persistent_id("col-card")));
        kit::lift_md(&painter, p, card, kit::RADIUS_LG);
        painter.rect(card, kit::RADIUS_LG, p.bg_panel, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let left = card.left() + 1.0 + 11.0;
        let mut ty = card.top() + 1.0 + 9.0;
        let name_h = head_name.size().y;
        if let Some(g) = head_word {
            painter.galley(pos2(card.right() - 1.0 - 11.0 - g.size().x, ty + name_h - g.size().y), g, kind_color);
        }
        painter.galley(pos2(left, ty), head_name, p.text);
        ty += name_h;
        for (gap, g, bg, stop) in galleys {
            ty += gap;
            let gh = g.size().y;
            if let Some(bg) = bg {
                painter.rect_filled(Rect::from_min_size(pos2(left, ty), vec2(inner, gh + 12.0)), kit::RADIUS_SM, bg);
                painter.galley(pos2(left + 8.0, ty + 6.0), g, p.text);
                ty += gh + 12.0;
                continue;
            }
            if let Some(origin) = stop {
                painter.rect_filled(Rect::from_min_size(pos2(left, ty), vec2(2.0, gh)), 0.0, if origin { p.border_strong } else { p.warn });
                painter.galley(pos2(left + 8.0, ty), g, p.text_faint);
            } else {
                painter.galley(pos2(left, ty), g, p.text_faint);
            }
            ty += gh;
        }
    }

    /// `_drawLanes`: each lane's header over its run of tables, held under
    /// the top bar, never past the lane's end.
    fn lanes(&self, painter: &egui::Painter, p: &Palette, full: Rect, alpha: f32, names: &HashMap<String, String>) {
        let lanes = &self.data.lanes;
        let Some(head) = lanes.iter().map(|l| l.placed.top as f32).reduce(f32::min) else { return };
        let z = self.view.zoom;
        let top = full.top() + canvas::TOP_INSET + canvas::LANE_STICK;
        let mut painter = painter.clone();
        painter.multiply_opacity(alpha);
        for (i, lane) in lanes.iter().enumerate() {
            let x = lane.placed.x as f32 * z + self.view.offset.x;
            let w = match lanes.get(i + 1) {
                Some(next) => next.placed.x as f32 * z + self.view.offset.x - x - canvas::LANE_GAP,
                None => (lane.placed.w as f32 * z).max(canvas::LANE_MIN_W),
            };
            let natural = head * z + self.view.offset.y - canvas::LANE_ABOVE.min(30.0 * z);
            let bottom = lane.placed.bottom as f32 * z + self.view.offset.y - canvas::LANE_ABOVE;
            let y = natural.max(top + canvas::LANE_FONT).min(bottom);
            if x + w < full.left() || x > full.right() || y < full.top() + canvas::TOP_INSET || y > full.bottom() + canvas::LANE_FONT {
                continue;
            }
            let label = canvas::lane_label(names, &lane.name, lane.index, &lane.color);
            canvas::lane_header(&painter, p, x, y, w, ((y - natural) / 8.0).clamp(0.0, 1.0), &label, lane.placed.tables, &lane.color, false);
        }
    }

    /// `_drawBox`: a table at a rectangle on screen, which may be a card's
    /// on its way to becoming it — its content scaled to the width, its
    /// height cutting off the rows not yet opened.
    fn paint_box(&self, painter: &egui::Painter, p: &Palette, b: &LineageBox, rect: Rect, alpha: f32, open: f32) {
        let s = rect.width() / b.placed.w as f32;
        if s.is_nan() || s <= 0.0 {
            return;
        }
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * s;
        let h = rect.height() / s;
        let id = &b.placed.id;
        let cr = (RADIUS * s).round().clamp(0.0, 255.0) as u8;
        painter.rect_filled(rect, cr, p.bg_elevated.gamma_multiply(alpha));
        if p.dark {
            // The lit lip of the lift's inset, along the top edge.
            painter.rect_filled(Rect::from_min_max(rect.min + vec2(RADIUS * s, 0.5), pos2(rect.right() - RADIUS * s, rect.top() + 1.5)), 0.0, Color32::from_white_alpha(13).gamma_multiply(alpha));
        }
        let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        if self.hover_header.as_ref() == Some(id) {
            let hr = Rect::from_min_size(rect.min, vec2(rect.width(), (HEADER * s).min(rect.height())));
            clip.rect_filled(hr, egui::CornerRadius { nw: cr, ne: cr, sw: 0, se: 0 }, p.bg_hover.gamma_multiply(alpha));
        }

        // The header: a flow card, as it was on the flow.
        let colour = p.node_dataset;
        let icon = Rect::from_min_size(at(ICON_X, (HEADER - ICON) / 2.0), vec2(ICON, ICON) * s);
        clip.rect_filled(icon, 6.0 * s, colour.gamma_multiply(0.13 * alpha));
        canvas::kind_icon(&clip, "dataset", icon.center(), colour.gamma_multiply(alpha), s);
        let big = s * 12.0 >= MIN_TEXT_PX;
        let (title, sub) = self.titles.get(id).cloned().unwrap_or_default();
        if big {
            let mid = HEADER / 2.0;
            let ty = if sub.is_empty() { mid } else { mid - 7.0 };
            clip.text(at(TEXT_X, ty), Align2::LEFT_CENTER, title, mono(12.0 * s, 500), p.text.gamma_multiply(alpha));
            if !sub.is_empty() {
                clip.text(at(TEXT_X, mid + 8.0), Align2::LEFT_CENTER, sub, sans(12.0 * s, 400), p.text_faint.gamma_multiply(alpha));
            }
        }

        let lit = self.lit.as_ref();
        if h > HEADER + 1.0 {
            let ra = alpha * (open * 1.6 - 0.4).clamp(0.0, 1.0);
            clip.hline(rect.x_range(), at(0.0, HEADER).y + 0.5, Stroke::new(1.0, p.border.gamma_multiply(ra)));
            for r in &b.placed.rows {
                let y = (r.y - b.placed.y) as f32;
                if y - 12.0 > h {
                    break;
                }
                let k = key(id, &r.name);
                let on = lit.is_some_and(|l| l.rows.contains(&k));
                let here = self.pinned.as_ref() == Some(&k) || self.hot.as_ref() == Some(&k);
                if here || on {
                    let band = Rect::from_min_max(at(0.0, y - 12.0), at(b.placed.w as f32, y + 12.0));
                    clip.rect_filled(band, 0.0, if here { p.bg_hover } else { p.accent.gamma_multiply(0.08) }.gamma_multiply(ra));
                    if on {
                        clip.rect_filled(Rect::from_min_max(band.min, pos2(band.left() + 2.0 * s, band.bottom())), 0.0, p.accent.gamma_multiply(ra));
                    }
                }
                if !big {
                    continue;
                }
                let Some(row) = self.rows.get(&k) else { continue };
                let dim = lit.is_some() && !on;
                let ink = if on { p.text } else if dim { p.text_faint } else { p.text_dim };
                clip.text(at(ROW_X, y + 0.5), Align2::LEFT_CENTER, &row.label, mono(12.0 * s, 500), ink.gamma_multiply(ra));
                let mut right = b.placed.w as f32 - TYPE_PAD;
                if !row.ty.is_empty() {
                    let g = clip.text(at(right, y + 0.5), Align2::RIGHT_CENTER, &row.ty, mono(11.0 * s, 500), p.text_faint.gamma_multiply(ra));
                    right -= g.width() / s + 10.0;
                }
                if !row.tag.is_empty() {
                    clip.text(at(right, y + 0.5), Align2::RIGHT_CENTER, row.tag, sans(12.0 * s, 600), p.node_recipe.gamma_multiply(ra * if dim { 0.4 } else { 1.0 }));
                }
            }
            if b.others > 0 && big {
                let y = b.placed.h as f32 - PAD_END - FOOT / 2.0;
                if y < h {
                    let s_ = if b.others > 1 { "s" } else { "" };
                    clip.text(at(ROW_X, y), Align2::LEFT_CENTER, tr(format!("+ {} more column{s_}", b.others), format!("+ {} autre{s_} colonne{s_}", b.others)), sans(12.0 * s, 400), p.text_faint.gamma_multiply(ra));
                }
            }
        }

        // The edge: the accent for the table asked about, dashed for a
        // table of another project.
        let edge = if b.focus {
            p.accent
        } else if self.hover_header.as_ref() == Some(id) {
            p.border_strong
        } else {
            p.card_edge
        };
        let stroke = Stroke::new(if b.focus { 1.8 } else { 1.0 }, edge.gamma_multiply(alpha));
        if b.foreign {
            painter.extend(egui::Shape::dashed_line(&canvas::rounded_rect_points(rect, RADIUS * s), stroke, 4.0, 3.0));
        } else {
            painter.rect_stroke(rect, cr, stroke, egui::StrokeKind::Middle);
        }

        // Where a row's reading stopped, on the side it stopped: amber for an
        // impasse, hollow for a column born in its recipe.
        if open > 0.6 {
            for r in &b.placed.rows {
                let y = (r.y - b.placed.y) as f32;
                if y > h {
                    break;
                }
                for end in b.ends.get(&r.name).into_iter().flatten() {
                    if end.stop {
                        continue;
                    }
                    let c = at(if end.side == "up" { 0.0 } else { b.placed.w as f32 }, y);
                    if end.end.origin {
                        painter.circle(c, 3.5, p.bg_elevated.gamma_multiply(alpha), Stroke::new(1.2, p.text_faint.gamma_multiply(alpha)));
                    } else {
                        painter.circle_filled(c, 3.5, p.warn.gamma_multiply(alpha));
                    }
                }
            }
        }
    }

    /// `_drawLinks`: every wire, those of a wave as far as it has got;
    /// answers whether a wave is still going.
    fn links(&mut self, painter: &egui::Painter, p: &Palette, now: f64, alpha: f32) -> bool {
        let boxes: HashMap<&str, &LineageBox> = self.data.boxes.iter().map(|b| (b.placed.id.as_str(), b)).collect();
        let focus_layer = self.focus().map_or(0, |b| b.placed.layer);
        let wave = self.wave;
        let mut going = false;
        let lit = self.lit.as_ref();
        let v = self.view;
        let clip = painter.clip_rect().expand(20.0);
        for pass_lit in [false, true] {
            if pass_lit && lit.is_none() {
                break;
            }
            for (i, l) in self.data.links.iter().enumerate() {
                let trail = lit.and_then(|t| t.links.get(&i));
                if trail.is_some() != pass_lit {
                    continue;
                }
                // A stub has a box at one end only, which stands for both.
                let a = boxes.get(l.from.as_str()).or(if l.stop { boxes.get(l.to.as_str()) } else { None });
                let b = boxes.get(l.to.as_str()).or(if l.stop { a } else { None });
                let (Some(a), Some(b)) = (a, b) else { continue };
                let (mut prog, mut back) = (1.0f32, false);
                if let (Some((hop, up)), Some(t)) = (trail, lit) {
                    // The trail arrives from the row, hop by hop, on the side
                    // the walk went; under it the link is already drawn faint.
                    back = *up;
                    prog = (((now - t.t0 - *hop as f64 * HOP_S) / HOP_S) as f32).clamp(0.0, 1.0);
                } else if let Some(t0) = wave {
                    let (la, lb) = (a.placed.layer, b.placed.layer);
                    let hop = if la >= focus_layer { la - focus_layer } else { focus_layer.saturating_sub(lb) };
                    back = la < focus_layer;
                    prog = (((now - t0 - hop as f64 * HOP_S) / HOP_S) as f32).clamp(0.0, 1.0);
                }
                if prog < 1.0 {
                    going = true;
                }
                if prog <= 0.0 {
                    continue;
                }
                let q = &l.placed;
                let (p1, p2) = (v.to_screen(q.x1, q.y1), v.to_screen(q.x2, q.y2));
                if p1.x.max(p2.x) < clip.left() || p1.x.min(p2.x) > clip.right() || p1.y.max(p2.y) < clip.top() || p1.y.min(p2.y) > clip.bottom() {
                    continue;
                }
                let a_ = alpha * if lit.is_some() && !pass_lit { 0.16 } else { 1.0 };
                // Amber is everything that was not read: a stub, and a link
                // guessed by name across a recipe that was not.
                let guess = l.stop || l.by_name;
                let c = if guess { p.warn } else if pass_lit { p.accent } else { p.edge };
                let stroke = Stroke::new(if pass_lit { 1.6 } else { 1.0 }, c.gamma_multiply(a_));
                let pts = if l.stop { stub(p1, p2, prog, back) } else { wire(p1, p2, prog, back) };
                if l.stop {
                    painter.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
                } else if l.by_name {
                    painter.extend(egui::Shape::dotted_line(&pts, stroke.color, 4.5, stroke.width * 0.6));
                } else {
                    painter.add(egui::Shape::line(pts, stroke));
                }
                if l.stop && prog >= 1.0 {
                    self.stub_end(painter, p, l, if l.to_col.is_empty() { p2 } else { p1 }, a_);
                }
            }
        }
        // The wave is over once every link of it is drawn whole.
        if !going && self.wave.is_some_and(|t0| now >= t0) {
            self.wave = None;
        }
        going
    }

    /// `_drawStubEnd`: an amber dot where the reading stopped; the topmost
    /// stub of a group names what the recipe is beside it.
    fn stub_end(&self, painter: &egui::Painter, p: &Palette, l: &LineageLink, free: Pos2, alpha: f32) {
        painter.circle_filled(free, 2.6, p.warn.gamma_multiply(alpha));
        let z = self.view.zoom;
        let label = self.stub_label(l);
        if label.is_empty() || z * 11.0 < MIN_TEXT_PX {
            return;
        }
        let g = painter.layout_no_wrap(label, sans(12.0 * z, 400), p.warn.gamma_multiply(alpha));
        let tw = g.size().x;
        let tx = if l.to_col.is_empty() { free.x + 8.0 * z } else { free.x - 8.0 * z - tw };
        painter.rect_filled(Rect::from_min_size(pos2(tx - 4.0 * z, free.y - 8.0 * z), vec2(tw + 8.0 * z, 16.0 * z)), 0.0, p.bg.gamma_multiply(alpha));
        painter.galley(pos2(tx, free.y + 0.5 * z - g.size().y / 2.0), g, p.warn);
    }

    /// The label of a stub when it is the topmost of its table's stubs into
    /// one recipe: what the recipe is, not its name.
    fn stub_label(&self, l: &LineageLink) -> String {
        fn group(x: &LineageLink) -> (&str, &str) {
            (if x.to_col.is_empty() { &x.from } else { &x.to }, &x.recipe)
        }
        let top = self.data.links.iter().filter(|x| x.stop && group(x) == group(l)).map(|x| x.placed.y1).fold(f64::INFINITY, f64::min);
        if l.placed.y1 > top {
            return String::new();
        }
        if l.label.is_empty() { tr("not read", "non lu").into() } else { l.label.clone() }
    }
}

/// `hopWord`: copied, renamed, or computed — and for a computed one, how.
fn hop_word(l: &LineageLink) -> &'static str {
    if l.by_name {
        return tr("≈ by name", "≈ par le nom");
    }
    if l.derived {
        return match l.kind.as_str() {
            "agg" => tr("aggregated", "agrégée"),
            "window" => tr("window", "fenêtre"),
            "case" => "CASE",
            "cast" => tr("cast", "convertie"),
            _ => tr("computed", "calculée"),
        };
    }
    if !l.from_col.is_empty() && l.from_col.to_lowercase() != l.to_col.to_lowercase() { tr("renamed", "renommée") } else { tr("copied", "copiée") }
}

/// `traceStub`: a stub whole or up to a fraction of its length, from its
/// row outwards.
fn stub(p1: Pos2, p2: Pos2, prog: f32, back: bool) -> Vec<Pos2> {
    if back { vec![p2, pos2(p2.x + (p1.x - p2.x) * prog, p1.y)] } else { vec![p1, pos2(p1.x + (p2.x - p1.x) * prog, p2.y)] }
}

/// `traceWire`: an S between two row edges, whole or up to a fraction of
/// its length — from its end when the wave runs upstream.
fn wire(p1: Pos2, p2: Pos2, prog: f32, back: bool) -> Vec<Pos2> {
    let dx = 36.0f32.max((p2.x - p1.x).abs() / 2.0);
    let (c1, c2) = (pos2(p1.x + dx, p1.y), pos2(p2.x - dx, p2.y));
    let at = |t: f32| {
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        pos2(w[0] * p1.x + w[1] * c1.x + w[2] * c2.x + w[3] * p2.x, w[0] * p1.y + w[1] * c1.y + w[2] * c2.y + w[3] * p2.y)
    };
    let (from, to) = if back { (1.0, 1.0 - prog) } else { (0.0, prog) };
    (0..=24).map(|i| at(from + (to - from) * i as f32 / 24.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wire_runs_from_its_start_or_back_from_its_end() {
        let (a, b) = (pos2(0.0, 0.0), pos2(100.0, 50.0));
        let whole = wire(a, b, 1.0, false);
        assert_eq!((whole[0], whole[24]), (a, b));
        let half_back = wire(a, b, 0.5, true);
        assert_eq!(half_back[0], b);
        assert!(half_back[24].x > 40.0 && half_back[24].x < 60.0);
    }
}
