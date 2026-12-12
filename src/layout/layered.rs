//! Left-to-right layered positions for a flow graph.
//!
//! The classic Sugiyama pipeline: break cycles, assign layers, route long edges
//! through virtual nodes, order each layer to reduce crossings, then assign
//! cross-axis coordinates. It returns final coordinates, so the renderer never
//! computes geometry — that split is what keeps large flows interactive.
//!
//! Flows read left to right in Dataiku, so layers advance along X and ordering
//! within a layer spreads along Y. Every step is the Go client's, in the same
//! floating-point order, so a flow lands where it always has.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::gorand::GoRand;
use super::lanes::Lane;
use super::text::{LABEL_FONT, RECIPE_FONT, RECIPE_PAD, label_width, mono_width, recipe_label};
use crate::model::{Graph, Node as GNode, NodeKind};

/// Spacing. Zero values are replaced by the defaults, so callers set only the
/// fields they care about. The fields are the Go client's, documented there at
/// length; the short of it is kept here.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub node_width: f64,
    pub node_height: f64,
    /// How wide a card may grow to hold its name whole: past it one long name
    /// would set the width of every card in its column.
    pub node_width_max: f64,
    /// What a card spends around its name.
    pub label_pad: f64,
    /// Scales the measured advance table (1, or what a golden recorded).
    pub char_scale: f64,
    /// The smallest recipe: a pill carrying its operation.
    pub recipe_width: f64,
    pub recipe_height: f64,
    /// The gap between layers where edges fan out; a gap of straight runs
    /// shrinks to `straight_share` of it.
    pub layer_gap: f64,
    pub straight_share: f64,
    pub row_gap: f64,
    /// Added between pieces of the flow that share nothing.
    pub branch_gap: f64,
    pub order_sweeps: usize,
    pub coord_passes: usize,
    pub zone_gap: f64,
    pub zone_pad: f64,
    pub zone_pad_top: f64,
    pub zone_gap_x: f64,
    pub zone_gap_y: f64,
    pub zone_min_w: f64,
    /// The zone card's measures, so a box is wide enough for its name.
    pub zone_title_share: f64,
    pub zone_title_around: f64,
    pub zone_max_w: f64,
    pub zone_min_h: f64,
    pub zone_spread_max: f64,
    pub zone_bow: f64,
    pub lane_head: f64,
    pub lane_gap_x: f64,
    /// The names the user gave the lanes, by lower-cased colour.
    pub lane_names: HashMap<String, String>,
    /// The lanes of the project a subflow was cut from.
    pub lane_frame: Vec<Lane>,
    /// Set by the lane fitting, never by the caller.
    pub(crate) lane_min: f64,
    pub zone_wrap_min: usize,
}

/// Tuned for the card size the renderer draws.
pub fn default_options() -> Options {
    Options {
        node_width: 210.0,
        // Enough for `int_r_core_spider_t_cartes_nationales_identite`, the
        // longest real name seen.
        node_width_max: 390.0,
        label_pad: 84.0,
        node_height: 46.0,
        recipe_width: 68.0,
        recipe_height: 28.0,
        layer_gap: 160.0,
        straight_share: 0.4,
        row_gap: 28.0,
        branch_gap: 16.0,
        order_sweeps: 4,
        coord_passes: 6,
        zone_gap: 34.0,
        zone_pad: 32.0,
        zone_pad_top: 38.0,
        zone_gap_x: 320.0,
        zone_gap_y: 150.0,
        zone_min_w: 560.0,
        zone_title_share: 0.22,
        zone_title_around: 2.8,
        zone_max_w: 2240.0,
        zone_min_h: 340.0,
        zone_spread_max: 2.0,
        zone_bow: 46.0,
        lane_head: 120.0,
        lane_gap_x: 720.0,
        zone_wrap_min: 24,
        ..Default::default()
    }
}

