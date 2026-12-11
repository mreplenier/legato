//! Layout for a project that has flow zones.
//!
//! A zone is a partition the project's authors made on purpose, and the layout
//! follows it literally, in three steps:
//!
//! - what does this zone look like on its own? (`layout_zone`)
//! - where does each zone go relative to the others? (rank, order, place)
//! - what runs between them? (`assemble`)
//!
//! Each zone is laid out as its own small flow; the zones are placed one column
//! per rank of the zone graph, so two zones side by side means one feeds the
//! other; what crosses between two zones is drawn once, as one link, the
//! individual edges kept in the result marked `cross`.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};

use super::lanes::{fit_lane_headers, lane_boxes, lane_zones};
use super::layered::{Edge, LayoutResult, Node, Options, Point, Proxy, ZoneBox, ZoneLink, compute_plain, size_of};
use super::text::{label_width, mono_width};
use crate::model::{Edge as GEdge, Graph, Node as GNode, NodeKind};

/// One zone, the objects in it, and the layout of its own sub-flow.
#[derive(Clone, Debug, Default)]
pub(crate) struct ZoneGroup {
    /// "" for the objects DSS leaves in no zone.
    pub id: String,
    pub name: String,
    pub color: String,
    pub nodes: Vec<GNode>,
    /// Laid out in the zone's own coordinates, from (0, 0).
    pub res: LayoutResult,
    /// Objects of other zones this zone's recipes read or write, with the edges
    /// that wire them in, and what each stands for.
    pub proxies: Vec<GNode>,
    pub proxy_edges: Vec<GEdge>,
    pub proxy_of: HashMap<String, String>,
    /// The size, in flow units, the map writes zone names at: a scale, the same
    /// for every zone.
    pub title_flow: f64,
    /// The width every zone of the column takes, once placement chose it.
    pub col_w: f64,
    pub idx: usize,
    pub rank: usize,
    pub col: usize,
    pub lane: usize,
    pub order: usize,
    pub x: f64,
    pub y: f64,
}

/// The size of the line under a zone's title, as a share of the title's:
/// ZONE_CARD.SUB_RATIO in flow.js.
pub(super) const ZONE_SUB_RATIO: f64 = 0.85;

impl ZoneGroup {
    /// The box a zone occupies: its own layout plus padding, or the minimum, and
    /// the column's width once placement has chosen it.
    pub fn width(&self, o: &Options) -> f64 {
        if self.col_w > 0.0 { self.col_w } else { self.intrinsic_w(o) }
    }

    /// What this zone alone needs: what it holds, the minimum, its name on one
    /// line at the map's constant title size, and the count line under it.
    pub fn intrinsic_w(&self, o: &Options) -> f64 {
        let w = (self.res.width + 2.0 * o.zone_pad).max(o.zone_min_w);
        if self.name.is_empty() || self.title_flow <= 0.0 {
            return w;
        }
        // The table is measured at weight 500 and a zone title is 600: hence
        // the 4 %. The cap bounds what the *name* asks for, never what the
        // contents need.
        let em = label_width(&self.name, o.char_scale) * 1.04 * self.title_flow / 12.0;
        let need = (o.zone_title_around * self.title_flow + em).min(o.zone_max_w);
        // The counts are not capped: a map card that cuts one off loses what the
        // map is read for.
        let holds = (o.zone_title_around * self.title_flow + mono_width(&self.holds(), self.title_flow * ZONE_SUB_RATIO)).ceil();
        w.max(need.max(holds))
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for n in &self.nodes {
            match n.kind {
                NodeKind::Dataset => c.0 += 1,
                NodeKind::Recipe => c.1 += 1,
                _ => c.2 += 1,
            }
        }
        c
    }

