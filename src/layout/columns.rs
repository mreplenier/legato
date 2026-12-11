//! The column lineage of a dataset, laid out: tables in layers, their columns as
//! rows, a link from a row to a row.
//!
//! Not the flow's layout with taller cards: the wires end on rows, so what has
//! to be ordered to keep them apart is the rows inside each table as much as the
//! tables in each layer. The table asked about keeps its schema's order — it is
//! the one being read — and every other one is ordered to face it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use super::text::mono_width;

// The measures of a table, in flow units; columns.js draws with the same ones.
// The header is a flow card's height, so a card opening into a table grows
// downwards and its name does not move.
const COL_HEADER: f64 = 46.0;
const COL_ROW: f64 = 24.0;
/// The "+ N more columns" line.
const COL_FOOT: f64 = 22.0;
const COL_PAD_END: f64 = 6.0;
const COL_WIDTH_MIN: f64 = 210.0;
const COL_WIDTH_MAX: f64 = 380.0;
const COL_GAP: f64 = 32.0;
const COL_LAYER_GAP: f64 = 170.0;
const COL_NAME_FONT: f64 = 12.0;
const COL_TYPE_FONT: f64 = 11.0;
/// Lanes, as the flow draws them: a band above for the headers, and a wider
/// gap where one lane's columns give way to the next's.
const COL_LANE_HEAD: f64 = 44.0;
const COL_LANE_GAP: f64 = 240.0;

/// A table to lay out.
#[derive(Clone, Debug, Default)]
pub struct ColBox {
    pub id: String,
    pub title: String,
    pub sub: String,
    pub columns: Vec<ColCell>,
    /// How many columns the box does not show; a line says so.
    pub others: usize,
    pub focus: bool,
    /// The place, from 1, of the flow lane the box's zone stands in; 0 for none.
    pub lane: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColCell {
    pub name: String,
    pub r#type: String,
}

/// A link to lay out.
#[derive(Clone, Debug, Default)]
pub struct ColWire {
    pub from: String,
    pub from_col: String,
    pub to: String,
    pub to_col: String,
}

/// A box where it goes, with the centre line of each row.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColPlacedBox {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub layer: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<ColRowY>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColRowY {
    pub name: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    pub y: f64,
}

/// A wire's two ends: out of the right edge of one row, into the left of the
/// other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ColPlacedWire {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// A lane's run of columns; its header is written in the band above `top`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColPlacedLane {
    #[serde(skip)]
    pub lane: usize,
    pub x: f64,
    pub w: f64,
    pub top: f64,
    pub bottom: f64,
    pub tables: usize,
}

/// The whole picture.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColLayout {
    #[serde(serialize_with = "crate::dss::null_empty")]
    pub boxes: Vec<ColPlacedBox>,
    #[serde(serialize_with = "crate::dss::null_empty")]
    pub wires: Vec<ColPlacedWire>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<ColPlacedLane>,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug)]
struct ColNode {
    b: ColBox,
    w: f64,
    h: f64,
    layer: usize,
    col: usize,
    y: f64,
    rows: Vec<ColCell>,
    row_at: HashMap<String, usize>,
    ins: Vec<usize>,
    outs: Vec<usize>,
    x: f64,
}

impl ColNode {
    fn index(&mut self) {
        self.row_at = self.rows.iter().enumerate().map(|(i, r)| (r.name.to_lowercase(), i)).collect();
    }

    fn row_y(&self, col: &str) -> Option<f64> {
        if col.is_empty() {
            return Some(self.y + self.h / 2.0);
        }
        let i = *self.row_at.get(&col.to_lowercase())?;
        Some(self.y + COL_HEADER + i as f64 * COL_ROW + COL_ROW / 2.0)
    }
}

struct Ctx<'a> {
    nodes: Vec<ColNode>,
    wires: &'a [ColWire],
    index: HashMap<String, usize>,
}

