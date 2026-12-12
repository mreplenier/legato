//! The flow as flow.js paints it at rest: the ground, the links between
//! zones, the zones (boxes that become cards as the view pulls back), the
//! dependencies, the cards and recipe chips, and the name chips over what is
//! selected or hovered. Constants and colours are flow.js's and app.css's;
//! each function says which method it follows.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Shadow, Shape, Stroke, epaint::CubicBezierShape, pos2, vec2};

use super::View;
use super::kit;
use super::jobs::{JobStates, Step};
use super::theme::{Palette, canvas_mono, canvas_sans, mono, sans};
use crate::layout::{Point, ZoneBox};
use crate::ui::flow::{FlowNode, FlowResponse};

/// LOD.ZONE_MAP, LOD.FADE, LOD.SIMPLE.
pub const ZONE_MAP: f32 = 0.26;
pub const FADE: f32 = 0.08;
pub const SIMPLE: f32 = 0.22;
/// `MAX_NAME_CHIPS`: past this many lit objects, only the hovered and the
/// selected one say their name.
const MAX_NAME_CHIPS: usize = 40;
const ZONE_LABEL_SIZE: f32 = 15.0;
const ZONE_LABEL_MIN_PX: f32 = 11.0;
const ZONE_RADIUS: f32 = 12.0;
const ZONE_RADIUS_MIN_PX: f32 = 7.0;
const ZONE_RADIUS_SHARE: f32 = 0.1;
/// ZONE_CARD.
const TITLE_PX: f32 = 13.0;
const HELD_SHARE: f32 = 0.22;
const PACKED_SHARE: f32 = 0.38;
const TITLE_FLOOR_SHARE: f32 = 0.62;
const SUB_RATIO: f32 = 0.85;
const TITLE_WEIGHT: u16 = 600;
const TITLE_MIN_PX: f32 = 2.0;
const TITLE_FLOOR_PX: f32 = 4.0;
/// CARD, RECIPE.
const CARD_RADIUS: f32 = 8.0;
const CARD_ICON: f32 = 26.0;
const CARD_ICON_X: f32 = 10.0;
const CARD_TEXT_X: f32 = 46.0;
const RECIPE_FONT: f32 = 12.0;
const RECIPE_TEXT_X: f32 = 25.0;
const RECIPE_DOT_X: f32 = 15.0;
const PROXY_ALPHA: f32 = 0.72;
const MAX_LABELS: usize = 900;
/// GROUND.
const GROUND_STEP: f32 = 24.0;
const GROUND_MIN_PX: f32 = 14.0;
const GROUND_ALPHA: f32 = 0.26;
/// ZONE_LINK_REST.
const LINK_MAX: f32 = 0.95;
const LINK_MIN: f32 = 0.32;
const LINK_DENSE: f32 = 10.0;
const ZONE_WASH: f32 = 0.03;
/// ZONE_FADE_MS.
const ZONE_FADE_S: f32 = 0.2;
/// LOD_STEP_MS.
const LOD_STEP_S: f64 = 0.24;

/// JOB_ANIM: one pass of the sweep across a card, how far back what does
/// not exist yet stands, and how strongly the sweep tints what it crosses.
const JOB_SWEEP_S: f64 = 1.25;
const JOB_GHOST: f32 = 0.32;
const JOB_TINT: f32 = 0.3;

/// BEAM: a streak's length and the gap after it, in screen pixels, its
/// speed in px/s, how far its head is pushed towards the text, the steps
/// its tail fades in, and how far the track under it steps back.
const BEAM_LENGTH: f32 = 72.0;
const BEAM_GAP: f32 = 150.0;
const BEAM_SPEED: f64 = 150.0;
const BEAM_LIFT: f32 = 0.35;
const BEAM_LEVELS: usize = 8;
const BEAM_TRACK: f32 = 0.38;

/// What a card writes, worked out once per flow: the names cut to their
/// card, as `_prepareLabels` does.
pub struct Labels {
    pub label: String,
    pub sub: String,
    /// A state's dot: its colour and whether it is hollow.
    pub mark: Option<(Color32, bool)>,
}

/// A card's labels, cut in the middle as `truncateMiddle` cuts them;
/// without the states' marks (`marks`, false in a build), the name has
/// their room.
pub fn labels(ctx: &egui::Context, f: &FlowResponse, p: &Palette, marks: bool) -> (Vec<Labels>, Vec<Labels>) {
    let width = |s: &str, font: &FontId| ctx.fonts_mut(|fo| fo.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x);
    let name_font = canvas_mono(12.0, 500);
    let sub_font = canvas_sans(12.0, 400);
    let nodes = f
        .nodes
        .iter()
        .map(|n| {
            if n.kind == "recipe" {
                let font = canvas_sans(RECIPE_FONT, 500);
                let label = truncate_middle(&recipe_label(n), n.w as f32 - RECIPE_TEXT_X - 12.0, |s| width(s, &font));
                return Labels { label, sub: String::new(), mark: None };
            }
            let mark = state_mark(p, &n.state).filter(|_| marks);
            let room = n.w as f32 - CARD_TEXT_X - if mark.is_some() { 28.0 } else { 14.0 };
            let name = if n.name.is_empty() { &n.id } else { &n.name };
            Labels {
                label: truncate_middle(name, room, |s| width(s, &name_font)),
                sub: if n.sub_type.is_empty() { String::new() } else { truncate(&n.sub_type, room, |s| width(s, &sub_font)) },
                mark,
            }
        })
        .collect();
    let by_id: HashMap<&str, &FlowNode> = f.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let proxies = f
        .proxies
        .iter()
        .map(|x| {
            let of = by_id.get(x.of.as_str());
            let name = of.map_or(x.of.as_str(), |n| if n.name.is_empty() { &n.id } else { &n.name });
            let home = of.and_then(|n| f.zones.iter().find(|z| z.id == n.zone));
            let where_ = match home {
                Some(z) if !z.name.is_empty() || !z.id.is_empty() => format!("{} {}", tr("in", "dans"), if z.name.is_empty() { &z.id } else { &z.name }),
                _ => tr("in the default zone", "dans la zone par défaut").to_string(),
            };
            Labels {
                label: truncate_middle(name, x.w as f32 - CARD_TEXT_X - 14.0, |s| width(s, &name_font)),
                sub: truncate(&where_, x.w as f32 - CARD_TEXT_X - 28.0, |s| width(s, &sub_font)),
                mark: None,
            }
        })
        .collect();
    (nodes, proxies)
}

/// STATE_MARKS.
fn state_mark(p: &Palette, state: &str) -> Option<(Color32, bool)> {
    match state {
        "out_of_date" => Some((p.warn, false)),
        "failed" => Some((p.danger, false)),
        "empty" => Some((p.text_faint, true)),
        _ => None,
    }
}

/// `recipeLabel`.
fn recipe_label(n: &FlowNode) -> String {
    if !n.operation.is_empty() {
        return n.operation.clone();
    }
    if n.sub_type.is_empty() {
        return if n.name.is_empty() { n.id.clone() } else { n.name.clone() };
    }
    n.sub_type.trim_end_matches("_query").replace('_', " ")
}