    /// The line flow.js writes under the title (zoneHolds there).
    fn holds(&self) -> String {
        if self.nodes.is_empty() {
            return tr("empty zone", "zone vide").into();
        }
        let (d, r, o) = self.counts();
        [(d, "dataset"), (r, "script"), (o, tr("object", "objet"))]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, w)| format!("{n} {w}{}", if *n > 1 { "s" } else { "" }))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn height(&self, o: &Options) -> f64 {
        (self.res.height + o.zone_pad_top + o.zone_pad).max(o.zone_min_h)
    }

    /// Where the zone's own layout starts inside its box: the padding, plus half
    /// of whatever the minimum size left over.
    fn origin(&self, o: &Options) -> (f64, f64) {
        (
            self.x + o.zone_pad + (self.width(o) - (self.res.width + 2.0 * o.zone_pad)) / 2.0,
            self.y + o.zone_pad_top + (self.height(o) - (self.res.height + o.zone_pad_top + o.zone_pad)) / 2.0,
        )
    }
}

/// The whole dependency from one zone to another, and how many object-level
/// edges make it up: a zone handing another one table is not attached to it
/// the way one handing it forty is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoneDep {
    pub from: usize,
    pub to: usize,
    pub weight: usize,
}

pub(crate) fn compute_zoned(g: &Graph, opts: &Options) -> LayoutResult {
    let mut opts = opts.clone();
    let (mut groups, mut empties, zone_of) = group_by_zone(g);
    if groups.is_empty() && empties.is_empty() {
        return LayoutResult::default();
    }
    add_proxies(g, &mut groups, &zone_of);
    for i in 0..groups.len() {
        groups[i].res = layout_zone(g, &groups[i], &zone_of, &opts);
    }
    let mut res = LayoutResult::default();
    if groups.len() == 1 && opts.lane_frame.is_empty() {
        res = assemble(g, &mut groups, &zone_of, &[], &opts);
    } else if !groups.is_empty() {
        let links = zone_links(g, &zone_of);
        rank_zones(&mut groups, &links);
        let lanes = lane_zones(&mut groups, &links, &opts.lane_frame);
        order_zones(&mut groups, &links);
        place_zones(&mut groups, &opts);
        if let Some(lanes) = &lanes {
            opts.lane_min = fit_lane_headers(lanes, &mut groups, &opts);
            for z in &mut groups {
                z.y += opts.lane_head;
            }
        }
        res = assemble(g, &mut groups, &zone_of, &links, &opts);
        if let Some(lanes) = &lanes {
            res.lanes = lane_boxes(lanes, &groups, res.height, &opts);
            for l in &res.lanes {
                res.width = res.width.max(l.x + l.w);
            }
        }
    }
    shelve(&mut res, &mut empties, &groups, &opts);
    res
}

/// The empty zones lined up under everything else, wrapping at the width of the
/// arrangement: beside it, a box would read as downstream of the last column.
fn shelve(res: &mut LayoutResult, empties: &mut [ZoneGroup], groups: &[ZoneGroup], opts: &Options) {
    if empties.is_empty() {
        return;
    }
    let title = groups.iter().map(|z| z.title_flow).find(|t| *t > 0.0).unwrap_or(opts.zone_title_share * opts.zone_min_h);
    let top = if res.height > 0.0 { res.height + opts.zone_gap_y } else { 0.0 };
    let limit = res.width.max(opts.zone_min_w);
    let (mut x, mut y) = (0.0, top);
    for z in empties.iter_mut() {
        z.title_flow = title;
        let (w, h) = (z.intrinsic_w(opts), z.height(opts));
        if x > 0.0 && x + w > limit {
            x = 0.0;
            y += h + opts.zone_gap_y;
        }
        res.zones.push(ZoneBox { id: z.id.clone(), name: z.name.clone(), color: z.color.clone(), x, y, w, h, empty: true, ..Default::default() });
        res.width = res.width.max(x + w);
        res.height = res.height.max(y + h);
        x += w + opts.zone_gap_x;
    }
}

// ---- one zone ----

/// A zone laid out as its own flow. The objects with no neighbour *inside* the
/// zone — the tables it imports and exports — are packed into blocks either
/// side of its own flow, imports before, exports after, shaped to its height:
/// left to the layering they would make a column forty cards tall.
fn layout_zone(g: &Graph, z: &ZoneGroup, zone_of: &HashMap<String, usize>, opts: &Options) -> LayoutResult {
    let res = layout_zone_with(g, z, zone_of, opts);
    // A zone shorter than the smallest box it can be given is laid out again
    // with its rows and columns further apart, so the box it gets is the box it
    // fills.
    match spread_to_fill(&res, opts) {
        Some(spread) => layout_zone_with(g, z, zone_of, &spread),
        None => res,
    }
}

