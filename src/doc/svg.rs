//! Pictures of the flow, as finished SVG files.

use crate::i18n::tr;
use std::fmt::Write;

use crate::layout::{self, Edge, LayoutResult, Node as LNode, Point, Proxy, ZoneBox, ZoneLink};
use crate::model::{Graph, Node, NodeKind};

// The card's geometry, as flow.js draws it (CARD, RECIPE, ZONE_RADIUS there).
// A picture of the flow that drew its cards differently would be a second
// vocabulary to learn for the same objects.
const CARD_RADIUS: f64 = 8.0;
const CARD_ICON: f64 = 26.0;
const CARD_ICON_X: f64 = 10.0;
const CARD_TEXT_X: f64 = 46.0;
const RECIPE_DOT_X: f64 = 15.0;
const RECIPE_TEXT_X: f64 = 25.0;
const ZONE_RADIUS: f64 = 12.0;
/// ZONE_LABEL.SIZE: the zone's name above its box.
const ZONE_TITLE: f64 = 15.0;
const LANE_FONT: f64 = 11.0;
/// layout::mono_width's em.
pub(super) const MONO_ADVANCE: f64 = 0.61;
const PAD: f64 = 24.0;

/// The picture's palette: app.css's tokens, copied, because a file opened from
/// a disk or a Git forge has no stylesheet to read them from. Both themes are
/// in it, chosen by the viewer's own preference — an SVG shown as an image
/// still honours prefers-color-scheme — and print is always the light one.
const STYLE: &str = include_str!("svg.css");

/// The pictures' two palettes, for the page that embeds them, so that a theme
/// chosen on the page — not only the one the system prefers — reaches them.
pub const SVG_LIGHT: &str = "--bg:#fafafa;--zone:rgb(243,243,243);--panel:#ffffff;--card:#ffffff;--edge:rgba(0,0,0,.16);--card-edge:rgba(0,0,0,.10);--border:rgba(0,0,0,.09);--border-strong:rgba(0,0,0,.17);--text:#16181d;--text-dim:#5f636b;--text-faint:#70757e;--k-dataset:#2563c9;--k-recipe:#b3730f;--k-folder:#6f48c4;--k-model:#157560;--k-streaming:#c23a62;--k-unknown:#6b7078";
pub const SVG_DARK: &str = "--bg:#0e0f11;--zone:rgb(21,22,24);--panel:#1a1b1f;--card:#232429;--edge:rgba(255,255,255,.12);--card-edge:rgba(255,255,255,.12);--border:rgba(255,255,255,.09);--border-strong:rgba(255,255,255,.16);--text:#ececef;--text-dim:#9b9fa8;--text-faint:#71757e;--k-dataset:#5b9bff;--k-recipe:#ecb24f;--k-folder:#a48bf0;--k-model:#4cc9a6;--k-streaming:#ef7a9a;--k-unknown:#9b9fa8";

/// The whole flow of a project as one picture: zones, the links between them,
/// every object and every dependency inside a zone, exactly where the client's
/// own canvas puts them.
pub fn flow_svg(g: &Graph, res: &LayoutResult) -> Vec<u8> {
    let mut p = Picture::new(Some(g), res);
    p.above = ZONE_TITLE * 1.6;
    let b = p.bounds();
    p.open(b, b.w);
    p.lanes();
    for z in &res.zones {
        p.zone_box(z);
    }
    for l in &res.zone_links {
        p.zone_link(l);
    }
    p.edges(|e| !e.cross, "");
    p.cards(|_| true, "");
    p.close()
}