impl Options {
    pub fn with_defaults(mut self) -> Options {
        let d = default_options();
        macro_rules! fill {
            ($($f:ident),*) => { $( if self.$f <= Default::default() { self.$f = d.$f; } )* };
        }
        fill!(node_width, label_pad, node_height, recipe_width, recipe_height, layer_gap, row_gap, branch_gap,
            order_sweeps, coord_passes, zone_gap, zone_pad, zone_pad_top, zone_gap_x, zone_gap_y, zone_title_share,
            zone_title_around, zone_max_w, zone_min_w, zone_min_h, zone_spread_max, zone_bow, lane_head, lane_gap_x,
            zone_wrap_min);
        if self.node_width_max < self.node_width {
            self.node_width_max = d.node_width_max;
        }
        if self.straight_share <= 0.0 || self.straight_share > 1.0 {
            self.straight_share = d.straight_share;
        }
        self
    }
}

/// A position in flow space. The renderer applies pan and zoom on top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A laid-out node; x, y is its top-left corner.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Node {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub layer: usize,
    pub order: usize,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A laid-out edge, from the source's right edge to the target's left edge,
/// through any virtual nodes; the renderer turns it into a spline.
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub points: Vec<Point>,
    /// A back edge reversed to break a cycle.
    pub reversed: bool,
    /// A dependency that leaves its zone: kept for lineage and counts, drawn
    /// once per pair of zones as a link rather than one by one.
    #[serde(skip_serializing_if = "is_false")]
    pub cross: bool,
}

/// Everything running from one zone to another, drawn once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ZoneLink {
    /// Zone IDs, "" for the default zone.
    pub from: String,
    pub to: String,
    /// The object-level dependencies it stands for.
    pub count: usize,
    pub points: Vec<Point>,
}

/// An object of another zone drawn again inside a zone whose recipes read or
/// write it, so that a recipe's inputs are beside it. Not an object: `of` is
/// the one it stands for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Proxy {
    pub id: String,
    pub of: String,
    pub zone: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub edges: Vec<Edge>,
}

/// A complete layout, with the bounding box the renderer fits to the viewport.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LayoutResult {
    #[serde(serialize_with = "crate::dss::null_empty")]
    pub nodes: Vec<Node>,
    #[serde(serialize_with = "crate::dss::null_empty")]
    pub edges: Vec<Edge>,
    pub width: f64,
    pub height: f64,
    /// The edge crossings of the chosen ordering: a jump usually means a
    /// shortcut edge appeared rather than a regression.
    pub crossings: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<ZoneBox>,
    #[serde(rename = "zoneLinks", skip_serializing_if = "Vec::is_empty")]
    pub zone_links: Vec<ZoneLink>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<Lane>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proxies: Vec<Proxy>,
}

/// One flow zone's box, in the nodes' coordinate space, with what it holds —
/// pulled back far enough a zone is drawn as a card and the counts are all
/// that is left to say about it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ZoneBox {
    /// "" for the objects DSS puts in no zone.
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub datasets: usize,
    pub recipes: usize,
    pub others: usize,
    /// Holds nothing at all: on a shelf under the arrangement, since it has no
    /// edge to earn a rank.
    #[serde(skip_serializing_if = "is_false")]
    pub empty: bool,
}

/// How much room an object takes: what it is decides the shape, what it is
/// called the width. A recipe is a chip carrying an operation.
pub(crate) fn size_of(n: &GNode, opts: &Options) -> (f64, f64) {
    if n.kind == NodeKind::Recipe {
        let w = RECIPE_PAD + label_width(&recipe_label(n), opts.char_scale) * RECIPE_FONT / 12.0;
        return (w.round().max(opts.recipe_width), opts.recipe_height);
    }
    let label = if n.name.is_empty() { &n.id } else { &n.name };
    let w = (opts.label_pad + mono_width(label, LABEL_FONT)).max(opts.node_width).min(opts.node_width_max);
    (w, opts.node_height)
}

/// A node of the working graph: a real node or a virtual one standing in for
/// one hop of a long edge. Kept in an arena, referred to by index.
#[derive(Clone, Debug)]
struct VNode {
    real: Option<usize>,
    layer: usize,
    order: usize,
    y: f64,
    /// Virtual nodes weigh more so that long edges come out straight.
    weight: f64,
}

/// How an original edge was split across virtual nodes.
#[derive(Clone, Debug)]
struct Segment {
    edge_index: usize,
    from: usize,
    to: usize,
    virtuals: Vec<usize>,
    reversed: bool,
}

struct Work {
    v: Vec<VNode>,
    layers: Vec<Vec<usize>>,
    /// Neighbours in the previous and next layer, by arena index.
    prev: Vec<Vec<usize>>,
    next: Vec<Vec<usize>>,
}