/// The spacing a zone's flow would need to fill the smallest box, up to
/// `zone_spread_max`: past it the cards would read as unrelated objects.
fn spread_to_fill(res: &LayoutResult, opts: &Options) -> Option<Options> {
    let mut out = opts.clone();
    let target_h = opts.zone_min_h - opts.zone_pad_top - opts.zone_pad;
    let target_w = opts.zone_min_w - 2.0 * opts.zone_pad;
    let rows = count(res.height, opts.node_height, opts.row_gap);
    if rows > 1 && res.height < target_h {
        let needed = (target_h - rows as f64 * opts.node_height) / (rows - 1) as f64;
        out.row_gap = needed.min(opts.row_gap * opts.zone_spread_max);
    }
    let cols = count(res.width, opts.node_width, opts.layer_gap);
    if cols > 1 && res.width < target_w {
        let needed = (target_w - cols as f64 * opts.node_width) / (cols - 1) as f64;
        out.layer_gap = needed.min(opts.layer_gap * opts.zone_spread_max);
    }
    (out.row_gap != opts.row_gap || out.layer_gap != opts.layer_gap).then_some(out)
}

/// How many cards a span of the given length holds.
fn count(span: f64, card: f64, gap: f64) -> i64 {
    ((span + gap) / (card + gap)).round() as i64
}

fn layout_zone_with(g: &Graph, z: &ZoneGroup, zone_of: &HashMap<String, usize>, opts: &Options) -> LayoutResult {
    // The proxies are laid out as the zone's own, one column before what reads
    // them.
    let mut nodes = z.nodes.clone();
    nodes.extend(z.proxies.iter().cloned());
    let mut edges = g.edges.clone();
    edges.extend(z.proxy_edges.iter().cloned());
    let sub = Graph::new(&g.project_key, nodes.clone(), edges.clone());
    let mut inside: HashMap<&str, usize> = HashMap::new();
    for e in &sub.edges {
        *inside.entry(&e.from).or_default() += 1;
        *inside.entry(&e.to).or_default() += 1;
    }
    // A node with no neighbour in its zone is one end of a crossing edge: which
    // end decides its side.
    let exported: std::collections::HashSet<&str> = g
        .edges
        .iter()
        .filter(|e| zone_of.get(&e.from) == Some(&z.idx) && zone_of.get(&e.to) != Some(&z.idx))
        .map(|e| e.from.as_str())
        .collect();
    let (mut imports, mut core, mut exports) = (Vec::new(), Vec::new(), Vec::new());
    for n in nodes {
        if inside.get(n.id.as_str()).copied().unwrap_or(0) > 0 {
            core.push(n);
        } else if exported.contains(n.id.as_str()) {
            exports.push(n);
        } else {
            imports.push(n);
        }
    }
    let middle = compute_plain(&Graph::new(&g.project_key, core, edges), opts);
    let parts = [
        grid_layout(&imports, block_rows(imports.len(), middle.height, opts), opts),
        middle.clone(),
        grid_layout(&exports, block_rows(exports.len(), middle.height, opts), opts),
    ];
    let mut out = LayoutResult { crossings: middle.crossings, ..Default::default() };
    for part in parts.iter().filter(|p| !p.nodes.is_empty()) {
        if out.width > 0.0 {
            out.width += opts.layer_gap;
        }
        out.width += part.width;
        out.height = out.height.max(part.height);
    }
    let mut x = 0.0;
    for part in parts.iter().filter(|p| !p.nodes.is_empty()) {
        let dy = (out.height - part.height) / 2.0;
        append_shifted(&mut out, part, x, dy);
        x += part.width + opts.layer_gap;
    }
    out
}

/// How many cards tall a side block is: as tall as the flow it stands against,
/// never so short that it comes out a strip.
fn block_rows(count: usize, height: f64, opts: &Options) -> usize {
    let rows = ((height + opts.row_gap) / (opts.node_height + opts.row_gap)).round() as i64;
    let rows = rows.max(square_rows(count, opts) as i64);
    rows.max(1) as usize
}