/// One zone's flow on its own: its box, its objects, and the objects of other
/// zones its recipes read or write, drawn where the zone's own layout put them.
/// None when the layout has no box for the zone.
///
/// A crop of the project's layout rather than a layout of the zone alone, so
/// that a zone looks the same in its chapter as in the whole picture.
pub fn zone_svg(g: &Graph, res: &LayoutResult, zone: &str) -> Option<Vec<u8>> {
    let z = res.zones.iter().rev().find(|z| z.id == zone)?;
    let mut p = Picture::new(Some(g), res);
    let inside = |id: &str| g.node(id).is_some_and(|n| n.zone == z.id);
    // The picture is the zone: its ground is the zone's own, with no box drawn
    // on it.
    p.ground = "zone";
    p.open(Rect { x: z.x, y: z.y, w: z.w, h: z.h }.grow(PAD), z.w + 2.0 * PAD);
    p.edges(|e| !e.cross && inside(&e.from) && inside(&e.to), &z.id);
    p.cards(|n| inside(&n.id), &z.id);
    Some(p.close())
}

/// What a map is drawn for: about a page, or a column of a wiki.
const MAP_WIDTH: f64 = 960.0;
/// The height, as shown, below which a zone card cannot hold its name and what
/// it holds.
const MAP_CARD_MIN: f64 = 56.0;

/// The project seen from above: one card per zone, saying what it holds, and
/// one link for everything running between two zones. None for a project
/// without zones, whose map would be its flow.
pub fn map_svg(res: &LayoutResult) -> Option<Vec<u8>> {
    if res.zones.is_empty() {
        return None;
    }
    let mut p = Picture::new(None, res);
    // The type is sized for the picture as it will be seen — a page's width —
    // with the low cards setting a floor: the lower fifth rather than the very
    // shortest, or one sliver would blow the whole map up for its sake.
    let mut scale = f64::min(1.0, MAP_WIDTH / (res.width + 2.0 * PAD));
    let mut heights: Vec<f64> = res.zones.iter().filter(|z| !z.empty).map(|z| z.h).collect();
    if !heights.is_empty() {
        heights.sort_by(|a, b| a.partial_cmp(b).unwrap());
        scale = f64::min(1.0, f64::max(scale, MAP_CARD_MIN / heights[heights.len() / 5]));
    }
    p.unit = 1.0 / scale;
    let b = p.bounds();
    p.open(b, b.w * scale);
    p.lanes();
    // The links go under the cards.
    for l in &res.zone_links {
        p.zone_link(l);
    }
    for z in &res.zones {
        // A zone of the map leads to its chapter.
        let _ = write!(p.b, r#"<g data-ref="{}"><title>{}</title>"#, super::zone_anchor(&z.id), esc(&zone_name(z)));
        p.zone_card(z, scale);
        p.b.push_str("</g>");
    }
    Some(p.close())
}

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn union(self, o: Rect) -> Rect {
        let (x0, y0) = (self.x.min(o.x), self.y.min(o.y));
        let (x1, y1) = ((self.x + self.w).max(o.x + o.w), (self.y + self.h).max(o.y + o.h));
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    fn grow(self, d: f64) -> Rect {
        Rect { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d }
    }
}

struct Picture<'a> {
    g: Option<&'a Graph>,
    res: &'a LayoutResult,
    b: String,
    /// How many flow units a pixel of the picture as shown is, for what is
    /// sized to be read rather than to fit the flow: the lane headers.
    unit: f64,
    /// The room the zones' names take over their boxes.
    above: f64,
    /// The token the picture's background is painted with.
    ground: &'static str,
}

struct LaneHead<'a> {
    x: f64,
    y: f64,
    w: f64,
    lane: &'a layout::Lane,
}

impl<'a> Picture<'a> {
    fn new(g: Option<&'a Graph>, res: &'a LayoutResult) -> Self {
        Picture { g, res, b: String::new(), unit: 1.0, above: 0.0, ground: "" }
    }

    /// Everything the picture draws, with its margin.
    fn bounds(&self) -> Rect {
        let mut b = Rect { x: 0.0, y: 0.0, w: self.res.width, h: self.res.height };
        for z in &self.res.zones {
            b = b.union(Rect { x: z.x, y: z.y - self.above, w: z.w, h: z.h + self.above });
        }
        for h in self.lane_heads() {
            b = b.union(Rect { x: h.x, y: h.y - LANE_FONT * self.unit * 1.2, w: 1.0, h: 1.0 });
        }
        b.grow(PAD * self.unit)
    }