/// `truncate`: the end cut, with an ellipsis.
pub fn truncate(s: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    if s.is_empty() || width(s) <= room {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let t: String = chars[..mid].iter().collect::<String>() + "…";
        if width(&t) <= room { lo = mid } else { hi = mid - 1 }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// `truncateMiddle`: both ends kept, the tail first, which tells apart names
/// sharing their beginning.
pub(crate) fn truncate_middle(s: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    if s.is_empty() || width(s) <= room {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut head, mut tail) = (0, 0);
    loop {
        let grow = if tail <= head { (head, tail + 1) } else { (head + 1, tail) };
        if grow.0 + grow.1 >= chars.len() {
            break;
        }
        let t: String = chars[..grow.0].iter().chain(['…'].iter()).chain(chars[chars.len() - grow.1..].iter()).collect();
        if width(&t) > room {
            break;
        }
        (head, tail) = grow;
    }
    if head + tail == 0 {
        return truncate(s, room, width);
    }
    chars[..head].iter().chain(['…'].iter()).chain(chars[chars.len() - tail..].iter()).collect()
}

/// What is asked of a paint.
pub struct Scene<'a> {
    pub flow: &'a FlowResponse,
    pub labels: &'a [Labels],
    pub proxy_labels: &'a [Labels],
    pub view: View,
    pub rect: Rect,
    pub selected: Option<usize>,
    /// The selection of several (`multi`), drawn as selected.
    pub multi: &'a [String],
    pub hover: Option<usize>,
    /// The proxy under the pointer, by index: drawn hovered, its object not.
    pub hover_proxy: Option<usize>,
    /// What is lit: the selection's lineage. The rest steps back.
    pub matches: Option<&'a HashSet<String>>,
    /// The zone in the zone panel (`zoneSel`): framed in the accent, and
    /// `matches` its lineage, answered on the map (`keepMap`).
    pub zone_sel: &'a [String],
    /// What the window's builds are writing now: BUILDING_MARK, the accent.
    pub building: &'a HashSet<String>,
    /// What a removal would delete, and what would be left reading it.
    pub going: &'a HashSet<String>,
    pub breaking: &'a HashSet<String>,
    /// `setCoverage`: built by an active scenario (`true`), or by none while
    /// a recipe writes it.
    pub coverage: Option<&'a HashMap<String, bool>>,
    /// `setHeat`: how long each object takes, 0..1 against the slowest.
    pub heat: Option<&'a HashMap<String, f32>>,
    /// `setDiff`: born here (`true`) or changed; what is not in it recedes.
    pub diff: Option<&'a HashMap<String, bool>>,
    /// While a new layout settles (settle.rs): how much of each thing shows.
    pub fades: Option<&'a super::settle::Fades>,
    /// A zone's box grown to hold what the composer proposes (`zoneGrown`).
    pub grown: Option<(&'a str, [f64; 4])>,
    /// The zone under the pointer (`hoverZone`), by index, and whether the
    /// pointer is over zones rather than objects (`zoneMode`).
    pub hover_zone: Option<usize>,
    pub zone_mode: bool,
    /// What draws itself (wave.rs), and what the pointer previews: the
    /// card's lineage in the flow, the zone's on the map.
    pub wave: Option<&'a super::wave::Plan>,
    pub preview: Option<&'a HashSet<String>>,
    /// `setJobStates`: the flow drawn as one build's progress.
    pub job: Option<&'a JobStates>,
    /// The names given to the lanes' colours in this project (`laneName`),
    /// and the lane being renamed, drawn without its name (`editLane`).
    pub lane_names: &'a HashMap<String, String>,
    pub lane_edit: Option<usize>,
}

impl Scene<'_> {
    fn lit(&self, id: &str) -> bool {
        self.matches.is_none_or(|m| m.contains(id))
    }

    /// `_nodeLit`: what the card under the pointer lights.
    fn node_lit(&self) -> Option<&HashSet<String>> {
        self.preview.filter(|_| !self.zone_mode && self.matches.is_none())
    }

    /// `_zoneLit`: what the map answers with, a zone's lineage asked for or
    /// the one the zone under the pointer previews.
    fn zone_lit(&self) -> Option<&HashSet<String>> {
        match self.matches {
            Some(m) => (!self.zone_sel.is_empty()).then_some(m),
            None => self.preview.filter(|_| self.zone_mode),
        }
    }

    /// Where an object has got to in the build on screen; what the build
    /// does not place is not reached yet.
    fn step(&self, id: &str) -> Option<Step> {
        self.job.map(|j| j.nodes.get(id).copied().unwrap_or(Step::Waiting))
    }

    /// `_fade`: of a card, a proxy or a zone, by index.
    fn fade(&self, of: impl Fn(&super::settle::Fades) -> &Vec<f32>, i: usize) -> f32 {
        self.fades.and_then(|f| of(f).get(i)).copied().unwrap_or(1.0)
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// How long text stays scaled after the zoom last moved.
const ZOOM_REST_S: f64 = 0.15;

/// Whether the zoom moved within `ZOOM_REST_S`, noted for `text` on this
/// frame; once it rests, a frame more draws the text at its size.
fn note_zoom(painter: &egui::Painter, zoom: f32, now: f64) {
    let ctx = painter.ctx();
    let id = egui::Id::unique("canvas-zoom");
    let (last, at, _) = ctx.data(|d| d.get_temp::<(f32, f64, bool)>(id)).unwrap_or((zoom, f64::NEG_INFINITY, false));
    let at = if last == zoom { at } else { now };
    let moving = now - at < ZOOM_REST_S;
    if moving {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(ZOOM_REST_S - (now - at)));
    }
    ctx.data_mut(|d| d.insert_temp(id, (zoom, at, moving)));
}

/// The size text is laid out at for `size`, and the scale that brings it to
/// `size`. While the zoom moves, the nearest half pixel — each size laid out
/// is glyphs in the font atlas — scaled after tessellation, as the page's
/// canvas scales a 12 px name by the zoom: the name grows with its card,
/// where laid out at each half pixel it grew in steps (±2 % of its width).
/// At rest, its own size, crisp.
fn laid(painter: &egui::Painter, size: f32) -> (f32, f32) {
    let moving = painter.ctx().data(|d| d.get_temp::<(f32, f64, bool)>(egui::Id::unique("canvas-zoom"))).is_some_and(|z| z.2);
    let at = if moving { (size * 2.0).round().max(1.0) / 2.0 } else { size };
    (at, size / at)
}

/// `g` with its top left at `at`, scaled by `k` from there; the shape sits
/// on the pixel nearest, so that the tessellator's rounding moves nothing,
/// and the scale puts it where it goes, between pixels if need be.
fn put(painter: &egui::Painter, at: Pos2, g: std::sync::Arc<egui::Galley>, color: Color32, k: f32) {
    if k == 1.0 {
        painter.galley(at, g, color);
        return;
    }
    let ppp = painter.ctx().pixels_per_point();
    let snapped = (at * ppp).round() / ppp;
    let idx = painter.add(egui::epaint::TextShape::new(snapped, g, color));
    let t = egui::emath::TSTransform::new(at.to_vec2() - snapped.to_vec2() * k, k);
    painter.ctx().graphics_mut(|gr| gr.entry(painter.layer_id()).mutate_shape(idx, |c| c.transform_after_tessellation = t));
}

/// Text placed by its baseline, as the canvas places it.
fn text(painter: &egui::Painter, x: f32, baseline: f32, s: &str, font: FontId, color: Color32, spacing: f32) {
    if font.size < 0.5 || s.is_empty() {
        return;
    }
    let (size, k) = laid(painter, font.size);
    let mut job = egui::text::LayoutJob::default();
    job.append(s, 0.0, egui::TextFormat { font_id: FontId::new(size, font.family), color, extra_letter_spacing: spacing / k, ..Default::default() });
    let g = painter.layout_job(job);
    let ascent = g.rows.first().and_then(|r| r.glyphs.first()).map_or(g.size().y * 0.8, |gl| gl.pos.y);
    put(painter, pos2(x, baseline - ascent * k), g, color, k);
}

/// Text centred on `mid` vertically, as `textBaseline = "middle"` does: the
/// middle of the em box.
fn text_mid(painter: &egui::Painter, x: f32, mid: f32, s: &str, font: FontId, color: Color32) {
    if font.size < 0.5 || s.is_empty() {
        return;
    }
    let (size, k) = laid(painter, font.size);
    let g = painter.layout_no_wrap(s.to_string(), FontId::new(size, font.family), color);
    let Some(gl) = g.rows.first().and_then(|r| r.glyphs.first()) else { return };
    let descent = gl.font_height - gl.font_ascent;
    let baseline = mid + (gl.font_ascent - descent) / 2.0 * k;
    let top = gl.pos.y * k;
    put(painter, pos2(x, baseline - top), g, color, k);
}

pub fn paint(painter: &egui::Painter, p: &Palette, s: &Scene) {
    let f = s.flow;
    painter.rect_filled(s.rect, 0.0, p.bg);
    if f.nodes.is_empty() {
        return;
    }
    ground(painter, p, s.view, s.rect);
    let now = painter.ctx().input(|i| i.time);
    note_zoom(painter, s.view.zoom, now);
    // `_flowAmount`: how much of the flow is shown rather than the map.
    // A lineage is a question about objects: answered on the flow, not the map.
    let target = if f.zones.len() < 2 || (s.matches.is_some() && s.zone_sel.is_empty()) { 1.0 } else { ((s.view.zoom - ZONE_MAP) / FADE).clamp(0.0, 1.0) };
    let amount = shown_amount(painter, target, now);
    if s.wave.is_some_and(|w| w.live(now)) {
        painter.ctx().request_repaint();
    }
    let label = (amount * 2.0).clamp(0.0, 1.0);
    let content = (amount * 2.0 - 1.0).clamp(0.0, 1.0);

    zone_links(painter, p, s, now);
    if !f.zones.is_empty() {
        zones(painter, p, s, label);
    }
    let mut labelled = true;
    if content > 0.0 {
        edges(painter, p, s, content, now);
        if s.view.zoom < SIMPLE {
            nodes_simple(painter, p, s, content);
            labelled = false;
        } else {
            labelled = nodes(painter, p, s, content);
        }
    }
    if !labelled || content < 1.0 {
        name_chips(painter, p, s);
    }
    lanes(painter, p, s, label);
}

/// `_shownAmount`: `_flowAmount` as it is painted. The zoom moves it a
/// little at a time and is followed frame by frame; a lineage moves it all
/// at once, and that step is eased over LOD_STEP_MS from wherever the last
/// one had got to.
fn shown_amount(painter: &egui::Painter, target: f32, now: f64) -> f32 {
    let ctx = painter.ctx();
    let id = painter.layer_id().id.with("flow-amount");
    let kept = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id)).filter(|_| !kit::still());
    // Under reduced motion the step is taken at once.
    let Some((mut from, mut to, mut at)) = kept else {
        ctx.data_mut(|d| d.insert_temp(id, (target, target, now)));
        return target;
    };
    let mut t = ((now - at) / LOD_STEP_S).clamp(0.0, 1.0) as f32;
    let shown = if t >= 1.0 && (target - to).abs() < 0.3 {
        (from, to) = (target, target);
        target
    } else {
        if t >= 1.0 {
            (from, at, t) = (to, now, 0.0);
        }
        to = target;
        ctx.request_repaint();
        from + (to - from) * (1.0 - (1.0 - t).powi(3))
    };
    ctx.data_mut(|d| d.insert_temp(id, (from, to, at)));
    shown
}