/// How many rows pack n cards into a block about as wide as it is tall.
fn square_rows(n: usize, opts: &Options) -> usize {
    if n < 1 {
        return 1;
    }
    let cell_w = opts.node_width + opts.layer_gap;
    let cell_h = opts.node_height + opts.row_gap;
    let columns = ((n as f64 * cell_h / cell_w).sqrt().round() as usize).max(1);
    n.div_ceil(columns)
}

/// Nodes that depend on nothing here packed into a block, column by column, a
/// column as wide as its most demanding name.
fn grid_layout(nodes: &[GNode], rows: usize, opts: &Options) -> LayoutResult {
    if nodes.is_empty() {
        return LayoutResult::default();
    }
    let cell_h = opts.node_height + opts.row_gap;
    let rows = rows.min(nodes.len()).max(1);
    let columns = nodes.len().div_ceil(rows);
    let mut col_w = vec![opts.node_width; columns];
    for (i, n) in nodes.iter().enumerate() {
        col_w[i / rows] = col_w[i / rows].max(size_of(n, opts).0);
    }
    let mut col_x = vec![0.0; columns];
    for c in 1..columns {
        col_x[c] = col_x[c - 1] + col_w[c - 1] + opts.layer_gap;
    }
    let mut out = LayoutResult::default();
    for (i, n) in nodes.iter().enumerate() {
        let (col, row) = (i / rows, i % rows);
        out.nodes.push(Node {
            id: n.id.clone(),
            x: col_x[col],
            y: row as f64 * cell_h,
            w: col_w[col],
            h: opts.node_height,
            layer: col,
            order: row,
        });
    }
    out.width = col_x[columns - 1] + col_w[columns - 1];
    out.height = rows as f64 * cell_h - opts.row_gap;
    out
}

/// One laid-out piece copied into another at an offset.
fn append_shifted(out: &mut LayoutResult, input: &LayoutResult, dx: f64, dy: f64) {
    for n in &input.nodes {
        let mut n = n.clone();
        n.x += dx;
        n.y += dy;
        out.nodes.push(n);
    }
    for e in &input.edges {
        let mut e = e.clone();
        for p in &mut e.points {
            p.x += dx;
            p.y += dy;
        }
        out.edges.push(e);
    }
}

// ---- proxies ----

/// Starts every proxy's ID: DSS names its objects after their type, so nothing
/// it sends can be mistaken for one.
pub(super) const PROXY_PREFIX: &str = "proxy:";

/// Gives each zone a proxy of every object of another zone that its recipes
/// read or write — one per object and zone, however many recipes use it.
fn add_proxies(g: &Graph, groups: &mut [ZoneGroup], zone_of: &HashMap<String, usize>) {
    for e in &g.edges {
        let (Some(&from), Some(&to)) = (zone_of.get(&e.from), zone_of.get(&e.to)) else { continue };
        if from == to {
            continue;
        }
        let (a, b) = (g.node(&e.from).unwrap(), g.node(&e.to).unwrap());
        let (zi, other) = if b.kind == NodeKind::Recipe && a.kind != NodeKind::Recipe {
            (to, a)
        } else if a.kind == NodeKind::Recipe && b.kind != NodeKind::Recipe {
            (from, b)
        } else {
            // No recipe at either end: nothing for a proxy to stand beside.
            continue;
        };
        let z = &mut groups[zi];
        let id = format!("{PROXY_PREFIX}{}:{}", z.id, other.id);
        if !z.proxy_of.contains_key(&id) {
            z.proxy_of.insert(id.clone(), other.id.clone());
            let mut p = other.clone();
            p.id = id.clone();
            p.zone = z.id.clone();
            z.proxies.push(p);
        }
        let mut pe = e.clone();
        if other.id == e.from {
            pe.from = id;
        } else {
            pe.to = id;
        }
        z.proxy_edges.push(pe);
    }
}