/// Lays out the graph. It never fails: an empty graph yields an empty result,
/// and disconnected components are laid out rather than dropped.
pub fn compute(g: &Graph, opts: &Options) -> LayoutResult {
    let opts = opts.clone().with_defaults();
    if g.nodes.is_empty() {
        return LayoutResult::default();
    }
    if !g.zones.is_empty() {
        return super::zoned::compute_zoned(g, &opts);
    }
    compute_plain(g, &opts)
}

/// The layered pipeline over a whole graph: directly when a project has no
/// zones, and once per zone when it has.
pub(crate) fn compute_plain(g: &Graph, opts: &Options) -> LayoutResult {
    let opts = opts.clone().with_defaults();
    if g.nodes.is_empty() {
        return LayoutResult::default();
    }
    let reversed = break_cycles(g);
    let layers = assign_layers(g, &reversed);
    let (mut work, segments) = build_work(g, &layers, &reversed);
    let crossings = order_layers(&mut work, &opts);
    assign_coords(&mut work, &opts);
    let mut res = emit(g, &work, &segments, &opts);
    res.crossings = crossings;
    res
}

/// The edges that close a cycle. DSS flows are acyclic by construction, but
/// cross-project flows have produced cycles, and a layering that assumes
/// acyclicity would not terminate on them. Iterative DFS: flows get deep.
fn break_cycles(g: &Graph) -> Vec<bool> {
    let n = g.nodes.len();
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, e) in g.edges.iter().enumerate() {
        out[g.index(&e.from).unwrap()].push(i);
    }
    let mut state = vec![0u8; n]; // white, grey (on the stack), black
    let mut reversed = vec![false; g.edges.len()];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        while let Some(top) = stack.last_mut() {
            let (node, next) = *top;
            if next >= out[node].len() {
                state[node] = 2;
                stack.pop();
                continue;
            }
            top.1 += 1;
            let ei = out[node][next];
            let to = g.index(&g.edges[ei].to).unwrap();
            match state[to] {
                1 => reversed[ei] = true,
                0 => {
                    state[to] = 1;
                    stack.push((to, 0));
                }
                _ => {}
            }
        }
    }
    reversed
}

fn edge_ends(g: &Graph, ei: usize, reversed: &[bool]) -> (usize, usize) {
    let e = &g.edges[ei];
    let (f, t) = (g.index(&e.from).unwrap(), g.index(&e.to).unwrap());
    if reversed[ei] { (t, f) } else { (f, t) }
}

/// The longest-path layer of every node, then the sources pulled forward to
/// just before their earliest consumer.
fn assign_layers(g: &Graph, reversed: &[bool]) -> Vec<usize> {
    let n = g.nodes.len();
    let mut indeg = vec![0usize; n];
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for ei in 0..g.edges.len() {
        let (f, t) = edge_ends(g, ei, reversed);
        if f == t {
            continue;
        }
        succ[f].push(t);
        indeg[t] += 1;
    }
    let original = indeg.clone();
    let mut layer = vec![0usize; n];
    let mut queue: std::collections::VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    while let Some(v) = queue.pop_front() {
        for &w in &succ[v] {
            if layer[v] + 1 > layer[w] {
                layer[w] = layer[v] + 1;
            }
            indeg[w] -= 1;
            if indeg[w] == 0 {
                queue.push_back(w);
            }
        }
    }
    tighten_sources(&mut layer, &succ, &original);
    layer
}

/// Every node with no predecessor moved to just before its earliest consumer:
/// longest-path layering puts all of them in layer 0, a column of every input
/// dataset an arm's length from the recipe that reads it.
fn tighten_sources(layer: &mut [usize], succ: &[Vec<usize>], indeg: &[usize]) {
    for v in 0..layer.len() {
        if indeg[v] != 0 || succ[v].is_empty() {
            continue;
        }
        let earliest = succ[v].iter().map(|&w| layer[w]).min().unwrap();
        if earliest >= 1 && earliest - 1 > layer[v] {
            layer[v] = earliest - 1;
        }
    }
}