/// LANE.
pub(crate) const LANE_FONT: f32 = 11.0;
const LANE_TRACK: f32 = 0.06;
const LANE_COUNT_GAP: f32 = 12.0;
pub(crate) const LANE_ABOVE: f32 = 26.0;
pub(crate) const LANE_STICK: f32 = 12.0;
pub(crate) const LANE_MIN_W: f32 = 180.0;
pub(crate) const LANE_GAP: f32 = 16.0;
/// `--topbar-h`: where the canvas's own top is in sight.
pub(crate) const TOP_INSET: f32 = 47.0;

/// `_drawLanes`: a header per lane, in screen pixels — its colour, its name
/// in small capitals and how many zones it holds — kept at the top of the
/// window while the lane runs under it, on a ground of its own once held.
fn lanes(painter: &egui::Painter, p: &Palette, s: &Scene, label_amount: f32) {
    let f = s.flow;
    if f.lanes.is_empty() {
        return;
    }
    let z = s.view.zoom;
    let (ox, oy) = (s.view.offset.x, s.view.offset.y);
    let head = f.zones.iter().filter(|b| !b.empty).map(|b| b.y as f32).fold(f32::INFINITY, f32::min);
    let head = if head.is_finite() { head } else { 0.0 };
    // `_zoneLabelBand`: the names above the boxes, which a header clears.
    let band = label_amount * ZONE_LABEL_SIZE.max(ZONE_LABEL_MIN_PX / z) * 1.6 * z;
    let top = s.rect.top() + TOP_INSET + LANE_STICK;
    let mut hits = vec![];
    for (i, lane) in f.lanes.iter().enumerate() {
        let x = lane.x as f32 * z + ox;
        let w = match f.lanes.get(i + 1) {
            Some(next) => next.x as f32 * z + ox - x - LANE_GAP,
            None => (lane.w as f32 * z).max(LANE_MIN_W),
        };
        let natural = (lane.y as f32 + head) * z + oy - LANE_ABOVE - band;
        let bottom = (lane.y as f32 + lane.h as f32) * z + oy - LANE_ABOVE;
        let y = natural.max(top + LANE_FONT).min(bottom);
        if x + w < s.rect.left() || x > s.rect.right() || y < s.rect.top() + TOP_INSET || y > s.rect.bottom() + LANE_FONT {
            continue;
        }
        let held = ((y - natural) / 8.0).clamp(0.0, 1.0);
        let editing = s.lane_edit == Some(i);
        lane_header(painter, p, x, y, w, held, &lane_label(s.lane_names, &lane.name, lane.index, &lane.color), lane.zones, &lane.color, editing);
        // `_laneHits`: where a double-click renames the lane.
        let mid = y - LANE_FONT * 0.36;
        hits.push((i, Rect::from_min_size(pos2(x, mid - LANE_FONT * 0.5 - 8.0), vec2(w, LANE_FONT + 16.0))));
    }
    painter.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(LANE_HITS), hits));
}

const LANE_HITS: &str = "lane-hits";

/// `_laneAt`: the lane whose header is at `pos`, and its header's box, as
/// last painted.
pub(crate) fn lane_at(ctx: &egui::Context, pos: Pos2) -> Option<(usize, Rect)> {
    let hits: Vec<(usize, Rect)> = ctx.data(|d| d.get_temp(egui::Id::unique(LANE_HITS))).unwrap_or_default();
    hits.into_iter().find(|(_, r)| pos.x >= r.left() - 4.0 && pos.x <= r.right() && pos.y >= r.top() && pos.y <= r.bottom())
}

/// The header of lane `index` as last painted, while it is on screen.
pub(crate) fn lane_hit(ctx: &egui::Context, index: usize) -> Option<Rect> {
    let hits: Vec<(usize, Rect)> = ctx.data(|d| d.get_temp(egui::Id::unique(LANE_HITS))).unwrap_or_default();
    hits.into_iter().find(|(i, _)| *i == index).map(|(_, r)| r)
}

/// `laneName`: the name given to the lane's colour in this project, or the
/// word its zones' names start with, or its place.
pub(crate) fn lane_label(names: &HashMap<String, String>, name: &str, index: usize, color: &str) -> String {
    match names.get(&color.to_lowercase()) {
        Some(given) => given.clone(),
        None if name.is_empty() => format!("{} {}", tr("Step", "Étape"), index + 1),
        None => name.to_string(),
    }
}

/// `paintLaneHeader`: a lane's dot, name and count on `y`, standing on a
/// pill as far as it is `held` under the top bar; only the dot while its
/// name is being edited.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lane_header(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, held: f32, label: &str, count: usize, color: &str, editing: bool) {
    let font = mono(LANE_FONT, 500);
    let spacing = LANE_FONT * LANE_TRACK;
    let measure = |t: &str| {
        let mut job = egui::text::LayoutJob::default();
        job.append(t, 0.0, egui::TextFormat { font_id: font.clone(), extra_letter_spacing: spacing, ..Default::default() });
        painter.layout_job(job).size().x
    };
    let mid = y - LANE_FONT * 0.36;
    let dot = 6.0;
    let tx = x + dot + 8.0;
    let room = w - (tx - x);
    let upper = label.to_uppercase();
    let count = count.to_string();
    let count_w = measure(&count);
    let mut name = truncate(&upper, room - count_w - LANE_COUNT_GAP, &measure);
    let counted = name == upper;
    if !counted {
        name = truncate(&upper, room, &measure);
    }
    let name_w = measure(&name);
    if held > 0.0 && !editing {
        let end = tx + name_w + if counted { LANE_COUNT_GAP + count_w } else { 0.0 } + 10.0;
        let h = LANE_FONT + 16.0;
        let r = Rect::from_min_max(pos2(x - 10.0, mid - h / 2.0), pos2(end, mid + h / 2.0));
        painter.rect(r, 7.0, p.bg_elevated.gamma_multiply(held), Stroke::new(1.0, p.border.gamma_multiply(held)), egui::StrokeKind::Middle);
    }
    let c = hex(color).unwrap_or(p.text_faint);
    painter.rect_filled(Rect::from_min_size(pos2(x, mid - dot / 2.0), vec2(dot, dot)), 1.5, c);
    if editing {
        return;
    }
    text(painter, tx, y, &name, font.clone(), p.text_dim, spacing);
    if counted {
        text(painter, tx + name_w + LANE_COUNT_GAP, y, &count, font, p.text_faint, spacing);
    }
}

/// `paintGround`: a grid of dots anchored to the flow, kept between 14 and 28
/// pixels apart, every other dot fading in over the first half of the octave.
pub(crate) fn ground(painter: &egui::Painter, p: &Palette, view: View, rect: Rect) {
    let mut step = GROUND_STEP;
    while step * view.zoom < GROUND_MIN_PX {
        step *= 2.0;
    }
    while step * view.zoom >= GROUND_MIN_PX * 2.0 {
        step /= 2.0;
    }
    let px = step * view.zoom;
    let fade = (((px - GROUND_MIN_PX) / (GROUND_MIN_PX / 2.0)).clamp(0.0, 1.0) * 16.0).round() / 16.0;
    let period = px * 2.0;
    let strong = p.text_faint.gamma_multiply(GROUND_ALPHA);
    let weak = p.text_faint.gamma_multiply(GROUND_ALPHA * fade);
    // The tile's first dot sits a quarter period in from the offset.
    let x0 = view.offset.x - period / 4.0 + period / 4.0;
    let y0 = view.offset.y - period / 4.0 + period / 4.0;
    let start = |o: f32, edge: f32| o - ((o - edge) / period).ceil() * period;
    let (sx, sy) = (start(x0, rect.left()), start(y0, rect.top()));
    let mut y = sy;
    let mut dots = Vec::new();
    while y < rect.bottom() + period {
        let mut x = sx;
        while x < rect.right() + period {
            dots.push(Shape::circle_filled(pos2(x, y), 1.0, strong));
            if fade > 0.0 {
                for (dx, dy) in [(px, 0.0), (0.0, px), (px, px)] {
                    dots.push(Shape::circle_filled(pos2(x + dx, y + dy), 1.0, weak));
                }
            }
            x += period;
        }
        y += period;
    }
    painter.extend(dots);
}

/// `zoneLinkCurves`: every bend an S, horizontal between columns, vertical
/// between two boxes of one column.
fn zone_link_path(pts: &[Pos2]) -> Vec<[Pos2; 4]> {
    let vertical = (pts[pts.len() - 1].x - pts[0].x).abs() < 1.0;
    pts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            if vertical {
                let my = (a.y + b.y) / 2.0;
                [a, pos2(a.x, my), pos2(b.x, my), b]
            } else {
                let mx = (a.x + b.x) / 2.0;
                [a, pos2(mx, a.y), pos2(mx, b.y), b]
            }
        })
        .collect()
}