/// The proxies moved out of an assembled layout's nodes and edges into proxies
/// of their own, their edges renamed after the real objects.
fn take_proxies(out: &mut LayoutResult, groups: &[ZoneGroup]) {
    let mut by_id: BTreeMap<String, Proxy> = BTreeMap::new();
    for z in groups {
        for p in &z.proxies {
            by_id.insert(p.id.clone(), Proxy { id: p.id.clone(), of: z.proxy_of[&p.id].clone(), zone: z.id.clone(), ..Default::default() });
        }
    }
    if by_id.is_empty() {
        return;
    }
    out.nodes.retain(|n| match by_id.get_mut(&n.id) {
        Some(p) => {
            (p.x, p.y, p.w, p.h) = (n.x, n.y, n.w, n.h);
            false
        }
        None => true,
    });
    let edges = std::mem::take(&mut out.edges);
    for mut e in edges {
        if let Some(p) = by_id.get_mut(&e.from) {
            e.from = p.of.clone();
            p.edges.push(e);
        } else if let Some(p) = by_id.get_mut(&e.to) {
            e.to = p.of.clone();
            p.edges.push(e);
        } else {
            out.edges.push(e);
        }
    }
    out.proxies = by_id.into_values().collect();
}

// ---- grouping ----

/// The graph's nodes split by zone, in DSS's own zone order, the unzoned
/// objects first; the zones DSS holds nothing in come back on their own.
fn group_by_zone(g: &Graph) -> (Vec<ZoneGroup>, Vec<ZoneGroup>, HashMap<String, usize>) {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<ZoneGroup> = Vec::new();
    let add = |groups: &mut Vec<ZoneGroup>, index: &mut HashMap<String, usize>, id: &str, name: &str, color: &str| {
        groups.push(ZoneGroup { id: id.into(), name: name.into(), color: color.into(), ..Default::default() });
        index.insert(id.into(), groups.len() - 1);
        groups.len() - 1
    };
    if g.nodes.iter().any(|n| n.zone.is_empty()) {
        add(&mut groups, &mut index, "", "", "");
    }
    for z in &g.zones {
        add(&mut groups, &mut index, &z.id, &z.name, &z.color);
    }
    let mut zone_of: HashMap<String, usize> = HashMap::with_capacity(g.nodes.len());
    for n in &g.nodes {
        // A zone the graph never declared: parked with the unzoned ones.
        let gi = match index.get(&n.zone).or_else(|| index.get("")) {
            Some(&gi) => gi,
            None => add(&mut groups, &mut index, "", "", ""),
        };
        groups[gi].nodes.push(n.clone());
        zone_of.insert(n.id.clone(), gi);
    }
    let empty: std::collections::HashSet<&str> = g.zones.iter().filter(|z| z.empty).map(|z| z.id.as_str()).collect();
    let mut empties = Vec::new();
    let mut kept = Vec::new();
    let mut remap = HashMap::new();
    for (i, mut z) in groups.into_iter().enumerate() {
        if z.nodes.is_empty() {
            if !z.id.is_empty() && empty.contains(z.id.as_str()) {
                empties.push(z);
            }
            continue;
        }
        remap.insert(i, kept.len());
        z.idx = kept.len();
        kept.push(z);
    }
    for gi in zone_of.values_mut() {
        *gi = remap[gi];
    }
    (kept, empties, zone_of)
}

// ---- the zone graph ----

/// The crossing edges aggregated, sorted so everything downstream is
/// reproducible.
fn zone_links(g: &Graph, zone_of: &HashMap<String, usize>) -> Vec<ZoneDep> {
    let mut weight: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for e in &g.edges {
        if let (Some(&f), Some(&t)) = (zone_of.get(&e.from), zone_of.get(&e.to)) {
            if f != t {
                *weight.entry((f, t)).or_default() += 1;
            }
        }
    }
    weight.into_iter().map(|((from, to), weight)| ZoneDep { from, to, weight }).collect()
}