/// The working graph: real nodes in graph order, then one virtual node per
/// intermediate layer of every long edge; the adjacency between layers.
fn build_work(g: &Graph, layers: &[usize], reversed: &[bool]) -> (Work, Vec<Segment>) {
    let max_layer = layers.iter().copied().max().unwrap_or(0);
    let mut w = Work { v: Vec::new(), layers: vec![Vec::new(); max_layer + 1], prev: Vec::new(), next: Vec::new() };
    for (i, &l) in layers.iter().enumerate() {
        w.v.push(VNode { real: Some(i), layer: l, order: 0, y: 0.0, weight: 1.0 });
        w.layers[l].push(i);
    }
    let mut segments = Vec::with_capacity(g.edges.len());
    for ei in 0..g.edges.len() {
        let (f, t) = edge_ends(g, ei, reversed);
        if f == t {
            continue;
        }
        let mut seg = Segment { edge_index: ei, from: f, to: t, virtuals: Vec::new(), reversed: reversed[ei] };
        for l in layers[f] + 1..layers[t] {
            let id = w.v.len();
            w.v.push(VNode { real: None, layer: l, order: 0, y: 0.0, weight: 8.0 });
            w.layers[l].push(id);
            seg.virtuals.push(id);
        }
        segments.push(seg);
    }
    for layer in &w.layers {
        for (i, &id) in layer.iter().enumerate() {
            w.v[id].order = i;
        }
    }
    w.prev = vec![Vec::new(); w.v.len()];
    w.next = vec![Vec::new(); w.v.len()];
    for seg in &segments {
        let chain: Vec<usize> = std::iter::once(seg.from).chain(seg.virtuals.iter().copied()).chain([seg.to]).collect();
        for pair in chain.windows(2) {
            w.next[pair[0]].push(pair[1]);
            w.prev[pair[1]].push(pair[0]);
        }
    }
    (w, segments)
}

/// How many node-sweeps the restarts may spend in all, and how many starts a
/// small flow gets out of it.
const RESTART_BUDGET: usize = 6000;
const MAX_RESTARTS: usize = 24;

/// Crossings reduced with the median heuristic, sweeping down and up and
/// keeping the best arrangement seen. Sweeping settles in the nearest local
/// minimum, which depends on the order the first layer arrives in, so when a
/// sweep leaves crossings it is tried again from other orders of the first
/// layer — the same ones every time, seeded by the attempt.
fn order_layers(w: &mut Work, opts: &Options) -> usize {
    let initial = w.layers.clone();
    let (mut best, mut best_cross) = sweeps(w, opts);
    let nodes = w.v.len();
    let starts = if nodes > 0 { (RESTART_BUDGET / nodes).min(MAX_RESTARTS) } else { 0 };
    let mut attempt = 1;
    while attempt <= starts && best_cross > 0 && !w.layers.is_empty() && w.layers[0].len() > 1 {
        restore(w, &initial);
        let mut rng = GoRand::new(attempt as i64);
        rng.shuffle(&mut w.layers[0]);
        for (i, &v) in w.layers[0].iter().enumerate() {
            w.v[v].order = i;
        }
        let (arrangement, c) = sweeps(w, opts);
        if c < best_cross {
            best = arrangement;
            best_cross = c;
        }
        attempt += 1;
    }
    restore(w, &best);
    best_cross
}

/// The median sweeps from the current order, and the best arrangement seen.
fn sweeps(w: &mut Work, opts: &Options) -> (Vec<Vec<usize>>, usize) {
    let mut best = w.layers.clone();
    let mut best_cross = count_all_crossings(w);
    for _ in 0..opts.order_sweeps {
        for l in 1..w.layers.len() {
            sort_by_median(w, l, true);
        }
        for l in (0..w.layers.len().saturating_sub(1)).rev() {
            sort_by_median(w, l, false);
        }
        let c = count_all_crossings(w);
        if c < best_cross {
            best_cross = c;
            best = w.layers.clone();
        }
    }
    (best, best_cross)
}