fn to_screen(view: View, pts: &[Point]) -> Vec<Pos2> {
    pts.iter().map(|q| view.to_screen(q.x, q.y)).collect()
}

fn visible(pts: &[Pos2], rect: Rect) -> bool {
    Rect::from_points(pts).expand(2.0).intersects(rect)
}

fn curves(painter: &egui::Painter, segs: Vec<[Pos2; 4]>, stroke: Stroke) {
    for c in segs {
        painter.add(CubicBezierShape::from_points_stroke(c, false, Color32::TRANSPARENT, stroke));
    }
}

/// A canvas's horizontal gradient filling `r` rounded by `radius`, as
/// clipped to it, between `from` and `to`: `stops` are (x, colour), held
/// at the first and the last beyond them. One mesh of columns, closer
/// together where the corners bend.
fn wash(painter: &egui::Painter, r: Rect, radius: f32, from: f32, to: f32, stops: &[(f32, Color32)]) {
    let (from, to) = (from.max(r.left()), to.min(r.right()));
    if to <= from {
        return;
    }
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let mut xs = vec![from, to];
    xs.extend(stops.iter().map(|s| s.0).filter(|&x| x > from && x < to));
    for edge in [r.left(), r.right() - radius] {
        xs.extend((0..=8).map(|k| edge + radius * k as f32 / 8.0).filter(|&x| x > from && x < to));
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    let colour = |x: f32| {
        let i = stops.iter().position(|s| s.0 > x).unwrap_or(stops.len());
        match i {
            0 => stops[0].1,
            i if i == stops.len() => stops[i - 1].1,
            i => {
                let (a, b) = (stops[i - 1], stops[i]);
                a.1.lerp_to_gamma(b.1, (x - a.0) / (b.0 - a.0))
            }
        }
    };
    let mut mesh = egui::Mesh::default();
    for (k, &x) in xs.iter().enumerate() {
        let d = (x - r.left()).min(r.right() - x).max(0.0);
        let inset = if d < radius { radius - (radius * radius - (radius - d) * (radius - d)).max(0.0).sqrt() } else { 0.0 };
        let c = colour(x);
        mesh.colored_vertex(pos2(x, r.top() + inset), c);
        mesh.colored_vertex(pos2(x, r.bottom() - inset), c);
        if k > 0 {
            let v = (k * 2) as u32;
            mesh.add_triangle(v - 2, v - 1, v);
            mesh.add_triangle(v - 1, v + 1, v);
        }
    }
    painter.add(mesh);
}

/// The band crossing a card or a zone while it is being written: half
/// its width, out of nothing into `peak` of the accent and back, once
/// every JOB_SWEEP_S.
fn sweep(painter: &egui::Painter, p: &Palette, r: Rect, radius: f32, peak: f32, now: f64) {
    // No band under reduced motion: the accent border alone says it.
    if kit::still() {
        return;
    }
    let t = (now / JOB_SWEEP_S).fract() as f32;
    let band = r.width() * 0.5;
    let head = r.left() - band + (r.width() + band * 2.0) * t;
    let (clear, lit) = (p.accent.gamma_multiply(0.0), p.accent.gamma_multiply(peak));
    wash(painter, r, radius, head - band, head, &[(head - band, clear), (head - band * 0.3, lit), (head, clear)]);
    painter.ctx().request_repaint();
}

/// `_drawBeams`: the streaks of BEAM down a route, a polyline in screen
/// pixels, `width` wide — every route on the same phase, so that the whole
/// set moves as one. Each streak is LEVELS pieces, from the accent fading
/// in at its tail to the accent pushed towards the text at its head.
fn beams(painter: &egui::Painter, p: &Palette, pts: &[Pos2], width: f32, alpha: f32, now: f64) {
    let mut at = vec![0.0f32];
    for w in pts.windows(2) {
        at.push(at[at.len() - 1] + w[0].distance(w[1]));
    }
    let total = at[at.len() - 1];
    let period = BEAM_LENGTH + BEAM_GAP;
    // Where the pattern stands at the route's start: a streak's tail is
    // wherever start + distance is a whole number of periods.
    let start = (-(now * BEAM_SPEED)).rem_euclid(period as f64) as f32;
    let bright = mix(p.accent, p.text, BEAM_LIFT);
    let piece = BEAM_LENGTH / BEAM_LEVELS as f32;
    let mut d = ((start - BEAM_LENGTH) / period).ceil() * period - start;
    while d < total {
        for i in 0..BEAM_LEVELS {
            let (a, b) = ((d + piece * i as f32).max(0.0), (d + piece * (i + 1) as f32).min(total));
            if b <= a {
                continue;
            }
            let f = (i + 1) as f32 / BEAM_LEVELS as f32;
            let c = mix(p.accent, bright, f * f).gamma_multiply((0.12 + 0.88 * f) * alpha);
            painter.add(Shape::line(stretch(pts, &at, a, b), Stroke::new(width, c)));
        }
        d += period;
    }
    painter.ctx().request_repaint();
}

/// The part of a polyline between two distances along it.
fn stretch(pts: &[Pos2], at: &[f32], a: f32, b: f32) -> Vec<Pos2> {
    let point = |d: f32| {
        let k = at.partition_point(|&x| x <= d).clamp(1, at.len() - 1);
        let span = at[k] - at[k - 1];
        pts[k - 1] + (pts[k] - pts[k - 1]) * if span > 0.0 { (d - at[k - 1]) / span } else { 0.0 }
    };
    let mut out = vec![point(a)];
    out.extend((0..pts.len()).filter(|&k| at[k] > a && at[k] < b).map(|k| pts[k]));
    out.push(point(b));
    out
}

/// `_drawZoneLinks`, at rest: firm while there are few, receding with the
/// square root of their number past ten. What a lineage passes through is
/// lit, drawn by its wave; on the map, the zone under the pointer lights
/// what it touches when it previews nothing.
fn zone_links(painter: &egui::Painter, p: &Palette, s: &Scene, now: f64) {
    let count = s.flow.zone_links.len() as f32;
    if count == 0.0 {
        return;
    }
    let rest = if count <= LINK_DENSE { LINK_MAX } else { (LINK_MAX * (LINK_DENSE / count).sqrt()).clamp(LINK_MIN, LINK_MAX) };
    let width = if count <= LINK_DENSE { 1.5 } else { 1.0 };
    // `_litZonePairs`: the links a lineage passes through, by the
    // dependencies that cross between zones.
    let zone_of: HashMap<&str, &str> = s.flow.nodes.iter().map(|n| (n.id.as_str(), n.zone.as_str())).collect();
    let set = s.matches.or(s.zone_lit());
    let focus = s.selected.map(|i| s.flow.nodes[i].id.as_str());
    let pairs: Option<HashSet<(&str, &str)>> = (set.is_some() || focus.is_some()).then(|| {
        s.flow
            .edges
            .iter()
            .filter(|e| e.cross)
            .filter(|e| match set {
                Some(m) => m.contains(&e.from) && m.contains(&e.to),
                None => focus.is_some_and(|f| f == e.from || f == e.to),
            })
            .filter_map(|e| Some((*zone_of.get(e.from.as_str())?, *zone_of.get(e.to.as_str())?)))
            .collect()
    });
    let pointed = s.hover_zone.filter(|_| pairs.is_none() && s.zone_mode).map(|i| s.flow.zones[i].id.as_str());
    let (mut lit, mut growing) = (vec![], vec![]);
    let faded = Stroke::new(width, p.edge.gamma_multiply(0.22));
    // In a build the links answer what the edges do, one level up: the
    // front has reached this box, is crossing into that one, or has not
    // come this way yet.
    let zone_step = |id: &str| s.job.and_then(|j| j.zones.get(id)).map(|z| z.2);
    let mut running = vec![];
    for l in &s.flow.zone_links {
        if l.points.len() < 2 {
            continue;
        }
        let pts = to_screen(s.view, &l.points);
        if !visible(&pts, s.rect) {
            continue;
        }
        let on = pairs.as_ref().is_some_and(|on| on.contains(&(l.from.as_str(), l.to.as_str()))) || pointed.is_some_and(|z| z == l.from || z == l.to);
        let segs = zone_link_path(&pts);
        if s.job.is_some() {
            let away = (pairs.is_some() || pointed.is_some()) && !on;
            let step = match (zone_step(&l.from), zone_step(&l.to)) {
                (_, Some(Step::Failed)) => Step::Failed,
                (_, Some(Step::Running)) => Step::Running,
                (Some(Step::Done), Some(Step::Done)) => Step::Done,
                _ => Step::Waiting,
            };
            match step {
                Step::Waiting => curves(painter, segs, Stroke::new(1.6, p.edge_dim.gamma_multiply(0.3))),
                Step::Done | Step::Failed => {
                    let c = if step == Step::Done { p.ok } else { p.danger };
                    curves(painter, segs, Stroke::new(1.9, c.gamma_multiply(if away { 0.22 } else { 1.0 })));
                }
                // Under reduced motion no light runs: the link is lit, still.
                Step::Running if kit::still() => curves(painter, segs, Stroke::new(2.0, p.accent.gamma_multiply(if away { 0.22 } else { 1.0 }))),
                Step::Running => {
                    running.push(super::wave::part(&segs, 1.0, false));
                    curves(painter, segs, Stroke::new(2.0, p.accent.gamma_multiply(BEAM_TRACK)));
                }
            }
            continue;
        }
        if on && let Some(w) = s.wave.filter(|_| pairs.is_some()) {
            // Ahead of the wave the link keeps the look of those it does not
            // take; the wave draws over it.
            let (t, rev) = w.link(&l.from, &l.to, now);
            if t < 1.0 {
                if t > 0.0 {
                    growing.push(super::wave::part(&segs, t, rev));
                }
                curves(painter, segs, faded);
                continue;
            }
        }
        match on {
            true => lit.push(segs),
            false if pairs.is_some() || pointed.is_some() => curves(painter, segs, faded),
            false => curves(painter, segs, Stroke::new(width, p.edge.gamma_multiply(rest))),
        }
    }
    for segs in lit {
        curves(painter, segs, Stroke::new(2.0, p.accent));
    }
    for pts in growing {
        painter.add(Shape::line(pts, Stroke::new(2.0, p.accent)));
    }
    for pts in running {
        beams(painter, p, &pts, 2.0, 1.0, now);
    }
}

fn zone_name(z: &ZoneBox) -> &str {
    if !z.name.is_empty() {
        &z.name
    } else if !z.id.is_empty() {
        &z.id
    } else {
        tr("Default zone", "Zone par défaut")
    }
}

/// `zoneHoldParts`.
fn hold_parts(z: &ZoneBox, short: bool) -> Vec<String> {
    if z.empty {
        return vec![tr("empty zone", "zone vide").into()];
    }
    let mut out = vec![];
    for (n, word, abbr) in [(z.datasets, "dataset", "ds"), (z.recipes, "script", "scr"), (z.others, tr("object", "objet"), "obj")] {
        if n > 0 {
            let w = if short { abbr.to_string() } else if n > 1 { format!("{word}s") } else { word.to_string() };
            out.push(format!("{n} {w}"));
        }
    }
    out
}

/// Measured at 12 px and scaled: the canvas faces are unhinted, their
/// widths in proportion to their size, and a measure at the zoom's size
/// drew glyphs into the atlas at every size the zoom went through.
fn width_of(painter: &egui::Painter, s: &str, font: &FontId) -> f32 {
    painter.layout_no_wrap(s.to_string(), FontId::new(12.0, font.family.clone()), Color32::WHITE).size().x * font.size / 12.0
}

/// `_drawZones`: boxes on `--shadow-lg`, their body turning to the panel's
/// colour as the cards fade, the name above the box sliding into it, and
/// what the zone holds once its objects are gone.
fn zones(painter: &egui::Painter, p: &Palette, s: &Scene, label_amount: f32) {
    let f = s.flow;
    let z = s.view.zoom;
    let mut heights: Vec<f32> = f.zones.iter().map(|b| b.h as f32 * z).collect();
    heights.sort_by(f32::total_cmp);
    let shortest = heights.get((heights.len() as f32 * 0.2) as usize).copied().unwrap_or(f32::INFINITY);
    let radius = ZONE_RADIUS.max(ZONE_RADIUS_MIN_PX.min(shortest * ZONE_RADIUS_SHARE) / z);
    let mut title_px = TITLE_PX.min(TITLE_FLOOR_PX.max(shortest * HELD_SHARE));
    // `zoneTitleCeiling`: the largest size, in flow units, at which a name
    // fits its box. Measured at a text size, as the canvas measures it: the
    // canvas leaves Inter's optical size at its default, where a 100 px
    // measurement here would take the display cut.
    let em_font = canvas_sans(13.0, TITLE_WEIGHT);
    let ceiling = f
        .zones
        .iter()
        .filter_map(|b| {
            let em = width_of(painter, zone_name(b), &em_font) / 13.0;
            (em > 0.0).then(|| b.w as f32 * 0.8 / em)
        })
        .fold(f32::INFINITY, f32::min);
    if ceiling.is_finite() {
        title_px = (title_px * TITLE_FLOOR_SHARE).max(title_px.min(ceiling * z));
    }
    let macro_ = 1.0 - label_amount;
    let body = mix(mix(p.bg, p.text, ZONE_WASH), p.bg_panel, macro_);
    let r_px = radius * z;
    let cr = CornerRadius::same(r_px.round().min(255.0) as u8);

    // A lineage asked about a zone, on the map — by a click, or previewed by
    // the pointer resting on one: the zones it reaches keep their strength,
    // the rest recede over ZONE_FADE_MS (`_zoneRecede`).
    let reached: Option<HashSet<&str>> = s.zone_lit().map(|m| f.nodes.iter().filter(|n| m.contains(&n.id)).map(|n| n.zone.as_str()).collect());
    // A box carries a build as a card does, fading in as the cards fade
    // out: pulled back, the boxes are all there is.
    #[allow(clippy::type_complexity)]
    let shown: Vec<(std::borrow::Cow<ZoneBox>, Rect, f32, bool, Option<(usize, usize, Step)>)> = f
        .zones
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            // The box as it is drawn: grown to hold what is being created
            // in it, when that is this one.
            let b = match s.grown {
                Some((id, [x, y, w, h])) if id == b.id => std::borrow::Cow::Owned(ZoneBox { x, y, w, h, ..b.clone() }),
                _ => std::borrow::Cow::Borrowed(b),
            };
            let r = Rect::from_min_size(s.view.to_screen(b.x, b.y), vec2(b.w as f32 * z, b.h as f32 * z));
            let away = reached.as_ref().is_some_and(|r| !r.contains(b.id.as_str()));
            // At once under reduced motion (`_zoneRecede`).
            let dur = if kit::still() { 0.001 } else { ZONE_FADE_S };
            let back = painter.ctx().animate_bool_with_time_and_easing(painter.layer_id().id.with(("zone-recede", &b.id)), away, dur, egui::emath::easing::cubic_out);
            let build = s.job.and_then(|j| j.zones.get(&b.id)).copied().filter(|_| macro_ > 0.0);
            let ghost = if build.is_some_and(|z| z.2 == Step::Waiting) { lerp(1.0, JOB_GHOST, macro_) } else { 1.0 };
            let fade = s.fade(|f| &f.zones, i) * lerp(1.0, lerp(1.0, 0.3, macro_), back) * ghost;
            (fade > 0.0 && r.expand(48.0).intersects(s.rect)).then_some((b, r, fade, s.hover_zone == Some(i), build))
        })
        .collect();
    // `--shadow-lg`, every shadow down before any box.
    let lift: &[(i8, u8, f32)] = if p.dark { &[(1, 3, 0.30), (12, 32, 0.38)] } else { &[(1, 3, 0.05), (12, 32, 0.08)] };
    let tint = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
    for (_, r, fade, ..) in &shown {
        for &(y, blur, a) in lift {
            painter.add(Shadow { offset: [0, y], blur, spread: 0, color: tint.gamma_multiply(a * fade) }.as_shape(*r, cr));
        }
    }
    let border_w = (0.8 * z).max(1.0);
    for (b, r, fade, hovered, build) in &shown {
        painter.rect_filled(*r, cr, body.gamma_multiply(*fade));
        if p.dark {
            // The lit lip of `--shadow-lg`'s inset, along the top edge.
            let lip = Rect::from_min_max(r.min + vec2(r_px, 0.5), pos2(r.right() - r_px, r.top() + 1.5));
            painter.rect_filled(lip, 0.0, Color32::from_white_alpha(13).gamma_multiply(*fade));
        }
        // The share of the zone the build has written, filled from the side
        // the flow runs from: half written looks half written.
        if let Some((done, total, _)) = build.filter(|z| z.0 > 0) {
            let end = r.left() + r.width() * done as f32 / total as f32;
            let edge = (b.w as f32 * 0.12).min(60.0) * z;
            let c = p.ok.gamma_multiply(0.11 * macro_ * fade);
            wash(painter, *r, r_px, r.left(), end, &[(end - edge, c), (end, c.gamma_multiply(0.0))]);
        }
        // A selected zone is drawn as a selected card is: the accent, heavier;
        // the one under the pointer says a click would pick it.
        let border = if s.zone_sel.contains(&b.id) {
            Stroke::new((1.6 * z).max(2.0), p.accent.gamma_multiply(*fade))
        } else {
            Stroke::new(border_w, if *hovered { p.border_strong } else { p.border }.gamma_multiply(*fade))
        };
        if b.empty {
            let pts = vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            painter.extend(Shape::dashed_line(&pts, border, 6.0, 4.0));
        } else {
            painter.rect_stroke(*r, cr, border, egui::StrokeKind::Middle);
        }
        // The build's own border over that one, at the crossfade's strength,
        // and the band crossing it while it is written.
        if let Some((.., step)) = build {
            let live = match step {
                Step::Running => Some(p.accent),
                Step::Failed => Some(p.danger),
                Step::Done => Some(p.ok),
                Step::Waiting => None,
            };
            if let Some(c) = live {
                painter.rect_stroke(*r, cr, Stroke::new((0.8 * z).max(1.6), c.gamma_multiply(fade * macro_)), egui::StrokeKind::Middle);
            }
            if *step == Step::Running {
                sweep(painter, p, *r, r_px, JOB_TINT * 0.6 * macro_ * fade, painter.ctx().input(|i| i.time));
            }
        }
    }

    let label_size = ZONE_LABEL_SIZE.max(ZONE_LABEL_MIN_PX / z);
    for (b, r, fade, _, build) in &shown {
        let (bw, bh) = (b.w as f32, b.h as f32);
        let ratio = bh * z / title_px;
        let held = ((ratio - 1.0 / PACKED_SHARE) / (1.0 / HELD_SHARE - 1.0 / PACKED_SHARE)).clamp(0.0, 1.0);
        let roomy = held >= 1.0;
        let own = title_px.min(bh * z * PACKED_SHARE);
        if own < TITLE_MIN_PX && label_amount == 0.0 {
            continue;
        }
        // In flow units from here, as the canvas is scaled.
        let size = lerp(own / z, label_size, label_amount);
        let pad = size.min(bw * 0.1).min(bh * 0.2);
        let dot = size * lerp(0.5, 0.42, label_amount);
        let (bx, by) = (b.x as f32, b.y as f32);
        let inside = by + pad + size * 0.85;
        let baseline = lerp(inside, by - size * 0.45, label_amount);
        let title_font = canvas_sans(size * z, TITLE_WEIGHT);
        let name = zone_name(b);
        let mut dot_x = bx + pad;
        if label_amount > 0.0 {
            // Above a box wider than the window, the name stays in sight.
            let left = (ZONE_LABEL_MIN_PX - (s.view.offset.x - s.rect.left())) / z;
            let span = dot * 1.8 + width_of(painter, name, &title_font) / z;
            let stuck = left.clamp(dot_x, dot_x.max(bx + bw - pad - span));
            dot_x = lerp(dot_x, stuck, label_amount);
        }
        let text_x = dot_x + dot * 1.8;
        let sx = |x: f32| x * z + s.view.offset.x;
        let sy = |y: f32| y * z + s.view.offset.y;
        let zc = if b.color.is_empty() { p.text_faint } else { hex(&b.color).unwrap_or(p.text_faint) };
        let dot_rect = Rect::from_min_size(pos2(sx(dot_x), sy(baseline - dot)), vec2(dot * z, dot * z));
        painter.rect_filled(dot_rect, dot * z / 3.0, zc.gamma_multiply(*fade));
        let color = if label_amount > 0.5 { p.text_dim } else { p.text }.gamma_multiply(*fade);
        let room = (bx + bw - pad - text_x) * z;
        let title = truncate(name, room, |t| width_of(painter, t, &title_font));
        text(painter, sx(text_x), sy(baseline), &title, title_font, color, -size * z * 0.01);
        let _ = r;

        if label_amount >= 1.0 {
            continue;
        }
        let sub = size * SUB_RATIO;
        let sub_font = canvas_mono(sub * z, 400);
        let faint = p.text_faint.gamma_multiply((1.0 - label_amount) * fade);
        let first = lerp(baseline + sub * 1.2, (baseline + sub * 1.4).max((baseline + sub * 2.0).min(by + bh - pad.max(sub * 0.6))), held);
        // During a build, how much of the zone is written.
        if let Some((done, total, _)) = build {
            let l = truncate(&format!("{done}/{total} {}", tr("built", "construits")), room, |t| width_of(painter, t, &sub_font));
            text(painter, sx(text_x), sy(first), &l, sub_font, faint, 0.0);
            continue;
        }
        let mut lines = hold_lines(painter, &hold_parts(b, false), room, &sub_font);
        let (mut top, mut step) = (first, 0.0);
        if lines.len() > 1 {
            top = baseline + sub * 1.7;
            step = sub * 1.25;
            if !roomy || top + step * (lines.len() - 1) as f32 + sub * 0.3 > by + bh {
                lines = vec![hold_parts(b, true).join(" · ")];
                top = first;
            }
        }
        for (i, l) in lines.iter().enumerate() {
            let l = truncate(l, room, |t| width_of(painter, t, &sub_font));
            text(painter, sx(text_x), sy(top + step * i as f32), &l, sub_font.clone(), faint, 0.0);
        }
    }
}