/// Each zone's column: one past the deepest zone it depends on. Of two zones
/// exchanging datasets both ways, the lighter direction is dropped, which keeps
/// the one carrying the shape.
fn rank_zones(groups: &mut [ZoneGroup], links: &[ZoneDep]) {
    let weight: HashMap<(usize, usize), usize> = links.iter().map(|l| ((l.from, l.to), l.weight)).collect();
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
    for l in links {
        let back = weight.get(&(l.to, l.from)).copied().unwrap_or(0);
        if back > l.weight || (back == l.weight && l.to < l.from) {
            continue;
        }
        succ[l.from].push(l.to);
    }
    // Longest path, relaxed over an order that respects what is left of the
    // DAG; the visiting set ignores the edge that closes a longer cycle.
    fn walk(v: usize, succ: &[Vec<usize>], state: &mut [u8], order: &mut Vec<usize>) {
        if state[v] != 0 {
            return;
        }
        state[v] = 1;
        for &w in &succ[v] {
            if state[w] != 1 {
                walk(w, succ, state, order);
            }
        }
        state[v] = 2;
        order.push(v);
    }
    let mut state = vec![0u8; groups.len()];
    let mut order = Vec::with_capacity(groups.len());
    for v in 0..groups.len() {
        walk(v, &succ, &mut state, &mut order);
    }
    for &v in order.iter().rev() {
        for &w in &succ[v] {
            if groups[v].rank + 1 > groups[w].rank {
                groups[w].rank = groups[v].rank + 1;
            }
        }
    }
}

/// The zones by rank, each column in its chosen order, as group indices.
pub(crate) fn columns(groups: &[ZoneGroup]) -> Vec<Vec<usize>> {
    let last = groups.iter().map(|z| z.rank).max().unwrap_or(0);
    let mut out = vec![Vec::new(); last + 1];
    for (i, z) in groups.iter().enumerate() {
        out[z.rank].push(i);
    }
    for column in &mut out {
        column.sort_by_key(|&i| groups[i].order);
    }
    out
}

/// The vertical order inside each column, by the weighted mean position of the
/// zones each one exchanges with. A handful of zones: a few sweeps converge.
fn order_zones(groups: &mut [ZoneGroup], links: &[ZoneDep]) {
    let mut near: Vec<Vec<(usize, usize)>> = vec![Vec::new(); groups.len()];
    for l in links {
        near[l.from].push((l.to, l.weight));
        near[l.to].push((l.from, l.weight));
    }
    let mut by_rank = columns(groups);
    for column in &by_rank {
        for (i, &z) in column.iter().enumerate() {
            groups[z].order = i;
        }
    }
    let mut position = vec![0.0f64; groups.len()];
    for _ in 0..3 {
        for z in groups.iter() {
            position[z.idx] = z.order as f64;
        }
        for column in &mut by_rank {
            if column.len() < 2 {
                continue;
            }
            let key: HashMap<usize, f64> =
                column.iter().map(|&z| (z, weighted_mean(&near[groups[z].idx], &position, position[groups[z].idx]))).collect();
            column.sort_by(|a, b| key[a].partial_cmp(&key[b]).unwrap());
            for (i, &z) in column.iter().enumerate() {
                groups[z].order = i;
                position[groups[z].idx] = i as f64;
            }
        }
    }
}

/// The value at each link's far end, weighted by how much the two zones
/// exchange; with nothing linked it keeps its own.
fn weighted_mean(near: &[(usize, usize)], value: &[f64], fallback: f64) -> f64 {
    let (mut sum, mut total) = (0.0, 0.0);
    for &(to, w) in near {
        sum += value[to] * w as f64;
        total += w as f64;
    }
    if total == 0.0 { fallback } else { sum / total }
}

// ---- placement ----

/// The boxes on the page, one column per rank, each centred on a common axis:
/// the horizontal axis means "what comes after what", so two zones side by side
/// must mean one feeds the other, and only that.
pub(crate) fn place_zones(groups: &mut [ZoneGroup], opts: &Options) {
    // The title size, set before the widths since it says how much room a name
    // asks for: a share of the shortest box's height, the one that constrains.
    let shortest = groups.iter().map(|z| z.height(opts)).fold(f64::INFINITY, f64::min);
    if shortest.is_finite() {
        for z in groups.iter_mut() {
            z.title_flow = opts.zone_title_share * shortest;
        }
    }
    let by_rank = columns(groups);
    place_ranks(groups, &by_rank, opts);
    centre_columns(groups, &by_rank, opts);
    normalise(groups);
}