    /// Starts the picture on box, shown width wide.
    fn open(&mut self, b: Rect, width: f64) {
        let _ = write!(
            self.b,
            r#"<svg xmlns="http://www.w3.org/2000/svg" class="g" viewBox="{} {} {} {}" width="{}" height="{}">"#,
            num(b.x),
            num(b.y),
            num(b.w),
            num(b.h),
            num(width),
            num(b.h * width / b.w)
        );
        self.b.push_str("<style>");
        self.b.push_str(STYLE);
        self.b.push_str("</style>");
        let ground = if self.ground == "zone" { "ground zg" } else { "ground" };
        let _ = write!(self.b, r#"<rect class="{ground}" x="{}" y="{}" width="{}" height="{}"/>"#, num(b.x), num(b.y), num(b.w), num(b.h));
    }

    fn close(mut self) -> Vec<u8> {
        self.b.push_str("</svg>\n");
        self.b.into_bytes()
    }

    /// Each lane's header above the highest box in it, which is where flow.js
    /// writes it when nothing is scrolled under the top bar.
    fn lane_heads(&self) -> Vec<LaneHead<'a>> {
        let lanes = &self.res.lanes;
        lanes
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let mut top = f64::INFINITY;
                for z in &self.res.zones {
                    if !z.empty && z.x >= l.x - 1.0 && z.x + z.w <= l.x + l.w + 1.0 {
                        top = top.min(z.y);
                    }
                }
                if top.is_infinite() {
                    top = l.y;
                }
                let w = if i + 1 < lanes.len() { lanes[i + 1].x - l.x - 16.0 * self.unit } else { l.w };
                LaneHead { x: l.x, y: top - self.above - LANE_FONT * self.unit * 1.4, w, lane: l }
            })
            .collect()
    }

    fn lanes(&mut self) {
        for h in self.lane_heads() {
            let name = if h.lane.name.is_empty() { format!("{} {}", tr("Step", "Étape"), h.lane.index + 1) } else { h.lane.name.clone() };
            let label = name.to_uppercase();
            let count = h.lane.zones.to_string();
            let (u, size) = (self.unit, LANE_FONT * self.unit);
            let room = h.w - 14.0 * u;
            let fit = truncate_end(&label, room - text_width(&count, size) - 12.0 * u, |s| text_width(s, size) * 1.08);
            let fill = if h.lane.color.is_empty() { "var(--text-faint)" } else { &h.lane.color };
            let _ = write!(
                self.b,
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}"/>"#,
                num(h.x),
                num(h.y - size * 0.36 - 3.0 * u),
                num(6.0 * u),
                num(6.0 * u),
                num(1.5 * u),
                attr(fill)
            );
            let _ = write!(
                self.b,
                r#"<text class="lane" x="{}" y="{}" style="font-size:{}px;letter-spacing:{}px">{}"#,
                num(h.x + 14.0 * u),
                num(h.y),
                num(size),
                num(0.66 * u),
                esc(&fit)
            );
            if fit == label {
                let _ = write!(self.b, r#"<tspan class="lc" dx="{}">{count}</tspan>"#, num(12.0 * u));
            }
            self.b.push_str("</text>");
        }
    }

    /// A zone as the flow shows it: a box holding its cards, its name above it
    /// after a swatch of its colour.
    fn zone_box(&mut self, z: &ZoneBox) {
        let cls = if z.empty { "zone empty" } else { "zone" };
        let _ = write!(
            self.b,
            r#"<rect class="{cls}" x="{}" y="{}" width="{}" height="{}" rx="{}"/>"#,
            num(z.x),
            num(z.y),
            num(z.w),
            num(z.h),
            num(ZONE_RADIUS)
        );
        let name = zone_name(z);
        let dot = ZONE_TITLE * 0.42;
        let base = z.y - ZONE_TITLE * 0.45;
        let x = z.x + f64::min(ZONE_TITLE, z.w * 0.1);
        let fill = if z.color.is_empty() { "var(--text-faint)" } else { &z.color };
        let _ = write!(
            self.b,
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}"/>"#,
            num(x),
            num(base - dot),
            num(dot),
            num(dot),
            num(dot / 3.0),
            attr(fill)
        );
        let tx = x + dot * 1.8;
        let fit = truncate_end(&name, z.x + z.w - tx, |s| text_width(s, ZONE_TITLE) * 1.04);
        let _ = write!(self.b, r#"<text class="zt" x="{}" y="{}">{}</text>"#, num(tx), num(base), esc(&fit));
    }

    /// A zone as the map shows it: its box, with its name and what it holds
    /// written inside.
    fn zone_card(&mut self, z: &ZoneBox, scale: f64) {
        let cls = if z.empty { "zone map empty" } else { "zone map" };
        let r = f64::max(ZONE_RADIUS, 7.0 / scale);
        let _ = write!(
            self.b,
            r#"<rect class="{cls}" x="{}" y="{}" width="{}" height="{}" rx="{}"/>"#,
            num(z.x),
            num(z.y),
            num(z.w),
            num(z.h),
            num(r)
        );
        let size = f64::min(13.0 / scale, z.h * 0.22);
        if size * scale < 4.0 {
            return;
        }
        let pad = f64::min(size, f64::min(z.w * 0.1, z.h * 0.2));
        let dot = size * 0.42;
        let base = z.y + pad + size * 0.85;
        let x = z.x + pad;
        let fill = if z.color.is_empty() { "var(--text-faint)" } else { &z.color };
        let _ = write!(
            self.b,
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}"/>"#,
            num(x),
            num(base - dot),
            num(dot),
            num(dot),
            num(dot / 3.0),
            attr(fill)
        );
        let tx = x + dot * 1.8;
        let room = z.x + z.w - pad - tx;
        let fit = truncate_end(&zone_name(z), room, |s| text_width(s, size) * 1.04);
        let _ = write!(self.b, r#"<text class="zc" x="{}" y="{}" style="font-size:{}px">{}</text>"#, num(tx), num(base), num(size), esc(&fit));
        if z.h * scale < 38.0 {
            return;
        }
        let sub = size * 0.85;
        let line = hold_parts(z).join(" · ");
        let fit = truncate_end(&line, room, |s| mono_width(s, sub));
        let _ = write!(
            self.b,
            r#"<text class="zs" x="{}" y="{}" style="font-size:{}px">{}</text>"#,
            num(tx),
            num(base + sub * 1.6),
            num(sub),
            esc(&fit)
        );
    }

    /// Everything one zone sends another, as one S-curve between their boxes:
    /// vertical when the two are stacked in a column, horizontal otherwise.
    fn zone_link(&mut self, l: &ZoneLink) {
        let pts = &l.points;
        if pts.len() < 2 {
            return;
        }
        let vertical = (pts[pts.len() - 1].x - pts[0].x).abs() < 1.0;
        let mut d = format!("M{} {}", num(pts[0].x), num(pts[0].y));
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if vertical {
                let my = (a.y + b.y) / 2.0;
                let _ = write!(d, "C{} {} {} {} {} {}", num(a.x), num(my), num(b.x), num(my), num(b.x), num(b.y));
            } else {
                let mx = (a.x + b.x) / 2.0;
                let _ = write!(d, "C{} {} {} {} {} {}", num(mx), num(a.y), num(mx), num(b.y), num(b.x), num(b.y));
            }
        }
        let width = if self.unit != 1.0 { format!(r#" style="stroke-width:{}""#, num(1.5 * self.unit)) } else { String::new() };
        let _ = write!(self.b, r#"<path class="zl" d="{d}"{width}><title>{}</title></path>"#, esc(&tr(if l.count > 1 { format!("{} dependencies", l.count) } else { "1 dependency".into() }, plural(l.count, "dépendance"))));
    }

    /// The dependencies the filter keeps, and the proxies' own wiring in the
    /// zone given ("" means every proxy).
    fn edges(&mut self, keep: impl Fn(&Edge) -> bool, zone: &str) {
        let mut d = String::new();
        let trace = |d: &mut String, pts: &[Point]| {
            if pts.len() < 2 {
                return;
            }
            let _ = write!(d, "M{} {}", num(pts[0].x), num(pts[0].y));
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                let mx = (a.x + b.x) / 2.0;
                let _ = write!(d, "C{} {} {} {} {} {}", num(mx), num(a.y), num(mx), num(b.y), num(b.x), num(b.y));
            }
        };
        for e in &self.res.edges {
            if keep(e) {
                trace(&mut d, &e.points);
            }
        }
        for px in self.proxies(zone) {
            for e in &px.edges {
                trace(&mut d, &e.points);
            }
        }
        if !d.is_empty() {
            let _ = write!(self.b, r#"<path class="e" d="{d}"/>"#);
        }
    }

    /// The stand-ins drawn in a zone; every one when zone is "" and the picture
    /// is the whole flow.
    fn proxies(&self, zone: &str) -> Vec<&'a Proxy> {
        self.res.proxies.iter().filter(|px| zone.is_empty() || px.zone == zone).collect()
    }

    fn cards(&mut self, keep: impl Fn(&LNode) -> bool, zone: &str) {
        let g = self.g.expect("a flow picture has a graph");
        for ln in &self.res.nodes {
            if !keep(ln) {
                continue;
            }
            let n = g.node(&ln.id).cloned().unwrap_or_default();
            if n.kind == NodeKind::Recipe {
                self.chip(ln, &n);
            } else {
                self.card(ln.x, ln.y, ln.w, ln.h, &n, false, "");
            }
        }
        for px in self.proxies(zone) {
            let n = g.node(&px.of).cloned().unwrap_or_else(|| Node { id: px.of.clone(), name: px.of.clone(), ..Default::default() });
            let where_ = match g.zone(&n.zone) {
                Some(zn) if !zn.name.is_empty() => format!("{} {}", tr("in", "dans"), zn.name),
                _ if !n.zone.is_empty() => format!("{} {}", tr("in", "dans"), n.zone),
                _ => tr("in the default zone", "dans la zone par défaut").to_string(),
            };
            self.card(px.x, px.y, px.w, px.h, &n, true, &where_);
        }
    }

    /// A dataset, a folder, a model: what the project holds, carrying its name
    /// and, under it, where it lives.
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, x: f64, y: f64, w: f64, h: f64, n: &Node, proxy: bool, sub: &str) {
        let kind = if proxy { "proxy" } else { n.kind.as_str() };
        let name = if n.name.is_empty() { &n.id } else { &n.name };
        let sub = if proxy { sub } else { n.sub_type.as_str() };
        let _ = write!(self.b, r#"<g class="{kind}"{}><title>{}</title>"#, ref_attr(n), esc(&title(n)));
        let cls = if proxy {
            "px"
        } else if n.foreign() {
            "c foreign"
        } else {
            "c"
        };
        let _ = write!(
            self.b,
            r#"<rect class="{cls}" x="{}" y="{}" width="{}" height="{}" rx="{}"/>"#,
            num(x),
            num(y),
            num(w),
            num(h),
            num(CARD_RADIUS)
        );
        let (ix, iy) = (x + CARD_ICON_X, y + (h - CARD_ICON) / 2.0);
        let _ = write!(self.b, r#"<rect class="ib" x="{}" y="{}" width="{}" height="{}" rx="6"/>"#, num(ix), num(iy), num(CARD_ICON), num(CARD_ICON));
        let _ = write!(self.b, r#"<path class="i" d="{}"/>"#, kind_icon(kind, ix + CARD_ICON / 2.0, iy + CARD_ICON / 2.0));
        let room = w - CARD_TEXT_X - 14.0;
        let label = truncate_middle(name, room);
        let name_cls = if proxy { "n pn" } else { "n" };
        let tx = x + CARD_TEXT_X;
        if !sub.is_empty() {
            let _ = write!(self.b, r#"<text class="{name_cls}" x="{}" y="{}">{}</text>"#, num(tx), num(y + h / 2.0 - 7.0), esc(&label));
            let fit = truncate_end(sub, room, |s| text_width(s, 12.0));
            let _ = write!(self.b, r#"<text class="s" x="{}" y="{}">{}</text>"#, num(tx), num(y + h / 2.0 + 8.0), esc(&fit));
        } else {
            let _ = write!(self.b, r#"<text class="{name_cls}" x="{}" y="{}">{}</text>"#, num(tx), num(y + h / 2.0), esc(&label));
        }
        self.b.push_str("</g>");
    }

    /// A recipe: something done between two datasets, which says what is done
    /// rather than repeating the name of what it writes.
    fn chip(&mut self, ln: &LNode, n: &Node) {
        let _ = write!(self.b, r#"<g class="recipe"{}><title>{}</title>"#, ref_attr(n), esc(&title(n)));
        let _ = write!(
            self.b,
            r#"<rect class="chip" x="{}" y="{}" width="{}" height="{}" rx="{}"/>"#,
            num(ln.x),
            num(ln.y),
            num(ln.w),
            num(ln.h),
            num(ln.h / 2.0)
        );
        let _ = write!(self.b, r#"<circle class="dot" cx="{}" cy="{}" r="3.2"/>"#, num(ln.x + RECIPE_DOT_X), num(ln.y + ln.h / 2.0));
        let label = truncate_end(&layout::recipe_label(n), ln.w - RECIPE_TEXT_X - 12.0, |s| text_width(s, 12.0));
        let _ = write!(self.b, r#"<text class="op" x="{}" y="{}">{}</text>"#, num(ln.x + RECIPE_TEXT_X), num(ln.y + ln.h / 2.0 + 0.5), esc(&label));
        self.b.push_str("</g>");
    }
}

/// What a zone holds, worded as the client's zone cards word it.
pub(crate) fn hold_parts(z: &ZoneBox) -> Vec<String> {
    if z.empty {
        return vec![tr("empty zone", "zone vide").into()];
    }
    let mut parts = Vec::new();
    if z.datasets > 0 {
        parts.push(plural(z.datasets, "dataset"));
    }
    if z.recipes > 0 {
        parts.push(plural(z.recipes, "script"));
    }
    if z.others > 0 {
        parts.push(plural(z.others, tr("object", "objet")));
    }
    parts
}

pub(crate) fn plural(n: usize, word: &str) -> String {
    if n > 1 { format!("{n} {word}s") } else { format!("{n} {word}") }
}

pub(crate) fn zone_name(z: &ZoneBox) -> String {
    if !z.name.is_empty() {
        z.name.clone()
    } else if z.id.is_empty() {
        tr("Default zone", "Zone par défaut").into()
    } else {
        z.id.clone()
    }
}

/// Names the document entry a card stands for, so that a page showing the
/// picture can lead from the card to it.
fn ref_attr(n: &Node) -> String {
    let r = super::node_ref(n);
    if r.is_empty() { String::new() } else { format!(r#" data-ref="{r}""#) }
}

/// What a card says when hovered: its whole name, which the card may have had
/// to cut, and what it is.
fn title(n: &Node) -> String {
    let mut parts = vec![if n.name.is_empty() { n.id.clone() } else { n.name.clone() }];
    if !n.sub_type.is_empty() {
        parts.push(n.sub_type.clone());
    }
    if !n.foreign_project.is_empty() {
        parts.push(format!("{} {}", tr("project", "projet"), n.foreign_project));
    }
    parts.join(" · ")
}

/// flow.js's kindIcon as a path.
pub(crate) fn kind_icon(kind: &str, cx: f64, cy: f64) -> String {
    let f = |format: &str, xs: &[f64]| {
        let mut out = String::new();
        let mut it = xs.iter();
        let mut parts = format.split("%s");
        out.push_str(parts.next().unwrap_or(""));
        for p in parts {
            out.push_str(&num(*it.next().unwrap()));
            out.push_str(p);
        }
        out
    };
    match kind {
        "dataset" => f(
            "M%s %sh8a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2v-6a2 2 0 0 1 2-2zM%s %sh12M%s %sv6.5",
            &[cx - 4.0, cy - 5.0, cx - 6.0, cy - 1.5, cx - 2.0, cy - 1.5],
        ),
        "managed_folder" => f("M%s %sV%sH%sL%s %sH%sV%sZ", &[cx - 6.0, cy + 5.0, cy - 5.0, cx - 1.5, cx, cy - 3.0, cx + 6.0, cy + 5.0]),
        "saved_model" => f("M%s %sL%s %sL%s %sL%s %sZ", &[cx, cy - 6.0, cx + 6.0, cy, cx, cy + 6.0, cx - 6.0, cy]),
        "model_evaluation_store" => f("M%s %sV%sM%s %sV%sM%s %sV%s", &[cx - 5.0, cy + 5.0, cy + 1.0, cx, cy + 5.0, cy - 5.0, cx + 5.0, cy + 5.0, cy - 2.0]),
        "streaming_endpoint" => f("M%s %sC%s %s %s %s %s %sH%s", &[cx - 6.0, cy, cx - 3.0, cy - 6.0, cx, cy + 6.0, cx + 3.0, cy, cx + 6.0]),
        "proxy" => f(
            "M%s %sH%sM%s %sL%s %sL%s %sM%s %sV%s",
            &[cx - 5.0, cy, cx + 2.0, cx - 1.0, cy - 3.0, cx + 2.0, cy, cx - 1.0, cy + 3.0, cx + 5.0, cy - 5.0, cy + 5.0],
        ),
        _ => f("M%s %sa5 5 0 1 0 10 0a5 5 0 1 0-10 0", &[cx - 5.0, cy]),
    }
}

/// The interface face's width at a size, from the layout's table (measured at
/// 12 px).
fn text_width(s: &str, size: f64) -> f64 {
    layout::label_width(s, 1.0) * size / 12.0
}

fn mono_width(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * MONO_ADVANCE
}

/// Cuts a name in its middle, keeping both ends: the end of a dataset's name
/// carries more than its start, which it shares with everything around it.
pub(super) fn truncate_middle(s: &str, room: f64) -> String {
    let r: Vec<char> = s.chars().collect();
    let fits = (room / (12.0 * MONO_ADVANCE) + 1e-9) as i64;
    if r.len() as i64 <= fits {
        return s.into();
    }
    if fits < 2 {
        return "…".into();
    }
    let head = ((fits - 1) / 2) as usize;
    let tail = fits as usize - 1 - head;
    let mut out: String = r[..head].iter().collect();
    out.push('…');
    out.extend(&r[r.len() - tail..]);
    out
}

fn truncate_end(s: &str, room: f64, width: impl Fn(&str) -> f64) -> String {
    if width(s) <= room {
        return s.into();
    }
    let r: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, r.len());
    while lo < hi {
        let m = (lo + hi).div_ceil(2);
        let cut: String = r[..m].iter().chain(['…'].iter()).collect();
        if width(&cut) <= room {
            lo = m;
        } else {
            hi = m - 1;
        }
    }
    if lo == 0 {
        return String::new();
    }
    let mut out: String = r[..lo].iter().collect();
    out.push('…');
    out
}

/// A coordinate at a tenth of a unit: finer is invisible, and on a project of a
/// thousand objects it is a third of the file.
pub(crate) fn num(v: f64) -> String {
    format!("{}", (v * 10.0).round() / 10.0)
}

/// Text and attribute values escaped for XML.
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// A colour from DSS or a token, checked before it goes into an attribute: a
/// zone's colour is whatever its author typed.
pub(crate) fn attr(s: &str) -> &str {
    if s.starts_with("var(--") {
        return s;
    }
    if s.len() == 7 && s.as_bytes()[0] == b'#' && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return s;
    }
    "var(--text-faint)"
}