impl Ctx<'_> {
    fn other(&self, n: usize, wi: usize) -> Option<f64> {
        let w = &self.wires[wi];
        if w.from == self.nodes[n].b.id {
            self.nodes[self.index[&w.to]].row_y(&w.to_col)
        } else {
            self.nodes[self.index[&w.from]].row_y(&w.from_col)
        }
    }

    fn own_col(&self, n: usize, wi: usize) -> &str {
        let w = &self.wires[wi];
        if w.from == self.nodes[n].b.id { &w.from_col } else { &w.to_col }
    }

    /// A table's rows reordered by what they are wired to, then where the table
    /// would stand with its wires as level as they can be on average. Rows
    /// first: a table placed on rows still in their old order would be placed
    /// for an order it no longer has.
    fn face(&mut self, n: usize) -> f64 {
        let wired: Vec<usize> = self.nodes[n].ins.iter().chain(&self.nodes[n].outs).copied().collect();
        if !self.nodes[n].b.focus && self.nodes[n].rows.len() > 1 {
            let mut bary: HashMap<String, (f64, f64)> = HashMap::new();
            for &wi in &wired {
                let col = self.own_col(n, wi).to_lowercase();
                if let Some(y) = self.other(n, wi) {
                    let e = bary.entry(col).or_default();
                    e.0 += y;
                    e.1 += 1.0;
                }
            }
            let rows = &self.nodes[n].rows;
            let pos: Vec<f64> = rows
                .iter()
                .map(|r| match bary.get(&r.name.to_lowercase()) {
                    Some(&(s, c)) if c > 0.0 => s / c,
                    _ => f64::INFINITY,
                })
                .collect();
            let mut idx: Vec<usize> = (0..rows.len()).collect();
            idx.sort_by(|&a, &b| pos[a].partial_cmp(&pos[b]).unwrap());
            let sorted: Vec<ColCell> = idx.iter().map(|&k| rows[k].clone()).collect();
            self.nodes[n].rows = sorted;
            self.nodes[n].index();
        }
        let (mut sum, mut cnt) = (0.0, 0.0);
        for &wi in &wired {
            let Some(y) = self.other(n, wi) else { continue };
            let own = self.nodes[n].row_y(self.own_col(n, wi)).unwrap_or(0.0);
            sum += y - (own - self.nodes[n].y);
            cnt += 1.0;
        }
        if cnt == 0.0 { self.nodes[n].y } else { sum / cnt }
    }

    fn sweeps(&mut self, layers: &mut [Vec<usize>], count: usize, pinned: Option<&HashMap<usize, f64>>) {
        for sweep in 0..count {
            let mut order: Vec<usize> = (0..layers.len()).collect();
            if sweep % 2 == 1 {
                order.reverse();
            }
            for li in order {
                let mut desired: HashMap<usize, f64> = HashMap::new();
                for &n in &layers[li].clone() {
                    let y = match pinned.and_then(|p| p.get(&n)) {
                        Some(&y) => y,
                        None => self.face(n),
                    };
                    desired.insert(n, y);
                }
                layers[li].sort_by(|a, b| desired[a].partial_cmp(&desired[b]).unwrap());
                stack(&mut self.nodes, &layers[li], Some(&desired));
            }
        }
    }
}