/// Every box's position: one column per rank, each stacked from y = 0. A rank
/// wraps into several columns only when it is an outlier on both counts — at
/// least `zone_wrap_min` zones, and more than twice as tall as the tallest rank
/// holding fewer — its columns `zone_gap_y` apart so it reads as one block.
fn place_ranks(groups: &mut [ZoneGroup], by_rank: &[Vec<usize>], opts: &Options) {
    let stacked = |groups: &[ZoneGroup], column: &[usize]| {
        column.iter().enumerate().fold(0.0, |h, (i, &z)| h + if i > 0 { opts.zone_gap_y } else { 0.0 } + groups[z].height(opts))
    };
    let mut limit = opts.zone_wrap_min as f64 * (opts.zone_min_h + opts.zone_gap_y);
    for column in by_rank {
        if column.len() < opts.zone_wrap_min {
            limit = limit.max(2.0 * stacked(groups, column));
        }
    }
    let (mut x, mut lane_start, mut lane, mut col) = (0.0f64, 0.0f64, 0usize, 0usize);
    for column in by_rank {
        // A lane's columns stand further from the next lane's, and a lane is
        // never narrower than the longest of the headers.
        if let Some(&first) = column.first() {
            if groups[first].lane != lane {
                lane = groups[first].lane;
                x += opts.lane_gap_x;
                x = x.max(lane_start + opts.lane_min);
                lane_start = x;
            }
        }
        let w = column.iter().map(|&z| groups[z].intrinsic_w(opts)).fold(0.0, f64::max);
        let h = stacked(groups, column);
        let wraps = if column.len() >= opts.zone_wrap_min && h > limit { (h / limit).ceil() as usize } else { 1 };
        let per = column.len().div_ceil(wraps).max(1);
        let mut start = 0;
        while start < column.len() {
            if start > 0 {
                x += w + opts.zone_gap_y;
            }
            let mut y = 0.0;
            for &z in &column[start..(start + per).min(column.len())] {
                // Every box of a column at the width of the widest: a column of
                // aligned boxes reads as a column, one of different sizes as a
                // mess.
                let g = &mut groups[z];
                g.col_w = w;
                g.x = x;
                g.y = y;
                g.col = col;
                y += g.height(opts) + opts.zone_gap_y;
            }
            col += 1;
            start += per;
        }
        x += w + opts.zone_gap_x;
    }
}

/// Every rank on one horizontal axis: the middle of its block of boxes at the
/// middle of the tallest rank — a lens rather than a staircase.
fn centre_columns(groups: &mut [ZoneGroup], by_rank: &[Vec<usize>], opts: &Options) {
    let heights: Vec<f64> =
        by_rank.iter().map(|c| c.iter().map(|&z| groups[z].y + groups[z].height(opts)).fold(0.0, f64::max)).collect();
    let tallest = heights.iter().copied().fold(0.0, f64::max);
    for (r, column) in by_rank.iter().enumerate() {
        for &z in column {
            groups[z].y += (tallest - heights[r]) / 2.0;
        }
    }
}

/// The arrangement translated to start at the origin.
fn normalise(groups: &mut [ZoneGroup]) {
    let min_x = groups.iter().map(|z| z.x).fold(f64::INFINITY, f64::min);
    let min_y = groups.iter().map(|z| z.y).fold(f64::INFINITY, f64::min);
    if min_x.is_infinite() {
        return;
    }
    for z in groups {
        z.x -= min_x;
        z.y -= min_y;
    }
}

// ---- assembly ----