/// `holdLines`: parts joined by " · " while they fit, a new line otherwise.
fn hold_lines(painter: &egui::Painter, parts: &[String], room: f32, font: &FontId) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for part in parts {
        if let Some(last) = lines.last_mut() {
            let joined = format!("{last} · {part}");
            if width_of(painter, &joined, font) <= room {
                *last = joined;
                continue;
            }
        }
        lines.push(part.clone());
    }
    lines
}

pub fn hex(c: &str) -> Option<Color32> {
    let h = c.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// `tracePath`: one S per run above LOD.SIMPLE, straight segments below.
fn trace(painter: &egui::Painter, pts: &[Pos2], zoom: f32, stroke: Stroke) {
    if zoom < SIMPLE {
        painter.add(Shape::line(pts.to_vec(), stroke));
        return;
    }
    curves(painter, segments(pts, zoom), stroke);
}

/// `edgeCurves`: tracePath's shape as cubic pieces, straight where it draws
/// them straight.
fn segments(pts: &[Pos2], zoom: f32) -> Vec<[Pos2; 4]> {
    pts.windows(2)
        .map(|w| {
            if zoom < SIMPLE {
                return [w[0], w[0], w[1], w[1]];
            }
            let mx = (w[0].x + w[1].x) / 2.0;
            [w[0], pos2(mx, w[0].y), pos2(mx, w[1].y), w[1]]
        })
        .collect()
}

/// `_drawEdges`, at rest: what crosses between zones is drawn once, as the
/// link between their boxes; a lineage's edges in the accent, the selection's
/// own a little heavier, over everything else receding. A lineage draws
/// itself (see WAVE): what the wave has not reached keeps the receding line,
/// what it is crossing is drawn in part over it. What the card under the
/// pointer lights is drawn the same way, without the rest receding.
fn edges(painter: &egui::Painter, p: &Palette, s: &Scene, alpha: f32, now: f64) {
    if s.job.is_some() {
        return job_edges(painter, p, s, alpha, now);
    }
    let z = s.view.zoom;
    let base = if s.matches.is_some() { p.edge_dim } else { p.edge };
    let shown = s.matches.or(s.node_lit());
    let plain = Stroke::new(0.6f32.max(1.0 / z) * z, base.gamma_multiply(alpha));
    let inside = Stroke::new(1.0f32.max(1.5 / z) * z, p.accent.gamma_multiply(alpha));
    let focused = Stroke::new(1.1f32.max(1.7 / z) * z, p.accent.gamma_multiply(alpha));
    // `_edgeIsFocused`: the selection's edges, or the hovered object's.
    let focus = s.selected.or(s.hover).map(|i| s.flow.nodes[i].id.as_str());
    let proxy_edges = s.flow.proxies.iter().flat_map(|x| x.edges.iter()).map(|e| (e, true));
    let (mut lit, mut top, mut growing) = (vec![], vec![], vec![]);
    for (e, proxy) in s.flow.edges.iter().map(|e| (e, false)).chain(proxy_edges) {
        if e.cross || e.points.len() < 2 {
            continue;
        }
        let pts = to_screen(s.view, &e.points);
        if !visible(&pts, s.rect) {
            continue;
        }
        let on = shown.is_some_and(|m| m.contains(&e.from) && m.contains(&e.to));
        if on && let Some(w) = s.wave {
            let (t, rev) = w.edge(&e.from, &e.to, proxy, now);
            if t >= 1.0 {
                lit.push(pts);
                continue;
            }
            trace(painter, &pts, z, plain);
            if t > 0.0 {
                growing.push(super::wave::part(&segments(&pts, z), t, rev));
            }
            continue;
        }
        if focus.is_some_and(|id| id == e.from || id == e.to) {
            top.push(pts);
        } else if on {
            lit.push(pts);
        } else {
            trace(painter, &pts, z, plain);
        }
    }
    for pts in growing {
        painter.add(Shape::line(pts, inside));
    }
    for pts in lit {
        trace(painter, &pts, z, inside);
    }
    for pts in top {
        trace(painter, &pts, z, focused);
    }
}

/// `_drawJobEdges`: solid behind the build's front, lit and running across
/// it, faint ahead of it. What crosses between zones is the link between
/// their boxes, as everywhere.
fn job_edges(painter: &egui::Painter, p: &Palette, s: &Scene, alpha: f32, now: f64) {
    let z = s.view.zoom;
    let proxy_edges = s.flow.proxies.iter().flat_map(|x| x.edges.iter());
    let (mut written, mut active, mut broken, mut ahead) = (vec![], vec![], vec![], vec![]);
    for e in s.flow.edges.iter().chain(proxy_edges) {
        if e.cross || e.points.len() < 2 {
            continue;
        }
        let pts = to_screen(s.view, &e.points);
        if !visible(&pts, s.rect) {
            continue;
        }
        match (s.step(&e.from), s.step(&e.to)) {
            (_, Some(Step::Failed)) => broken.push(pts),
            (_, Some(Step::Running)) => active.push(pts),
            (Some(Step::Done), Some(Step::Done)) => written.push(pts),
            _ => ahead.push(pts),
        }
    }
    // A width in flow units, as the canvas's, not under 0.7 of it on screen.
    let stroke = |w: f32, c: Color32, a: f32| Stroke::new((w * 0.7 * z).max(w), c.gamma_multiply(a * alpha));
    for (paths, st) in [(&ahead, stroke(1.1, p.edge_dim, 0.5)), (&written, stroke(1.5, p.ok, 1.0)), (&broken, stroke(1.6, p.danger, 1.0)), (&active, stroke(1.5, p.accent, if kit::still() { 1.0 } else { BEAM_TRACK }))] {
        for pts in paths {
            trace(painter, pts, z, st);
        }
    }
    // The front runs the light a lineage once did, over its stepped-back
    // track: what moves is what you read.
    let width = (1.5 * 0.7 * z).max(1.5);
    for pts in active.iter().filter(|_| !kit::still()) {
        beams(painter, p, &super::wave::part(&segments(pts, z), 1.0, false), width, alpha, now);
    }
}

pub(crate) fn node_color(p: &Palette, kind: &str) -> Color32 {
    p.kind(kind)
}

/// `_drawNodesSimple`: below LOD.SIMPLE, a card is a rectangle of its colour.
fn nodes_simple(painter: &egui::Painter, p: &Palette, s: &Scene, alpha: f32) {
    let z = s.view.zoom;
    let rect = |x: f64, y: f64, w: f64, h: f64| Rect::from_min_size(s.view.to_screen(x, y), vec2(w as f32 * z, h as f32 * z));
    let by_id: HashMap<&str, &FlowNode> = s.flow.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    // One alpha per batch on the page, so what comes or goes is either
    // there or not.
    for (i, x) in s.flow.proxies.iter().enumerate() {
        let r = rect(x.x, x.y, x.w, x.h);
        if r.intersects(s.rect) && s.fade(|f| &f.proxies, i) >= 0.5 {
            let c = by_id.get(x.of.as_str()).map_or(p.node_unknown, |n| node_color(p, &n.kind));
            let (c, a) = if s.lit(&x.of) { (c, PROXY_ALPHA * 0.6) } else { (p.text_faint, 0.22) };
            painter.rect_filled(r, 0.0, c.gamma_multiply(a * alpha));
        }
    }
    for (i, n) in s.flow.nodes.iter().enumerate() {
        let r = rect(n.x, n.y, n.w, n.h);
        if r.intersects(s.rect) && s.fade(|f| &f.nodes, i) >= 0.5 {
            let (c, a) = if s.lit(&n.id) { (node_color(p, &n.kind), 0.9) } else { (p.text_faint, 0.22) };
            painter.rect_filled(r, 0.0, c.gamma_multiply(a * alpha));
        }
    }
    // A card is a few pixels of colour here: the selection of several is
    // told from what is lit by an outline, 2 px, a pixel out.
    let stroke = Stroke::new(2.0, p.accent.gamma_multiply(alpha));
    let around = s.flow.nodes.iter().map(|n| (&n.id, n.x, n.y, n.w, n.h)).chain(s.flow.proxies.iter().map(|x| (&x.of, x.x, x.y, x.w, x.h)));
    for (_, x, y, w, h) in around.filter(|o| s.multi.contains(o.0)) {
        painter.rect_stroke(rect(x, y, w, h).expand(1.0), 0.0, stroke, egui::StrokeKind::Middle);
    }
}

/// `_drawNodes`, at rest: a dataset's card with its kind's icon in a tinted
/// square, its name and type, and the dot of its state; a recipe's chip with
/// its operation; a proxy's dashed outline, a step back.
fn nodes(painter: &egui::Painter, p: &Palette, s: &Scene, alpha: f32) -> bool {
    let z = s.view.zoom;
    let rect = |x: f64, y: f64, w: f64, h: f64| Rect::from_min_size(s.view.to_screen(x, y), vec2(w as f32 * z, h as f32 * z));
    let by_id: HashMap<&str, &FlowNode> = s.flow.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut cards: Vec<(Rect, &FlowNode, &Labels, bool, bool, bool, f32)> = vec![];
    for (i, x) in s.flow.proxies.iter().enumerate() {
        let r = rect(x.x, x.y, x.w, x.h);
        if let Some(n) = by_id.get(x.of.as_str())
            && r.intersects(s.rect)
        {
            // A proxy is its object: selected with it.
            let selected = s.multi.contains(&n.id) || s.selected.is_some_and(|k| s.flow.nodes[k].id == n.id);
            cards.push((r, n, &s.proxy_labels[i], true, selected, s.hover_proxy == Some(i), s.fade(|f| &f.proxies, i)));
        }
    }
    for (i, n) in s.flow.nodes.iter().enumerate() {
        let r = rect(n.x, n.y, n.w, n.h);
        if r.intersects(s.rect) {
            cards.push((r, n, &s.labels[i], false, s.selected == Some(i) || s.multi.contains(&n.id), s.hover == Some(i), s.fade(|f| &f.nodes, i)));
        }
    }
    let with_text = cards.len() <= MAX_LABELS;
    for (r, n, l, proxy, selected, hovered, fade) in cards {
        if fade <= 0.0 {
            continue;
        }
        let chip = n.kind == "recipe";
        let dimmed = !s.lit(&n.id);
        // A proxy steps back unless it is part of what is asked about.
        let quiet = proxy && !selected && !hovered && !(s.matches.is_some() && !dimmed);
        // While a painted view is on, what it says nothing about recedes;
        // in a build, what does not exist yet stands back.
        let settled = s.diff.is_some_and(|d| !d.contains_key(&n.id)) || s.heat.is_some_and(|h| !h.contains_key(&n.id));
        let step = s.step(&n.id);
        let pending = step == Some(Step::Waiting);
        let a = alpha * fade * if dimmed { 0.16 } else if settled { 0.3 } else if pending { JOB_GHOST } else { 1.0 } * if quiet { PROXY_ALPHA } else { 1.0 };
        let radius = if chip { r.height() / 2.0 } else { CARD_RADIUS * z };
        if !proxy {
            painter.rect_filled(r, radius, p.bg_elevated.gamma_multiply(a));
        }
        // A pending deletion tints the card, and not only its border: the
        // warn colour and a recipe's own are the same amber.
        let doom = if s.going.contains(&n.id) {
            Some(p.danger)
        } else if s.breaking.contains(&n.id) {
            Some(p.warn)
        } else if let Some(d) = s.diff {
            // What changed lately: born in green, changed in amber.
            d.get(&n.id).map(|&born| if born { p.ok } else { p.warn })
        } else if let Some(c) = s.coverage {
            // The coverage has the same two channels, the quiet green for
            // what runs on its own, the amber for what nothing runs.
            c.get(&n.id).map(|&built| if built { p.ok } else { p.warn })
        } else {
            // A ramp rather than three buckets (`heatColour`).
            s.heat.and_then(|h| h.get(&n.id)).map(|&t| super::views::heat_colour(p, t))
        };
        let heat = s.heat.is_some() && doom.is_some() && !s.going.contains(&n.id) && !s.breaking.contains(&n.id);
        if let Some(c) = doom {
            painter.rect_filled(r, radius, c.gamma_multiply(if heat { 0.42 } else if c == p.warn { 0.34 } else { 0.2 } * a));
        }
        // What a build has written keeps the colour of having been written,
        // in its fill and its icon; a recipe is not built, what it writes is.
        let built = step == Some(Step::Done) && !chip;
        if built {
            painter.rect_filled(r, radius, p.ok.gamma_multiply(0.1 * a));
        }
        let color = node_color(p, &n.kind);
        if !chip {
            let c = if built { p.ok } else if proxy { p.text_faint } else { color };
            let icon = Rect::from_min_size(r.min + vec2(CARD_ICON_X, (n.h as f32 - CARD_ICON) / 2.0) * z, vec2(CARD_ICON, CARD_ICON) * z);
            painter.rect_filled(icon, 6.0 * z, c.gamma_multiply((if proxy { 0.1 } else { 0.13 }) * a));
            kind_icon(painter, if proxy { "proxy" } else { &n.kind }, icon.center(), c.gamma_multiply(a), z);
        }
        // What is happening to it now: being written, or stopped there.
        let live = match step {
            _ if chip => None,
            Some(Step::Running) => Some(p.accent),
            Some(Step::Failed) => Some(p.danger),
            _ => None,
        };
        let edge = if let Some(c) = doom {
            c
        } else if let Some(c) = live {
            c
        } else if selected {
            p.accent
        } else if hovered || proxy || chip {
            p.border_strong
        } else {
            p.card_edge
        };
        let width = if heat { 1.4 } else if selected || live.is_some() || doom.is_some() { 1.8 } else { 1.0 };
        let stroke = Stroke::new(width, edge.gamma_multiply(a));
        // Struck through, as a list is: what is going is drawn on its way out.
        // An outline around what cannot be shown inside: another project's
        // object, or one a build has not written yet.
        let going = doom == Some(p.danger);
        let unwritten = pending && !chip;
        if going || !n.foreign.is_empty() || unwritten || (proxy && !selected) {
            let (dash, gap) = if going {
                (5.0, 3.0)
            } else if (!n.foreign.is_empty() && !proxy) || unwritten {
                (4.0, 3.0)
            } else {
                (1.5, 3.0)
            };
            painter.extend(Shape::dashed_line(&rounded_rect_points(r, radius), stroke, dash, gap));
        } else {
            painter.rect_stroke(r, radius, stroke, egui::StrokeKind::Middle);
        }
        if chip {
            painter.circle_filled(pos2(r.left() + RECIPE_DOT_X * z, r.center().y), 3.2 * z, doom.unwrap_or(color).gamma_multiply(a));
        }
        if proxy && z > 0.5 {
            // Where a proxy's object lives is somewhere else: the arrow says so.
            let (ax, ay) = (r.right() - 13.0 * z, r.top() + 11.0 * z);
            let st = Stroke::new(1.1, p.text_faint.gamma_multiply(a));
            painter.line_segment([pos2(ax - 3.0 * z, ay + 3.0 * z), pos2(ax + 3.0 * z, ay - 3.0 * z)], st);
            painter.line(vec![pos2(ax - 1.5 * z, ay - 3.0 * z), pos2(ax + 3.0 * z, ay - 3.0 * z), pos2(ax + 3.0 * z, ay + 1.5 * z)], st);
        }
        // A band crossing the card while it is being written: a border is
        // a state, a sweep is work.
        if step == Some(Step::Running) && !chip {
            sweep(painter, p, r, radius, JOB_TINT * a, painter.ctx().input(|i| i.time));
        }
        // In a build the marks are left out: a dot saying an object is out
        // of date, on a card drawn as not yet written, says it twice.
        let mark = if s.job.is_some() {
            None
        } else if !chip && s.building.contains(&n.id) {
            Some((p.accent, false))
        } else {
            l.mark
        };
        if let Some((c, hollow)) = mark {
            let rr = (4.2f32).min(n.h as f32 * 0.1);
            let center = pos2(r.right() - rr * 2.6 * z, r.center().y);
            if hollow {
                painter.circle_stroke(center, rr * z, Stroke::new(0.9f32.max(1.4 / z) * z, c.gamma_multiply(a)));
            } else {
                painter.circle_filled(center, rr * z, c.gamma_multiply(a));
            }
        }
        if !with_text {
            continue;
        }
        if chip {
            text_mid(painter, r.left() + RECIPE_TEXT_X * z, r.center().y + 0.5 * z, &l.label, canvas_sans(RECIPE_FONT * z, 500), p.text_dim.gamma_multiply(a));
            continue;
        }
        let tx = r.left() + CARD_TEXT_X * z;
        let name_color = if proxy { p.text_dim } else { p.text }.gamma_multiply(a);
        if l.sub.is_empty() {
            text_mid(painter, tx, r.center().y, &l.label, canvas_mono(12.0 * z, 500), name_color);
        } else {
            text_mid(painter, tx, r.center().y - 7.0 * z, &l.label, canvas_mono(12.0 * z, 500), name_color);
            text_mid(painter, tx, r.center().y + 8.0 * z, &l.sub, canvas_sans(12.0 * z, 400), p.text_faint.gamma_multiply(a));
        }
    }
    with_text
}

/// A rounded rectangle's outline as points, for a dashed stroke.
pub(crate) fn rounded_rect_points(r: Rect, radius: f32) -> Vec<Pos2> {
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let mut pts = vec![];
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -90.0f32),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
        (pos2(r.left() + radius, r.top() + radius), 180.0),
    ];
    for (c, start) in corners {
        for k in 0..=6 {
            let a = (start + 15.0 * k as f32).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * radius);
        }
    }
    pts.push(pts[0]);
    pts
}