/// One layer reordered by the median position of each node's neighbours on one
/// side; a node with none holds its position, and equal medians keep the
/// previous order so sweeps do not oscillate.
fn sort_by_median(w: &mut Work, l: usize, prev: bool) {
    let mut keys: Vec<(usize, f64)> = w.layers[l]
        .iter()
        .map(|&v| {
            let side = if prev { &w.prev[v] } else { &w.next[v] };
            if side.is_empty() {
                return (v, w.v[v].order as f64);
            }
            let mut pos: Vec<f64> = side.iter().map(|&n| w.v[n].order as f64).collect();
            pos.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let m = pos.len() / 2;
            let med = if pos.len() % 2 == 0 { (pos[m - 1] + pos[m]) / 2.0 } else { pos[m] };
            (v, med)
        })
        .collect();
    keys.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    for (i, (v, _)) in keys.into_iter().enumerate() {
        w.layers[l][i] = v;
        w.v[v].order = i;
    }
}

fn count_all_crossings(w: &Work) -> usize {
    (0..w.layers.len().saturating_sub(1)).map(|l| count_crossings(w, l)).sum()
}

/// Crossing pairs among the links leaving one layer: inversions in the sequence
/// of target orders read in source order, each source's own targets sorted —
/// a fan from one node cannot self-cross.
fn count_crossings(w: &Work, l: usize) -> usize {
    let mut seq = Vec::new();
    for &u in &w.layers[l] {
        let mut orders: Vec<usize> = w.next[u].iter().map(|&t| w.v[t].order).collect();
        orders.sort_unstable();
        seq.extend(orders);
    }
    count_inversions(&mut seq)
}

/// A merge sort that tallies inversions, O(n log n).
fn count_inversions(a: &mut [usize]) -> usize {
    if a.len() < 2 {
        return 0;
    }
    let mid = a.len() / 2;
    let mut count = count_inversions(&mut a[..mid]) + count_inversions(&mut a[mid..]);
    let mut buf = Vec::with_capacity(a.len());
    let (mut i, mut j) = (0, mid);
    while i < mid && j < a.len() {
        if a[i] <= a[j] {
            buf.push(a[i]);
            i += 1;
        } else {
            buf.push(a[j]);
            j += 1;
            count += mid - i;
        }
    }
    buf.extend_from_slice(&a[i..mid]);
    buf.extend_from_slice(&a[j..]);
    a.copy_from_slice(&buf);
    count
}

fn restore(w: &mut Work, saved: &[Vec<usize>]) {
    for (l, layer) in saved.iter().enumerate() {
        w.layers[l].copy_from_slice(layer);
        for (j, &v) in layer.iter().enumerate() {
            w.v[v].order = j;
        }
    }
}

/// The cross-axis coordinate: evenly spaced rows relaxed towards the weighted
/// mean of their neighbours, the minimum separation restored after every pass.
/// The order crossing reduction chose is fixed. Each connected piece is placed
/// on its own, then the pieces are stacked: relaxed together, pieces that share
/// nothing pushed each other around through the layers they share.
fn assign_coords(w: &mut Work, opts: &Options) {
    let step = opts.node_height + opts.row_gap;
    let pieces = split_pieces(w);
    for piece in &pieces {
        relax_piece(w, piece, step, opts);
    }
    stack_pieces(w, &pieces, step, opts.branch_gap);
}

fn relax_piece(w: &mut Work, piece: &[Vec<usize>], step: f64, opts: &Options) {
    for layer in piece {
        for (i, &v) in layer.iter().enumerate() {
            w.v[v].y = i as f64 * step;
        }
    }
    for pass in 0..opts.coord_passes {
        // Alternate direction so neither end of the flow dominates.
        if pass % 2 == 0 {
            for l in 1..piece.len() {
                relax(w, &piece[l], true);
                separate(w, &piece[l], step);
            }
        } else {
            for l in (0..piece.len().saturating_sub(1)).rev() {
                relax(w, &piece[l], false);
                separate(w, &piece[l], step);
            }
        }
    }
}