/// Every zone's own layout translated into flow space, the boxes recorded, and
/// one link per pair of zones for everything running between them.
fn assemble(g: &Graph, groups: &mut [ZoneGroup], zone_of: &HashMap<String, usize>, links: &[ZoneDep], opts: &Options) -> LayoutResult {
    let mut out = LayoutResult::default();
    for z in groups.iter() {
        let (ox, oy) = z.origin(opts);
        append_shifted(&mut out, &z.res, ox, oy);
        out.crossings += z.res.crossings;
        let (datasets, recipes, others) = z.counts();
        let b = ZoneBox {
            id: z.id.clone(),
            name: z.name.clone(),
            color: z.color.clone(),
            x: z.x,
            y: z.y,
            w: z.width(opts),
            h: z.height(opts),
            datasets,
            recipes,
            others,
            empty: false,
        };
        out.width = out.width.max(b.x + b.w);
        out.height = out.height.max(b.y + b.h);
        out.zones.push(b);
    }
    take_proxies(&mut out, groups);
    let placed: HashMap<&str, Node> = out.nodes.iter().map(|n| (n.id.as_str(), n.clone())).collect();
    let mut cross = Vec::new();
    for e in &g.edges {
        let (Some(f), Some(t)) = (zone_of.get(&e.from), zone_of.get(&e.to)) else { continue };
        if f == t {
            continue;
        }
        if let (Some(a), Some(b)) = (placed.get(e.from.as_str()), placed.get(e.to.as_str())) {
            cross.push(Edge { from: e.from.clone(), to: e.to.clone(), points: between_nodes(a, b), reversed: false, cross: true });
        }
    }
    out.edges.extend(cross);
    for l in links {
        let (a, b) = (&groups[l.from], &groups[l.to]);
        out.zone_links.push(ZoneLink { from: a.id.clone(), to: b.id.clone(), count: l.weight, points: route_zone_link(a, b, opts) });
    }
    out.nodes.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// A crossing edge anchored on the sides of the two cards that face each other.
fn between_nodes(a: &Node, b: &Node) -> Vec<Point> {
    let p = |x, y| Point { x, y };
    if b.x >= a.x + a.w {
        vec![p(a.x + a.w, a.y + a.h / 2.0), p(b.x, b.y + b.h / 2.0)]
    } else if b.x + b.w <= a.x {
        vec![p(a.x, a.y + a.h / 2.0), p(b.x + b.w, b.y + b.h / 2.0)]
    } else if b.y >= a.y {
        vec![p(a.x + a.w / 2.0, a.y + a.h), p(b.x + b.w / 2.0, b.y)]
    } else {
        vec![p(a.x + a.w / 2.0, a.y), p(b.x + b.w / 2.0, b.y + b.h)]
    }
}

/// A zone link straight from one anchor to the other, the one running against
/// the flow bowed aside so two zones feeding each other read as two lanes.
fn route_zone_link(a: &ZoneGroup, b: &ZoneGroup, opts: &Options) -> Vec<Point> {
    let points = vec![anchor(a, b, opts), anchor(b, a, opts)];
    if against(a, b) { bow(points, opts.zone_bow) } else { points }
}

/// The middle of the side facing the other zone, on the border itself.
fn anchor(z: &ZoneGroup, towards: &ZoneGroup, opts: &Options) -> Point {
    let (w, h) = (z.width(opts), z.height(opts));
    if towards.rank > z.rank {
        Point { x: z.x + w, y: z.y + h / 2.0 }
    } else if towards.rank < z.rank {
        Point { x: z.x, y: z.y + h / 2.0 }
    } else if towards.y > z.y {
        Point { x: z.x + w / 2.0, y: z.y + h }
    } else {
        Point { x: z.x + w / 2.0, y: z.y }
    }
}

/// Upstream in the ranks, or upwards inside a column.
fn against(a: &ZoneGroup, b: &ZoneGroup) -> bool {
    if a.rank != b.rank { b.rank < a.rank } else { b.y < a.y }
}

/// Go's math.Hypot, to the bit: the arrangement must land where it always has.
pub(crate) fn go_hypot(p: f64, q: f64) -> f64 {
    let (mut p, mut q) = (p.abs(), q.abs());
    if p.is_infinite() || q.is_infinite() {
        return f64::INFINITY;
    }
    if p.is_nan() || q.is_nan() {
        return f64::NAN;
    }
    if p < q {
        std::mem::swap(&mut p, &mut q);
    }
    if p == 0.0 {
        return 0.0;
    }
    q /= p;
    p * (1.0 + q * q).sqrt()
}

/// A link bent aside at its middle, its ends where they are.
fn bow(points: Vec<Point>, by: f64) -> Vec<Point> {
    let (first, last) = (points[0], points[points.len() - 1]);
    let (dx, dy) = (last.x - first.x, last.y - first.y);
    let d = go_hypot(dx, dy);
    if d == 0.0 {
        return points;
    }
    let mid = Point { x: (first.x + last.x) / 2.0 + dy / d * by, y: (first.y + last.y) / 2.0 - dx / d * by };
    vec![first, mid, last]
}

#[cfg(test)]
mod tests;