/// `kindIcon`: a glyph per kind of object, in flow units scaled with the card.
pub(crate) fn kind_icon(painter: &egui::Painter, kind: &str, c: Pos2, color: Color32, z: f32) {
    let st = Stroke::new(1.2f32.max(1.0 / z) * z, color);
    let at = |x: f32, y: f32| c + vec2(x, y) * z;
    match kind {
        "dataset" => {
            let r = Rect::from_min_max(at(-6.0, -5.0), at(6.0, 5.0));
            painter.rect_stroke(r, 2.0 * z, st, egui::StrokeKind::Middle);
            painter.line_segment([at(-6.0, -1.5), at(6.0, -1.5)], st);
            painter.line_segment([at(-2.0, -1.5), at(-2.0, 5.0)], st);
        }
        "managed_folder" => {
            painter.add(Shape::closed_line(vec![at(-6.0, 5.0), at(-6.0, -5.0), at(-1.5, -5.0), at(0.0, -3.0), at(6.0, -3.0), at(6.0, 5.0)], st));
        }
        "saved_model" => {
            painter.add(Shape::closed_line(vec![at(0.0, -6.0), at(6.0, 0.0), at(0.0, 6.0), at(-6.0, 0.0)], st));
        }
        "model_evaluation_store" => {
            painter.line_segment([at(-5.0, 5.0), at(-5.0, 1.0)], st);
            painter.line_segment([at(0.0, 5.0), at(0.0, -5.0)], st);
            painter.line_segment([at(5.0, 5.0), at(5.0, -2.0)], st);
        }
        "streaming_endpoint" => {
            painter.add(CubicBezierShape::from_points_stroke([at(-6.0, 0.0), at(-3.0, -6.0), at(0.0, 6.0), at(3.0, 0.0)], false, Color32::TRANSPARENT, st));
            painter.line_segment([at(3.0, 0.0), at(6.0, 0.0)], st);
        }
        "proxy" => {
            painter.line_segment([at(-5.0, 0.0), at(2.0, 0.0)], st);
            painter.line(vec![at(-1.0, -3.0), at(2.0, 0.0), at(-1.0, 3.0)], st);
            painter.line_segment([at(5.0, -5.0), at(5.0, 5.0)], st);
        }
        _ => {
            painter.circle_stroke(c, 5.0 * z, st);
        }
    }
}