/// Each connected piece as its own set of layers, in the order the eye found
/// them: by the mean of their nodes' relative positions in their layers.
fn split_pieces(w: &Work) -> Vec<Vec<Vec<usize>>> {
    let n = w.v.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for id in 0..n {
        for &m in &w.next[id] {
            let (a, b) = (find(&mut parent, id), find(&mut parent, m));
            parent[a] = b;
        }
    }
    struct Piece {
        layers: Vec<Vec<usize>>,
        at: f64,
        size: usize,
    }
    let mut by_root: HashMap<usize, usize> = HashMap::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for (l, layer) in w.layers.iter().enumerate() {
        for (i, &v) in layer.iter().enumerate() {
            let root = find(&mut parent, v);
            let p = *by_root.entry(root).or_insert_with(|| {
                pieces.push(Piece { layers: vec![Vec::new(); w.layers.len()], at: 0.0, size: 0 });
                pieces.len() - 1
            });
            pieces[p].layers[l].push(v);
            pieces[p].at += (i as f64 + 0.5) / layer.len() as f64;
            pieces[p].size += 1;
        }
    }
    pieces.sort_by(|a, b| (a.at / a.size as f64).partial_cmp(&(b.at / b.size as f64)).unwrap());
    pieces.into_iter().map(|p| p.layers).collect()
}

/// The pieces one under the other, the same distance apart; a piece keeps its
/// own shape.
fn stack_pieces(w: &mut Work, pieces: &[Vec<Vec<usize>>], step: f64, branch: f64) {
    let mut edge = 0.0;
    for (i, piece) in pieces.iter().enumerate() {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for &v in piece.iter().flatten() {
            low = low.min(w.v[v].y);
            high = high.max(w.v[v].y);
        }
        if i == 0 {
            edge = low;
        }
        let shift = edge - low;
        for &v in piece.iter().flatten() {
            w.v[v].y += shift;
        }
        edge = high + shift + step + branch;
    }
}

/// Each node moved to the weighted mean of its neighbours on one side — of its
/// *own* neighbours when it has any, those whose only link on the facing side
/// is to this node, so that a recipe is level with its own table rather than
/// pulled between it and one it shares.
fn relax(w: &mut Work, layer: &[usize], from_prev: bool) {
    for &v in layer {
        let side = if from_prev { &w.prev[v] } else { &w.next[v] };
        if side.is_empty() {
            continue;
        }
        let (mut sum, mut wsum, mut own_sum, mut own_w) = (0.0, 0.0, 0.0, 0.0);
        for &n in side {
            let nv = &w.v[n];
            sum += nv.y * nv.weight;
            wsum += nv.weight;
            let back = if from_prev { &w.next[n] } else { &w.prev[n] };
            if back.len() == 1 {
                own_sum += nv.y * nv.weight;
                own_w += nv.weight;
            }
        }
        w.v[v].y = if own_w > 0.0 { own_sum / own_w } else { sum / wsum };
    }
}

/// The minimum gap restored in the layer's order, moving each node as little as
/// it can — the least-squares placement that keeps order and gap: isotonic
/// regression by pooling adjacent violators on z = y - i·step.
fn separate(w: &mut Work, layer: &[usize], step: f64) {
    let mut runs: Vec<(f64, usize)> = Vec::with_capacity(layer.len());
    for (i, &v) in layer.iter().enumerate() {
        runs.push((w.v[v].y - i as f64 * step, 1));
        while runs.len() > 1 {
            let (last, prev) = (runs[runs.len() - 1], runs[runs.len() - 2]);
            if prev.0 / prev.1 as f64 <= last.0 / last.1 as f64 {
                break;
            }
            runs.truncate(runs.len() - 2);
            runs.push((prev.0 + last.0, prev.1 + last.1));
        }
    }
    let mut i = 0;
    for (sum, count) in runs {
        let base = sum / count as f64;
        for _ in 0..count {
            w.v[layer[i]].y = base + i as f64 * step;
            i += 1;
        }
    }
}

/// The space after each layer, sized by the steepest edge it carries: none
/// gives `straight_share` of the gap, four rows or more all of it.
fn layer_gaps(w: &Work, segments: &[Segment], opts: &Options) -> Vec<f64> {
    if w.layers.len() < 2 {
        return Vec::new();
    }
    let mut rise = vec![0.0f64; w.layers.len() - 1];
    for seg in segments {
        let chain: Vec<usize> = std::iter::once(seg.from).chain(seg.virtuals.iter().copied()).chain([seg.to]).collect();
        for pair in chain.windows(2) {
            let (a, b) = (&w.v[pair[0]], &w.v[pair[1]]);
            let l = a.layer.min(b.layer);
            if l >= rise.len() {
                continue;
            }
            let dy = (a.y - b.y).abs();
            if dy > rise[l] {
                rise[l] = dy;
            }
        }
    }
    let full = 4.0 * (opts.node_height + opts.row_gap);
    rise.iter()
        .map(|dy| opts.layer_gap * (opts.straight_share + (1.0 - opts.straight_share) * (dy / full).min(1.0)))
        .collect()
}