/// A column lineage placed. Wires and boxes keep their indexes: the n-th wire
/// placed is the n-th wire given.
pub fn layout_columns(boxes: &[ColBox], wires: &[ColWire], char_scale: f64) -> ColLayout {
    let _ = char_scale;
    let mut cx = Ctx { nodes: Vec::with_capacity(boxes.len()), wires, index: HashMap::new() };
    for (i, b) in boxes.iter().enumerate() {
        let (w, h) = col_size(b);
        cx.nodes.push(ColNode {
            b: b.clone(),
            w,
            h,
            layer: 0,
            col: 0,
            y: 0.0,
            rows: b.columns.clone(),
            row_at: HashMap::new(),
            ins: Vec::new(),
            outs: Vec::new(),
            x: 0.0,
        });
        cx.index.insert(b.id.clone(), i);
    }
    for (i, w) in wires.iter().enumerate() {
        if let (Some(&a), Some(&b)) = (cx.index.get(&w.from), cx.index.get(&w.to)) {
            cx.nodes[a].outs.push(i);
            cx.nodes[b].ins.push(i);
        }
    }
    col_layers(&mut cx.nodes, wires, &cx.index);
    let laned = col_columns(&mut cx.nodes);

    let mut layers: Vec<Vec<usize>> = Vec::new();
    for (i, n) in cx.nodes.iter().enumerate() {
        while layers.len() <= n.col {
            layers.push(Vec::new());
        }
        layers[n.col].push(i);
    }
    for layer in &mut layers {
        let nodes = &cx.nodes;
        layer.sort_by(|&a, &b| nodes[b].b.focus.cmp(&nodes[a].b.focus).then_with(|| nodes[a].b.id.cmp(&nodes[b].b.id)));
        stack(&mut cx.nodes, layer, None);
    }
    for n in &mut cx.nodes {
        n.index();
    }
    cx.sweeps(&mut layers, 8, None);

    // A barycentre over both sides puts a chain of tables on a slanted ramp;
    // the chains are lined up instead, each as one block, and what is not in a
    // chain faces them again — Brandes and Köpf's vertical alignment.
    let blocks = col_blocks(&cx);
    if !blocks.is_empty() {
        for _ in 0..4 {
            let mut pinned = HashMap::new();
            for (nodes, rel) in &blocks {
                let sum: f64 = nodes.iter().zip(rel).map(|(&n, r)| cx.nodes[n].y - r).sum();
                let top = sum / nodes.len() as f64;
                for (&n, r) in nodes.iter().zip(rel) {
                    pinned.insert(n, top + r);
                }
            }
            cx.sweeps(&mut layers, 2, Some(&pinned));
        }
    }

    // Columns left to right, each as wide as its widest table, the picture
    // starting at the origin — under the headers' band when there are lanes.
    let mut x = 0.0;
    let mut min_y = f64::INFINITY;
    let mut lane: Option<usize> = None;
    for layer in &layers {
        let Some(&first) = layer.first() else { continue };
        let l = cx.nodes[first].b.lane;
        if lane.is_some_and(|p| p != l) {
            x += COL_LANE_GAP - COL_LAYER_GAP;
        }
        lane = Some(l);
        let mut widest = 0.0f64;
        for &n in layer {
            widest = widest.max(cx.nodes[n].w);
            min_y = min_y.min(cx.nodes[n].y);
        }
        for &n in layer {
            cx.nodes[n].x = x;
        }
        x += widest + COL_LAYER_GAP;
    }
    if min_y.is_infinite() {
        min_y = 0.0;
    }
    if laned {
        min_y -= COL_LANE_HEAD;
    }
    let mut out = ColLayout::default();
    for n in &cx.nodes {
        let y = n.y - min_y;
        let p = ColPlacedBox {
            id: n.b.id.clone(),
            x: n.x,
            y,
            w: n.w,
            h: n.h,
            layer: n.layer,
            rows: n
                .rows
                .iter()
                .enumerate()
                .map(|(i, r)| ColRowY { name: r.name.clone(), r#type: r.r#type.clone(), y: y + COL_HEADER + i as f64 * COL_ROW + COL_ROW / 2.0 })
                .collect(),
        };
        out.width = out.width.max(p.x + p.w);
        out.height = out.height.max(p.y + p.h);
        out.boxes.push(p);
    }
    if laned {
        out.lanes = col_lanes(&cx.nodes, &out.boxes);
    }
    for w in wires {
        let (Some(&a), Some(&b)) = (cx.index.get(&w.from), cx.index.get(&w.to)) else {
            out.wires.push(ColPlacedWire::default());
            continue;
        };
        let (from, to) = (&out.boxes[a], &out.boxes[b]);
        let y1 = cx.nodes[a].row_y(&w.from_col).unwrap_or(0.0);
        let y2 = cx.nodes[b].row_y(&w.to_col).unwrap_or(0.0);
        out.wires.push(ColPlacedWire { x1: from.x + from.w, y1: y1 - min_y, x2: to.x, y2: y2 - min_y });
    }
    out
}

/// A table's room: its name in the header, and the widest row — a name, then
/// its type.
fn col_size(b: &ColBox) -> (f64, f64) {
    let mut w = COL_WIDTH_MIN.max(46.0 + mono_width(&b.title, COL_NAME_FONT) + 16.0);
    for c in &b.columns {
        w = w.max(16.0 + mono_width(&c.name, COL_NAME_FONT) + 16.0 + mono_width(&c.r#type, COL_TYPE_FONT) + 14.0);
    }
    let mut h = COL_HEADER + b.columns.len() as f64 * COL_ROW + COL_PAD_END;
    if b.others > 0 {
        h += COL_FOOT;
    }
    (w.min(COL_WIDTH_MAX), h)
}

/// Longest-path layering over the wires; what a cycle leaves unvisited stays in
/// the first layer. A source is then pulled forward to just before what it feeds.
fn col_layers(nodes: &mut [ColNode], wires: &[ColWire], index: &HashMap<String, usize>) {
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    let mut indeg = vec![0usize; nodes.len()];
    let mut seen = std::collections::HashSet::new();
    for w in wires {
        let (Some(&a), Some(&b)) = (index.get(&w.from), index.get(&w.to)) else { continue };
        if a == b || !seen.insert((a, b)) {
            continue;
        }
        succ[a].push(b);
        indeg[b] += 1;
    }
    let mut queue: std::collections::VecDeque<usize> = (0..nodes.len()).filter(|&i| indeg[i] == 0).collect();
    while let Some(i) = queue.pop_front() {
        for &j in &succ[i] {
            if nodes[i].layer + 1 > nodes[j].layer {
                nodes[j].layer = nodes[i].layer + 1;
            }
            indeg[j] -= 1;
            if indeg[j] == 0 {
                queue.push_back(j);
            }
        }
    }
    for i in 0..nodes.len() {
        if !nodes[i].ins.is_empty() || succ[i].is_empty() {
            continue;
        }
        let nearest = succ[i].iter().map(|&j| nodes[j].layer).min().unwrap();
        if nearest >= 1 && nearest - 1 > nodes[i].layer {
            nodes[i].layer = nearest - 1;
        }
    }
}

/// Every node's column, and whether the boxes stand in lanes: with them, each
/// lane is a run of columns of its own — the layers its tables are in, closed up.
fn col_columns(nodes: &mut [ColNode]) -> bool {
    let laned = nodes.iter().any(|n| n.b.lane > 0);
    for n in nodes.iter_mut() {
        n.col = n.layer;
    }
    if !laned {
        return false;
    }
    let mut used: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for n in nodes.iter() {
        used.entry(n.b.lane).or_default().insert(n.layer);
    }
    let mut at = HashMap::new();
    let mut offset = 0;
    for (l, layers) in &used {
        for (i, k) in layers.iter().enumerate() {
            at.insert((*l, *k), offset + i);
        }
        offset += layers.len();
    }
    for n in nodes.iter_mut() {
        n.col = at[&(n.b.lane, n.layer)];
    }
    true
}

/// Each lane measured over its placed tables.
fn col_lanes(nodes: &[ColNode], placed: &[ColPlacedBox]) -> Vec<ColPlacedLane> {
    let mut by_lane: BTreeMap<usize, ColPlacedLane> = BTreeMap::new();
    for (n, p) in nodes.iter().zip(placed) {
        let l = n.b.lane;
        if l == 0 {
            continue;
        }
        let r = by_lane.entry(l).or_insert_with(|| ColPlacedLane { lane: l, x: p.x, w: p.w, top: p.y, bottom: p.y + p.h, tables: 0 });
        let right = (r.x + r.w).max(p.x + p.w);
        r.x = r.x.min(p.x);
        r.w = right - r.x;
        r.top = r.top.min(p.y);
        r.bottom = r.bottom.max(p.y + p.h);
        r.tables += 1;
    }
    by_lane.into_values().collect()
}

/// The chains: two tables in neighbouring columns are linked when each is the
/// other's main side — the one it shares the most wires with. Each with the
/// offsets that level the wires between neighbours, the median of theirs.
fn col_blocks(cx: &Ctx) -> Vec<(Vec<usize>, Vec<f64>)> {
    let nodes = &cx.nodes;
    let mut count: HashMap<(usize, usize), usize> = HashMap::new();
    let mut pairs = Vec::new();
    for w in cx.wires {
        let (Some(&a), Some(&b)) = (cx.index.get(&w.from), cx.index.get(&w.to)) else { continue };
        if nodes[b].col != nodes[a].col + 1 {
            continue;
        }
        let c = count.entry((a, b)).or_default();
        if *c == 0 {
            pairs.push((a, b));
        }
        *c += 1;
    }
    let mut up: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut down: Vec<Option<usize>> = vec![None; nodes.len()];
    // The first pair met wins a tie.
    for &(a, b) in &pairs {
        let c = count[&(a, b)];
        if down[a].is_none_or(|d| c > count[&(a, d)]) {
            down[a] = Some(b);
        }
        if up[b].is_none_or(|u| c > count[&(u, b)]) {
            up[b] = Some(a);
        }
    }
    let offset = |a: usize, b: usize| -> f64 {
        let mut ds: Vec<f64> = cx
            .wires
            .iter()
            .filter(|w| cx.index.get(&w.from) == Some(&a) && cx.index.get(&w.to) == Some(&b))
            .filter_map(|w| {
                let ya = nodes[a].row_y(&w.from_col)?;
                let yb = nodes[b].row_y(&w.to_col)?;
                Some((ya - nodes[a].y) - (yb - nodes[b].y))
            })
            .collect();
        if ds.is_empty() {
            return 0.0;
        }
        ds.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let m = ds.len() / 2;
        if ds.len() % 2 == 1 { ds[m] } else { (ds[m - 1] + ds[m]) / 2.0 }
    };
    let mut blocks = Vec::new();
    for i in 0..nodes.len() {
        // A chain is walked from its first table.
        if let Some(j) = up[i] {
            if down[j] == Some(i) {
                continue;
            }
        }
        let (mut bn, mut rel) = (vec![i], vec![0.0]);
        let mut at = i;
        while let Some(next) = down[at] {
            if up[next] != Some(at) {
                break;
            }
            bn.push(next);
            rel.push(rel[rel.len() - 1] + offset(at, next));
            at = next;
        }
        if bn.len() > 1 {
            blocks.push((bn, rel));
        }
    }
    blocks
}

/// A layer's boxes one under the other in their order, each as near as it can
/// to where it wants to be, then moved together so that on average they are.
fn stack(nodes: &mut [ColNode], layer: &[usize], desired: Option<&HashMap<usize, f64>>) {
    let Some(desired) = desired else {
        let mut y = 0.0;
        for &n in layer {
            nodes[n].y = y;
            y += nodes[n].h + COL_GAP;
        }
        return;
    };
    let mut prev = f64::NEG_INFINITY;
    let mut shift = 0.0;
    for &n in layer {
        let y = desired[&n].max(prev);
        nodes[n].y = y;
        prev = y + nodes[n].h + COL_GAP;
        shift += desired[&n] - y;
    }
    shift /= layer.len() as f64;
    for &n in layer {
        nodes[n].y += shift;
    }
}

#[cfg(test)]
mod tests;