/// `_drawNameChips`: what is hovered or selected says its name over its card
/// when the cards cannot, then what a lineage or a search has lit, nearest
/// the selection first, as many as fit (not for a lineage asked about zones,
/// told on the map by its boxes).
fn name_chips(painter: &egui::Painter, p: &Palette, s: &Scene) {
    let mut wanted: Vec<usize> = vec![];
    for i in [s.hover, s.selected].into_iter().flatten() {
        if !wanted.contains(&i) {
            wanted.push(i);
        }
    }
    if let Some(m) = s.matches.filter(|m| s.zone_sel.is_empty() && m.len() <= MAX_NAME_CHIPS) {
        let mut lit: Vec<usize> = (0..s.flow.nodes.len()).filter(|i| m.contains(&s.flow.nodes[*i].id) && !wanted.contains(i)).collect();
        if let Some(a) = s.selected.or(s.hover).or(lit.first().copied()).map(|i| &s.flow.nodes[i]) {
            let far = |i: &usize| {
                let n = &s.flow.nodes[*i];
                (n.x + n.w / 2.0 - a.x - a.w / 2.0).powi(2) + (n.y + n.h / 2.0 - a.y - a.h / 2.0).powi(2)
            };
            lit.sort_by(|x, y| far(x).total_cmp(&far(y)));
        }
        wanted.extend(lit);
    }
    let mut placed: Vec<Rect> = vec![];
    for i in wanted {
        let n = &s.flow.nodes[i];
        let z = s.view.zoom;
        let cx = s.view.to_screen(n.x + n.w / 2.0, 0.0).x;
        let top = s.view.to_screen(0.0, n.y).y;
        let bottom = top + n.h as f32 * z;
        let label = if n.name.is_empty() { &n.id } else { &n.name };
        let font = sans(11.0, 500);
        let w = width_of(painter, label, &font) + 10.0;
        let x = cx - w / 2.0;
        if x + w < s.rect.left() || x > s.rect.right() {
            continue;
        }
        let clear = |r: &Rect| placed.iter().all(|q| !q.expand(3.0).intersects(*r));
        let mut r = Rect::from_min_size(pos2(x, top - 17.0 - 4.0), vec2(w, 17.0));
        if !clear(&r) {
            r = Rect::from_min_size(pos2(x, bottom + 4.0), vec2(w, 17.0));
            if !clear(&r) {
                continue;
            }
        }
        if r.bottom() < s.rect.top() || r.top() > s.rect.bottom() {
            continue;
        }
        placed.push(r);
        painter.rect(r, 4.0, p.bg_elevated, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        text_mid(painter, r.left() + 5.0, r.center().y + 0.5, label, font, p.text);
    }
}