/// The working graph as the public result, in positive coordinates, each edge's
/// polyline rebuilt.
fn emit(g: &Graph, w: &Work, segments: &[Segment], opts: &Options) -> LayoutResult {
    let mut min_y = w.v.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
    if min_y.is_infinite() {
        min_y = 0.0;
    }
    // A column is as wide as the widest thing in it, so a layer of recipes
    // takes a recipe's width rather than a dataset's.
    let gaps = layer_gaps(w, segments, opts);
    let mut column_w = vec![0.0; w.layers.len()];
    let mut column_x = vec![0.0; w.layers.len()];
    let mut x = 0.0;
    for (l, layer) in w.layers.iter().enumerate() {
        let mut cw = 0.0f64;
        for &v in layer {
            if let Some(r) = w.v[v].real {
                let (nw, _) = size_of(&g.nodes[r], opts);
                if nw > cw {
                    cw = nw;
                }
            }
        }
        if cw == 0.0 {
            // Only there to route long edges through.
            cw = opts.recipe_width;
        }
        column_w[l] = cw;
        column_x[l] = x;
        x += cw;
        if l < gaps.len() {
            x += gaps[l];
        }
    }
    let mut nodes = Vec::with_capacity(g.nodes.len());
    let mut placed: HashMap<usize, Node> = HashMap::new();
    let (mut max_x, mut max_y) = (0.0f64, 0.0f64);
    for layer in &w.layers {
        for &v in layer {
            let vn = &w.v[v];
            let Some(r) = vn.real else { continue };
            let (mut nw, nh) = size_of(&g.nodes[r], opts);
            // Every card of a column at the width of the most demanding one,
            // so edges leave from one abscissa; recipe chips keep their own.
            if g.nodes[r].kind != NodeKind::Recipe {
                nw = column_w[vn.layer];
            }
            let n = Node {
                id: g.nodes[r].id.clone(),
                x: column_x[vn.layer] + (column_w[vn.layer] - nw) / 2.0,
                y: vn.y - min_y + (opts.node_height - nh) / 2.0,
                w: nw,
                h: nh,
                layer: vn.layer,
                order: vn.order,
            };
            if n.x + n.w > max_x {
                max_x = n.x + n.w;
            }
            if n.y + n.h > max_y {
                max_y = n.y + n.h;
            }
            placed.insert(v, n.clone());
            nodes.push(n);
        }
    }
    nodes.sort_by(|a, b| a.layer.cmp(&b.layer).then(a.order.cmp(&b.order)).then_with(|| a.id.cmp(&b.id)));
    let mut edges = Vec::with_capacity(segments.len());
    for seg in segments {
        let e = &g.edges[seg.edge_index];
        let (Some(from), Some(to)) = (placed.get(&seg.from), placed.get(&seg.to)) else { continue };
        let mut pts = Vec::with_capacity(2 * seg.virtuals.len() + 2);
        pts.push(Point { x: from.x + from.w, y: from.y + from.h / 2.0 });
        // A virtual node crosses its column as a flat run, so every bend stays
        // in the gap between columns.
        for &v in &seg.virtuals {
            let vn = &w.v[v];
            let y = vn.y - min_y + opts.node_height / 2.0;
            pts.push(Point { x: column_x[vn.layer], y });
            pts.push(Point { x: column_x[vn.layer] + column_w[vn.layer], y });
        }
        pts.push(Point { x: to.x, y: to.y + to.h / 2.0 });
        edges.push(Edge { from: e.from.clone(), to: e.to.clone(), points: pts, reversed: seg.reversed, cross: false });
    }
    LayoutResult { nodes, edges, width: max_x, height: max_y, ..Default::default() }
}

/// Unused today, kept for the callers that want a layout's nodes by ID.
pub fn by_id(res: &LayoutResult) -> BTreeMap<&str, &Node> {
    res.nodes.iter().map(|n| (n.id.as_str(), n)).collect()
}

#[cfg(test)]
pub(crate) mod tests;
