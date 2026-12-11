//! layered_test.go, ported: where the layered pipeline and the zones put a
//! flow's cards, boxes, links and proxies. The benchmarks are left aside, and so
//! is `TestCountInversionsDoesNotMutateInput`: `count_inversions` sorts the
//! scratch sequence it is given, on purpose.

use std::collections::HashMap;

use super::super::zoned::{PROXY_PREFIX, ZONE_SUB_RATIO};
use super::{Edge, LayoutResult, Node, Options, Point, Proxy, ZoneBox, compute, count_inversions, default_options};
use crate::model::{Edge as GEdge, Graph, Node as GNode, NodeKind, Zone};

const DS: NodeKind = NodeKind::Dataset;
const RC: NodeKind = NodeKind::Recipe;
const NONE: NodeKind = NodeKind::Unknown;

fn gnode(id: &str, kind: NodeKind) -> GNode {
    GNode { id: id.into(), kind, ..Default::default() }
}

/// A node named after its ID, as most flows here are.
fn named(id: &str, kind: NodeKind) -> GNode {
    GNode { name: id.into(), ..gnode(id, kind) }
}

fn edges(pairs: &[(&str, &str)]) -> Vec<GEdge> {
    pairs.iter().map(|(a, b)| GEdge::new(*a, *b)).collect()
}

fn zone(id: &str, name: &str) -> Zone {
    Zone { id: id.into(), name: name.into(), ..Default::default() }
}

fn by_ref(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn layout(g: &Graph) -> LayoutResult {
    compute(g, &Options::default())
}

/// dataset→recipe→dataset→… of the requested node count, which is the shape a
/// linear DSS flow has.
fn chain(n: usize) -> Graph {
    let nodes = (0..n).map(|i| named(&format!("n{i}"), if i % 2 == 1 { RC } else { DS })).collect();
    let edges = (1..n).map(|i| GEdge::new(format!("n{}", i - 1), format!("n{i}"))).collect();
    Graph::new("TEST", nodes, edges)
}

fn node_by_id<'a>(r: &'a LayoutResult, id: &str) -> &'a Node {
    r.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("node {id:?} missing from layout"))
}

fn centre_y(n: &Node) -> f64 {
    n.y + n.h / 2.0
}

fn assert_level(r: &LayoutResult, rows: &[&[&str]]) {
    for row in rows {
        let want = centre_y(node_by_id(r, row[0]));
        for id in &row[1..] {
            let got = centre_y(node_by_id(r, id));
            assert!((got - want).abs() <= 0.01, "{id}: centre {got:.1}, want {want:.1} level with {}", row[0]);
        }
    }
}

#[test]
fn empty_graph() {
    let got = layout(&Graph::new("TEST", vec![], vec![]));
    assert!(got.nodes.is_empty() && got.edges.is_empty(), "empty graph should yield no nodes, got {got:?}");
}

#[test]
fn chain_layers_advance_left_to_right() {
    let r = layout(&chain(5));
    assert_eq!(r.nodes.len(), 5);
    // Columns are as wide as what stands in them, and a recipe is narrower than
    // a dataset, so the step is not a constant — what has to hold is that each
    // layer clears the one before it by the gap.
    let o = default_options();
    let mut prev = node_by_id(&r, "n0");
    assert_eq!(prev.x, 0.0, "the first layer should start at the origin");
    for i in 0..5 {
        let n = node_by_id(&r, &format!("n{i}"));
        assert_eq!(n.layer, i, "n{i}'s layer");
        if i == 0 {
            continue;
        }
        let gap = n.x - (prev.x + prev.w);
        assert!(gap >= o.layer_gap * o.straight_share - 0.01, "n{i} starts {gap:.1} after n{} ends", i - 1);
        prev = n;
    }
}

/// A chain is one node per layer, so every node should sit on the same
/// horizontal axis — on their centres, not their tops: a recipe chip is
/// shorter than a dataset card.
#[test]
fn chain_is_horizontally_aligned() {
    let r = layout(&chain(8));
    let ids: Vec<String> = (0..8).map(|i| format!("n{i}")).collect();
    assert_level(&r, &[&ids.iter().map(String::as_str).collect::<Vec<_>>()]);
}

/// A recipe reading its own table and one it shares with another recipe stands
/// level with its own table, and so does the other recipe with the shared one:
/// the only link that leaves at an angle is the one that has to.
#[test]
fn a_recipe_stands_level_with_its_own_table() {
    let g = Graph::new(
        "TEST",
        vec![gnode("own", DS), gnode("shared", DS), gnode("r1", RC), gnode("r2", RC), gnode("o1", DS), gnode("o2", DS)],
        edges(&[("own", "r1"), ("shared", "r1"), ("shared", "r2"), ("r1", "o1"), ("r2", "o2")]),
    );
    assert_level(&layout(&g), &[&["own", "r1", "o1"], &["shared", "r2", "o2"]]);
}

/// One table read by two recipes with a recipe between them reading another:
/// d feeds r1 and r3, e feeds r2, s feeds r3. Putting r2 first untangles it, but
/// no single sweep from d, e, s gets there, so it takes a different start.
#[test]
fn a_flow_that_sweeping_alone_leaves_tangled_is_untangled() {
    let mut nodes: Vec<GNode> = ["d", "e", "s"].iter().map(|id| gnode(id, DS)).collect();
    let mut es = vec![];
    for id in ["r1", "r2", "r3"] {
        nodes.extend([gnode(id, RC), gnode(&format!("o{id}"), DS)]);
        es.push(GEdge::new(id, format!("o{id}")));
    }
    es.extend(edges(&[("d", "r1"), ("d", "r3"), ("e", "r2"), ("s", "r3")]));
    assert_eq!(layout(&Graph::new("TEST", nodes, es)).crossings, 0);
}

/// Separate pieces of a flow are the same distance apart however tall each one
/// is in the layer that happens to decide it, and none bends another. Here the
/// middle piece is three cards tall in its first layer and has a second recipe,
/// with a late input of its own, in the others.
#[test]
fn pieces_of_a_flow_are_evenly_spaced() {
    let mut nodes: Vec<GNode> = ["a", "oa", "b1", "b2", "b3", "ob", "x", "oc", "c", "od"].iter().map(|id| gnode(id, DS)).collect();
    nodes.extend(["ra", "rb", "rc", "rd"].iter().map(|id| gnode(id, RC)));
    let es = edges(&[
        ("a", "ra"), ("ra", "oa"),
        ("b1", "rb"), ("b2", "rb"), ("b3", "rb"), ("rb", "ob"),
        ("ob", "rc"), ("x", "rc"), ("rc", "oc"),
        ("c", "rd"), ("rd", "od"),
    ]);
    let res = layout(&Graph::new("TEST", nodes, es));

    let o = default_options();
    let mut prev_bottom = 0.0;
    for (i, ids) in [&["a", "oa"][..], &["b1", "b2", "b3", "ob", "x", "oc"], &["c", "od"]].iter().enumerate() {
        let (mut top, mut bottom) = (f64::INFINITY, -f64::INFINITY);
        for id in *ids {
            let n = node_by_id(&res, id);
            (top, bottom) = (top.min(n.y), bottom.max(n.y + n.h));
        }
        let want = o.row_gap + o.branch_gap;
        assert!(i == 0 || (top - prev_bottom - want).abs() <= 0.01, "piece {i} starts {:.1} below the one before, want {want:.1}", top - prev_bottom);
        prev_bottom = bottom;
    }
    // And the piece under the tall one is a straight line: what the middle
    // piece needs in its later layers does not push half of it down.
    assert_level(&res, &[&["a", "ra", "oa"], &["c", "rd", "od"]]);
}

/// Two recipes in the same layers, one reading three tables and one reading
/// nine. Each recipe has to stand level with the middle of its own inputs: a
/// recipe centred on the layer rather than on what it reads ends up two cards
/// off, with a hole under it.
#[test]
fn a_recipe_stands_level_with_its_own_inputs() {
    let (mut nodes, mut es) = (vec![], vec![]);
    for (r, reads) in [3, 9].into_iter().enumerate() {
        let (recipe, out) = (format!("r{r}"), format!("o{r}"));
        nodes.extend([gnode(&recipe, RC), gnode(&out, DS)]);
        es.push(GEdge::new(&recipe, &out));
        for i in 0..reads {
            let input = format!("i{r}_{i}");
            nodes.push(gnode(&input, DS));
            es.push(GEdge::new(input, &recipe));
        }
    }
    let res = layout(&Graph::new("TEST", nodes, es));
    let cy = |id: &str| centre_y(node_by_id(&res, id));

    for (r, reads) in [3, 9].into_iter().enumerate() {
        let mid = (cy(&format!("i{r}_0")) + cy(&format!("i{r}_{}", reads - 1))) / 2.0;
        for id in [format!("r{r}"), format!("o{r}")] {
            assert!((cy(&id) - mid).abs() <= 0.01, "{id}: centre {:.1} should be level with its inputs' {mid:.1}", cy(&id));
        }
    }
    // The inputs of one recipe are a row apart, and the next recipe's inputs
    // are further off than that: a group reads as a group. Nothing else is left
    // as a hole, so the wider gap is exactly the branch gap.
    let o = default_options();
    let within = cy("i1_1") - cy("i1_0");
    let between = cy("i1_0") - cy("i0_2");
    assert!((within - (o.node_height + o.row_gap)).abs() <= 0.01, "inputs of one recipe are {within:.1} apart");
    assert!((between - (o.node_height + o.row_gap + o.branch_gap)).abs() <= 0.01, "the two groups of inputs are {between:.1} apart");
}

#[test]
fn diamond_fans_out_and_back_in() {
    // src → (a, b) → sink
    let g = Graph::new(
        "TEST",
        vec![gnode("src", DS), gnode("a", RC), gnode("b", RC), gnode("sink", DS)],
        edges(&[("src", "a"), ("src", "b"), ("a", "sink"), ("b", "sink")]),
    );
    let r = layout(&g);
    assert_eq!(node_by_id(&r, "src").layer, 0);
    assert_eq!(node_by_id(&r, "sink").layer, 2);
    let (a, b) = (node_by_id(&r, "a"), node_by_id(&r, "b"));
    assert!(a.layer == 1 && b.layer == 1, "a and b should share layer 1, got {} and {}", a.layer, b.layer);
    assert!((a.y - b.y).abs() >= a.h, "a and b overlap: Y {:.1} and {:.1}", a.y, b.y);
    // The two branches are symmetric, so src and sink end up centred between them.
    let mid = (centre_y(a) + centre_y(b)) / 2.0;
    for id in ["src", "sink"] {
        let c = centre_y(node_by_id(&r, id));
        assert!((c - mid).abs() <= 1.0, "{id}: centre {c:.2} should be centred on {mid:.2} between the branches");
    }
}

/// An edge that skips layers must be routed through virtual nodes, which is
/// what keeps it from being drawn straight through the cards in between.
#[test]
fn long_edge_is_routed_through_intermediate_points() {
    let g = Graph::new(
        "TEST",
        ["a", "b", "c", "d"].iter().map(|id| gnode(id, NONE)).collect(),
        // a→d spans three layers
        edges(&[("a", "b"), ("b", "c"), ("c", "d"), ("a", "d")]),
    );
    let r = layout(&g);
    let long = r.edges.iter().find(|e| e.from == "a" && e.to == "d").expect("edge a→d missing from layout");
    let p = &long.points;
    // Two endpoints plus an entry and an exit per skipped layer (1 and 2).
    assert_eq!(p.len(), 6, "points for a 3-layer span: {p:?}");
    assert!(p.windows(2).all(|w| w[1].x > w[0].x), "waypoints must advance in X, got {p:?}");
    // Across a skipped column the edge runs flat over the column's full width:
    // a bend that starts inside the column is drawn over the cards below it.
    let mut cols: HashMap<usize, (f64, f64)> = HashMap::new();
    for n in &r.nodes {
        let c = cols.entry(n.layer).or_insert((n.x, n.x + n.w));
        *c = (c.0.min(n.x), c.1.max(n.x + n.w));
    }
    for (k, layer) in [1, 2].into_iter().enumerate() {
        let (inp, out) = (p[1 + 2 * k], p[2 + 2 * k]);
        assert_eq!(inp.y, out.y, "layer {layer}: run is not flat, {inp:?} → {out:?}");
        let c = cols[&layer];
        assert!(inp.x <= c.0 && out.x >= c.1, "layer {layer}: run {:.0}–{:.0} does not cover the column {:.0}–{:.0}", inp.x, out.x, c.0, c.1);
    }
}

/// Cycles should not exist in a DSS flow, but a cross-project or half-built one
/// has produced them. The layout must terminate and stay total.
#[test]
fn cycle_terminates_and_keeps_every_node() {
    let g = Graph::new("TEST", ["a", "b", "c"].iter().map(|id| gnode(id, NONE)).collect(), edges(&[("a", "b"), ("b", "c"), ("c", "a")]));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(layout(&g)).unwrap());
    let r = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("compute did not terminate on a cyclic graph");
    assert_eq!(r.nodes.len(), 3, "all 3 nodes laid out");
    assert_eq!(r.edges.iter().filter(|e| e.reversed).count(), 1, "exactly 1 reversed edge to break the cycle");
}

#[test]
fn self_loop_does_not_break_layering() {
    let g = Graph::new("TEST", vec![gnode("a", NONE), gnode("b", NONE)], edges(&[("a", "a"), ("a", "b")]));
    let r = layout(&g);
    assert_eq!(r.nodes.len(), 2);
    assert_eq!(node_by_id(&r, "b").layer, 1, "self-loop should not affect b's layer");
}

/// Overlapping cards are the most visible possible layout bug, so assert the
/// minimum separation directly on a wide fan-out.
#[test]
fn no_overlap_within_layer() {
    let mut nodes = vec![gnode("root", NONE)];
    let mut es = vec![];
    for i in 0..40 {
        let id = format!("leaf{i}");
        nodes.push(gnode(&id, NONE));
        es.push(GEdge::new("root", id));
    }
    let r = layout(&Graph::new("TEST", nodes, es));
    let o = default_options();
    let mut by_layer: HashMap<usize, Vec<&Node>> = HashMap::new();
    for n in &r.nodes {
        by_layer.entry(n.layer).or_default().push(n);
    }
    for (layer, ns) in by_layer {
        for w in ns.windows(2) {
            let gap = w[1].y - w[0].y;
            assert!(gap >= o.node_height - 0.01, "layer {layer}: {} and {} overlap (gap {gap:.2})", w[0].id, w[1].id);
        }
    }
}

/// A layered flow of the given width and depth, each node feeding two nodes in
/// the next layer: a wide real flow, roughly.
fn grid_flow(width: usize, depth: usize) -> Graph {
    let id = |l: usize, i: usize| format!("l{l}_n{i}");
    let nodes = (0..depth).flat_map(|l| (0..width).map(move |i| (l, i))).map(|(l, i)| named(&id(l, i), NONE)).collect();
    let mut es = vec![];
    for l in 0..depth.saturating_sub(1) {
        for i in 0..width {
            es.extend([GEdge::new(id(l, i), id(l + 1, i)), GEdge::new(id(l, i), id(l + 1, (i + 1) % width))]);
        }
    }
    Graph::new("TEST", nodes, es)
}

/// The same flow must lay out identically every time, otherwise nodes jump
/// between refreshes and the view becomes disorienting.
#[test]
fn layout_is_deterministic() {
    let g = grid_flow(12, 6);
    let first = layout(&g);
    for i in 0..3 {
        let again = layout(&g);
        assert_eq!(again.nodes, first.nodes, "run {i}: nodes differ");
        assert_eq!(again.crossings, first.crossings, "run {i}: crossings changed");
    }
}

#[test]
fn crossing_reduction_beats_naive_ordering() {
    // A deliberately tangled bipartite graph: leaf i feeds sink (n-1-i), so the
    // identity ordering crosses maximally.
    const N: usize = 12;
    let mut nodes: Vec<GNode> = (0..N).map(|i| gnode(&format!("src{i}"), NONE)).collect();
    nodes.extend((0..N).map(|i| gnode(&format!("dst{i}"), NONE)));
    let es = (0..N).map(|i| GEdge::new(format!("src{i}"), format!("dst{}", N - 1 - i))).collect();
    // A perfect matching can always be drawn without a single crossing.
    assert_eq!(layout(&Graph::new("TEST", nodes, es)).crossings, 0);
}

#[test]
fn count_inversions_counts() {
    for (input, want) in [
        (vec![], 0),
        (vec![1], 0),
        (vec![1, 2, 3], 0),
        (vec![3, 2, 1], 3),
        (vec![2, 1, 4, 3], 2),
        (vec![1, 1, 1], 0),
        (vec![4, 3, 2, 1], 6),
    ] {
        let mut a = input.clone();
        assert_eq!(count_inversions(&mut a), want, "count_inversions({input:?})");
    }
}

/// Two independent chains that both feed one sink, each in its own zone:
/// without the zone constraint the crossing reduction is free to interleave
/// the two, which is exactly what the constraint has to stop.
fn zoned_fan() -> Graph {
    let nodes = ["a0", "a1", "a2", "b0", "b1", "b2"].iter().map(|id| named(id, if id.ends_with('1') { RC } else { DS })).collect();
    // Cross links, so the two chains are not trivially separable.
    let es = edges(&[("a0", "a1"), ("a1", "a2"), ("b0", "b1"), ("b1", "b2"), ("a0", "b1"), ("b0", "a1")]);
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(
        vec![
            Zone { color: "#4c8dff".into(), ..zone("za", "Ingestion") },
            Zone { color: "#46c0a0".into(), ..zone("zb", "Scoring") },
        ],
        &by_ref(&[("a0", "za"), ("a1", "za"), ("a2", "za"), ("b0", "zb"), ("b1", "zb"), ("b2", "zb")]),
    );
    g
}

/// Two zones that both span the whole flow, which is how zones are actually
/// used — a functional domain, not a stage. The shape that made bounding-box
/// bands overlap.
fn zones_across_layers() -> Graph {
    let (mut nodes, mut es, mut refs) = (vec![], vec![], HashMap::new());
    for (prefix, z) in [("a", "za"), ("b", "zb")] {
        for i in 0..8 {
            let id = format!("{prefix}{i}");
            nodes.push(named(&id, if i % 2 == 1 { RC } else { DS }));
            refs.insert(id.clone(), z.to_string());
            if i > 0 {
                es.push(GEdge::new(format!("{prefix}{}", i - 1), id));
            }
        }
    }
    // Cross-zone edges, which is what pulls a zone up in one layer and down in
    // the next once the crossing reduction tries to honour them.
    es.extend(edges(&[("a1", "b2"), ("b3", "a4"), ("a5", "b6")]));
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(
        vec![
            Zone { color: "#4c8dff".into(), ..zone("za", "Domaine A") },
            Zone { color: "#46c0a0".into(), ..zone("zb", "Domaine B") },
        ],
        &refs,
    );
    g
}

/// The shape the demo server generates: wide layers, zones assigned
/// round-robin across each layer, and extra sources hanging off recipes.
fn demo_like() -> Graph {
    let (mut nodes, mut es) = (vec![], vec![]);
    let mut by_layer: Vec<Vec<String>> = vec![];
    for l in 0..9 {
        let count = if l % 3 == 2 { 5 } else { 7 };
        let mut cur = vec![];
        for i in 0..count {
            let id = format!("l{l}n{i}");
            nodes.push(named(&id, if l % 2 == 1 { RC } else { DS }));
            if l > 0 {
                let prev = &by_layer[l - 1];
                es.push(GEdge::new(&prev[i % prev.len()], &id));
                es.push(GEdge::new(&prev[(i * 3 + 1) % prev.len()], &id));
            }
            cur.push(id);
        }
        if l % 2 == 1 {
            for k in 0..3 {
                let id = format!("ref_l{l}k{k}");
                nodes.push(named(&id, DS));
                es.push(GEdge::new(&id, &cur[k % cur.len()]));
                cur.push(id);
            }
        }
        by_layer.push(cur);
    }
    let zones = ["z1", "z2", "z3"];
    let refs = by_layer.iter().flat_map(|refs| refs.iter().enumerate().map(|(i, r)| (r.clone(), zones[i % 3].to_string()))).collect();
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(vec![zone("z1", "Z1"), zone("z2", "Z2"), zone("z3", "Z3")], &refs);
    g
}

pub(crate) fn zone_boxes(r: &LayoutResult) -> HashMap<String, ZoneBox> {
    r.zones.iter().map(|z| (z.id.clone(), z.clone())).collect()
}

/// The boxes must not overlap. A zone drawn over its neighbour is worse than no
/// zone at all: it hides the flow it is supposed to organise.
pub(crate) fn assert_no_overlap(boxes: &[ZoneBox]) {
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            assert!(
                !(a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h),
                "boxes {} (x {:.0}..{:.0}, y {:.0}..{:.0}) and {} (x {:.0}..{:.0}, y {:.0}..{:.0}) overlap",
                a.id, a.x, a.x + a.w, a.y, a.y + a.h, b.id, b.x, b.x + b.w, b.y, b.y + b.h
            );
        }
    }
}

fn inside(n: &Node, b: &ZoneBox) -> bool {
    n.x >= b.x && n.y >= b.y && n.x + n.w <= b.x + b.w && n.y + n.h <= b.y + b.h
}

/// A zone that feeds another is laid out before it: the zones are arranged by
/// the dependencies that cross between them.
#[test]
fn zone_order_follows_cross_zone_dependencies() {
    let nodes = vec![named("src", DS), named("make", RC), named("mid", DS), named("use", RC), named("out", DS)];
    let mut g = Graph::new("TEST", nodes, edges(&[("src", "make"), ("make", "mid"), ("mid", "use"), ("use", "out")]));
    g.attach_zones(
        vec![zone("up", "Amont"), zone("down", "Aval")],
        &by_ref(&[("src", "up"), ("make", "up"), ("mid", "up"), ("use", "down"), ("out", "down")]),
    );
    let b = zone_boxes(&layout(&g));
    let (up, down) = (&b["up"], &b["down"]);
    assert!(up.x + up.w <= down.x, "the feeding zone ends at x={:.0} but the zone it feeds starts at x={:.0}", up.x + up.w, down.x);
}

/// An edge leaving its zone is marked, because the renderer holds it back until
/// the object at one of its ends is asked about.
#[test]
fn cross_zone_edges_are_marked() {
    assert_eq!(layout(&zones_across_layers()).edges.iter().filter(|e| e.cross).count(), 3);
}

#[test]
fn zone_box_covers_every_node_of_its_zone() {
    let g = zoned_fan();
    let r = layout(&g);
    assert_eq!(r.zones.len(), 2);
    for b in &r.zones {
        assert!(!b.name.is_empty(), "zone {:?} has no name to label the band with", b.id);
        for n in r.nodes.iter().filter(|n| g.node(&n.id).unwrap().zone == b.id) {
            assert!(inside(n, b), "node {} at ({:.0},{:.0}) falls outside band {}", n.id, n.x, n.y, b.id);
        }
    }
}

/// The zone constraint must cost nothing when there are no zones: that is what
/// lets it stay switched on for every flow.
#[test]
fn graph_without_zones_lays_out_identically() {
    let r = layout(&chain(12));
    assert!(r.zones.is_empty(), "a flow with no zones should produce no bands");
    let again = layout(&chain(12));
    for n in &r.nodes {
        let other = node_by_id(&again, &n.id);
        assert!(n.x == other.x && n.y == other.y, "node {} moved between runs", n.id);
    }
}

/// A zone DSS reports but whose objects are not in this flow must not leave an
/// empty band floating over the graph. The objects in no zone at all do get a
/// box — DSS's default zone.
#[test]
fn zone_with_no_node_here_is_dropped() {
    let mut g = chain(4);
    g.attach_zones(vec![zone("here", "Ici"), zone("elsewhere", "Ailleurs")], &by_ref(&[("n0", "here"), ("n1", "here"), ("ghost", "elsewhere")]));
    let b = zone_boxes(&layout(&g));
    assert!(!b.contains_key("elsewhere"), "a zone with no node in this flow still got a box: {b:?}");
    assert!(b.contains_key("here") && b.contains_key(""), "want a box for the zone and one for the default zone, got {b:?}");
}

/// The dependencies crossing between zones are drawn once per pair, while the
/// individual edges stay in the payload for lineage to walk.
#[test]
fn cross_zone_edges_are_drawn_once_per_pair() {
    let r = layout(&zones_across_layers());
    let crossing = r.edges.iter().filter(|e| e.cross).count();
    let mut pairs = std::collections::HashSet::new();
    for l in &r.zone_links {
        assert!(pairs.insert((&l.from, &l.to)), "two links for the same pair {}→{}", l.from, l.to);
        assert!(l.count >= 1, "link {}→{} stands for {} edges", l.from, l.to, l.count);
        assert!(l.points.len() >= 2, "link {}→{} has {} points", l.from, l.to, l.points.len());
    }
    assert_eq!(r.zone_links.iter().map(|l| l.count).sum::<usize>(), crossing, "links account for every crossing edge");
    assert!(r.zone_links.len() < crossing, "aggregating {crossing} crossing edges produced {} links", r.zone_links.len());
}

/// An object with no neighbour inside its own zone is one end of a crossing
/// dependency, and which end it is says where it belongs: what the zone imports
/// is read before its flow, what it exports after it.
#[test]
fn zone_puts_its_imports_left_and_its_exports_right() {
    let nodes = vec![named("dump", DS), named("lookup", DS), named("src", DS), named("write", RC), named("read", RC), named("out", DS)];
    let mut g = Graph::new("TEST", nodes, edges(&[("src", "write"), ("write", "dump"), ("lookup", "read"), ("read", "out")]));
    g.attach_zones(
        vec![zone("main", "Principal"), zone("side", "Annexe")],
        &by_ref(&[("dump", "side"), ("lookup", "side"), ("src", "main"), ("write", "main"), ("read", "main"), ("out", "main")]),
    );
    let r = layout(&g);
    let (dump, lookup) = (node_by_id(&r, "dump"), node_by_id(&r, "lookup"));
    assert!(dump.x < lookup.x, "imports before exports: dump at x={:.0}, lookup at x={:.0}", dump.x, lookup.x);
}

/// A zone that holds nothing but objects read elsewhere has no flow of its own
/// to lay out. Left to that, the block comes out as one long row and the zone
/// as a strip across the project.
#[test]
fn zone_with_no_flow_of_its_own_is_packed_not_strung_out() {
    let (mut nodes, mut es, mut refs) = (vec![], vec![], HashMap::new());
    // Sixteen lookup tables, each read by a recipe in the other zone.
    for i in 0..16 {
        let (table, reader) = (format!("lookup_{i}"), format!("read_{i}"));
        nodes.extend([named(&table, DS), named(&reader, RC)]);
        es.push(GEdge::new(&table, &reader));
        refs.insert(table, "refs".to_string());
        refs.insert(reader, "work".to_string());
    }
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(vec![zone("refs", "Référentiels"), zone("work", "Traitements")], &refs);
    let r = layout(&g);
    let b = zone_boxes(&r).remove("refs").expect("the lookup zone has no box");
    // Not a strip: the sixteen cards should read as a block.
    assert!(b.w / b.h <= 3.0, "the lookup zone came out {:.0}x{:.0}, a strip", b.w, b.h);
    let mut rows: Vec<u64> = r.nodes.iter().filter(|n| n.id.starts_with("lookup_")).map(|n| n.y.to_bits()).collect();
    rows.sort_unstable();
    rows.dedup();
    assert!(rows.len() >= 2, "the 16 lookup tables were laid out on {} row(s)", rows.len());
}

/// Zones at the same depth stand in one column, aligned: fourteen zones that
/// all feed the same hub and depend on nothing must not be spread across
/// several columns however tall that makes the picture.
#[test]
fn zones_of_the_same_rank_share_a_column() {
    let mut nodes = vec![named("collect", RC), named("all", DS)];
    let mut es = edges(&[("collect", "all")]);
    let mut refs = by_ref(&[("collect", "hub"), ("all", "hub")]);
    let mut zones = vec![zone("hub", "Hub")];
    const SOURCES: usize = 14;
    for i in 0..SOURCES {
        let z = format!("src{i}");
        let (raw, clean, prep) = (format!("raw_{i}"), format!("clean_{i}"), format!("prep_{i}"));
        nodes.extend([named(&raw, DS), named(&prep, RC), named(&clean, DS)]);
        es.extend([GEdge::new(&raw, &prep), GEdge::new(&prep, &clean), GEdge::new(&clean, "collect")]);
        for id in [raw, prep, clean] {
            refs.insert(id, z.clone());
        }
        zones.push(zone(&z, &z));
    }
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(zones, &refs);

    let r = layout(&g);
    assert_eq!(r.zones.len(), SOURCES + 1);
    assert_no_overlap(&r.zones);
    let hub = zone_boxes(&r).remove("hub").unwrap();
    // Every source zone shares one x band, and the hub is to the right of all of
    // them. Two x bands among the sources would be two columns.
    let (mut axes, mut tops) = (vec![], vec![]);
    for z in r.zones.iter().filter(|z| z.id != "hub") {
        assert!(z.x < hub.x, "{} starts at x={:.0}, not left of the zone it feeds at x={:.0}", z.id, z.x, hub.x);
        axes.push((z.x + z.w / 2.0).to_bits());
        tops.push(z.y.to_bits());
    }
    axes.sort_unstable();
    axes.dedup();
    assert_eq!(axes.len(), 1, "les zones sources occupent {} axes verticaux, en attendait 1", axes.len());
    // And stacked, in one run, with no two boxes sharing a row.
    tops.sort_unstable();
    tops.dedup();
    assert_eq!(tops.len(), SOURCES, "hauteurs distinctes pour {SOURCES} zones empilées");
}

/// The exception to one rank, one column: dozens of zones fed by one, which
/// stacked would stand many times taller than the rest of the project. They wrap
/// into a grid no taller than twice the tallest other rank, its columns packed at
/// the gap between two boxes of a column, and every link into them still arrives
/// from the left without crossing a box.
#[test]
fn a_crowded_rank_wraps_into_a_packed_grid() {
    let (mut nodes, mut es, mut refs) = (vec![], vec![], HashMap::new());
    let mut zones = vec![zone("hub", "Hub")];
    // The hub is tall: twelve chains of its own.
    for i in 0..12 {
        let (src, prep, out) = (format!("src_{i}"), format!("prep_{i}"), format!("out_{i}"));
        nodes.extend([named(&src, DS), named(&prep, RC), named(&out, DS)]);
        es.extend([GEdge::new(&src, &prep), GEdge::new(&prep, &out)]);
        for id in [src, prep, out] {
            refs.insert(id, "hub".to_string());
        }
    }
    const SINKS: usize = 60;
    for i in 0..SINKS {
        let z = format!("sink{i:02}");
        let (load, done) = (format!("load_{i}"), format!("done_{i}"));
        nodes.extend([named(&load, RC), named(&done, DS)]);
        es.extend([GEdge::new(format!("out_{}", i % 12), &load), GEdge::new(&load, &done)]);
        refs.insert(load, z.clone());
        refs.insert(done, z.clone());
        zones.push(zone(&z, &z));
    }
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(zones, &refs);

    let o = default_options();
    let r = layout(&g);
    assert_no_overlap(&r.zones);
    let b = zone_boxes(&r);
    let hub = &b["hub"];
    let (mut lefts, mut top, mut bottom) = (vec![], f64::INFINITY, -f64::INFINITY);
    for (id, z) in b.iter().filter(|(id, _)| *id != "hub") {
        assert!(z.x >= hub.x + hub.w + o.zone_gap_x, "{id} at x={:.0} is not right of the hub", z.x);
        lefts.push(z.x);
        (top, bottom) = (top.min(z.y), bottom.max(z.y + z.h));
    }
    lefts.sort_by(f64::total_cmp);
    lefts.dedup();
    assert!(lefts.len() >= 2, "the {SINKS} sinks stand in {} column, want them wrapped", lefts.len());
    // Twice the hub, unless that is less than zone_wrap_min boxes: a rank that
    // may not wrap below that count may not be wrapped shorter than it either.
    let limit = (2.0 * hub.h).max(o.zone_wrap_min as f64 * (o.zone_min_h + o.zone_gap_y));
    assert!(bottom - top <= limit, "the wrapped rank is {:.0} tall, more than {limit:.0}", bottom - top);
    let w = b["sink00"].w;
    for pair in lefts.windows(2) {
        let gap = pair[1] - pair[0] - w;
        assert!((gap - o.zone_gap_y).abs() <= 0.5, "columns of one rank {gap:.0} apart, want {:.0}", o.zone_gap_y);
    }
    // The links into the far columns pass under the near ones rather than
    // detouring around them: one curve from the hub to each sink.
    for l in &r.zone_links {
        assert_eq!(l.points.len(), 2, "the link {}→{} should be a single curve", l.from, l.to);
    }
}

/// A zone link has to start and end on the border of the box it joins, or it
/// reads as a line passing through a zone rather than as one leaving it.
#[test]
fn zone_link_runs_between_box_borders() {
    let r = layout(&zones_across_layers());
    let boxes = zone_boxes(&r);
    assert!(!r.zone_links.is_empty(), "no zone link to check");
    let on_border = |b: &ZoneBox, p: Point| {
        const EPS: f64 = 0.01;
        let inside_x = p.x >= b.x - EPS && p.x <= b.x + b.w + EPS;
        let inside_y = p.y >= b.y - EPS && p.y <= b.y + b.h + EPS;
        let on_edge = (p.x - b.x).abs() < EPS || (p.x - b.x - b.w).abs() < EPS || (p.y - b.y).abs() < EPS || (p.y - b.y - b.h).abs() < EPS;
        inside_x && inside_y && on_edge
    };
    for l in &r.zone_links {
        let (first, last) = (l.points[0], *l.points.last().unwrap());
        assert!(on_border(&boxes[&l.from], first), "link {}→{} starts at {first:?}, nowhere near the source box", l.from, l.to);
        assert!(on_border(&boxes[&l.to], last), "link {}→{} ends at {last:?}, nowhere near the target box", l.from, l.to);
    }
}

/// Two zones that exchange datasets both ways still have a direction: the one
/// that carries more.
#[test]
fn zone_layering_follows_the_heavier_direction() {
    let (mut nodes, mut es, mut refs) = (vec![], vec![], HashMap::new());
    let mut add = |id: &str, z: &str, kind| {
        nodes.push(named(id, kind));
        refs.insert(id.to_string(), z.to_string());
    };
    // Zone "a" feeds "b" four times over; "b" sends one thing back.
    for i in 0..4 {
        add(&format!("a{i}"), "a", DS);
        add(&format!("b{i}"), "b", RC);
        es.push(GEdge::new(format!("a{i}"), format!("b{i}")));
    }
    add("back", "b", DS);
    add("sink", "a", RC);
    es.push(GEdge::new("back", "sink"));
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(vec![zone("a", "A"), zone("b", "B")], &refs);
    let b = zone_boxes(&layout(&g));
    assert!(b["a"].x < b["b"].x, "A feeds B four times to B's one: A at x={:.0}, B at x={:.0}", b["a"].x, b["b"].x);
}

/// The arrangement has to start at the origin: fit-to-viewport in the renderer
/// assumes the content begins there, and relaxing the boxes moves them freely.
#[test]
fn zone_layout_starts_at_the_origin() {
    for g in [zones_across_layers(), demo_like(), zoned_fan()] {
        let r = layout(&g);
        let min_x = r.zones.iter().map(|z| z.x).fold(f64::INFINITY, f64::min);
        let min_y = r.zones.iter().map(|z| z.y).fold(f64::INFINITY, f64::min);
        assert!(min_x.abs() <= 0.5 && min_y.abs() <= 0.5, "layout starts at ({min_x:.1},{min_y:.1}), want the origin");
        for n in &r.nodes {
            assert!(n.x + n.w <= r.width + 0.5 && n.y + n.h <= r.height + 0.5, "node {} falls outside the reported {:.0}x{:.0} bounds", n.id, r.width, r.height);
        }
    }
}

/// A source with no predecessors belongs next to what reads it, not in a column
/// of every input dataset down the left edge.
#[test]
fn source_moves_next_to_its_consumer() {
    // A long chain, plus one source feeding only its last recipe.
    let g = chain(8);
    let mut nodes = g.nodes.clone();
    nodes.push(named("late_src", DS));
    let mut es = g.edges.clone();
    es.push(GEdge::new("late_src", "n7"));
    let r = layout(&Graph::new("TEST", nodes, es));
    let (consumer, source) = (node_by_id(&r, "n7"), node_by_id(&r, "late_src"));
    assert_eq!(source.layer + 1, consumer.layer, "source in layer {} and its only consumer in {}", source.layer, consumer.layer);
}

#[test]
fn zone_boxes_never_overlap() {
    let r = layout(&zones_across_layers());
    assert_eq!(r.zones.len(), 2);
    assert_no_overlap(&r.zones);
}

/// Each zone's nodes must all be inside its own box: disjoint boxes mean
/// nothing if a node sits outside its own.
#[test]
fn every_node_stays_in_its_box() {
    let g = zones_across_layers();
    let r = layout(&g);
    let boxes = zone_boxes(&r);
    for n in &r.nodes {
        if let Some(b) = boxes.get(&g.node(&n.id).unwrap().zone) {
            assert!(inside(n, b), "node {} ({:.0},{:.0}) is outside box {}", n.id, n.x, n.y, b.id);
        }
    }
}

/// The shape both earlier attempts broke on: wide layers, zones cutting across
/// every one of them, and extra sources hanging off recipes.
#[test]
fn wide_flow_keeps_every_zone_in_its_box() {
    let g = demo_like();
    let r = layout(&g);
    assert_eq!(r.zones.len(), 3);
    assert_no_overlap(&r.zones);
    let boxes = zone_boxes(&r);
    for n in &r.nodes {
        let z = &g.node(&n.id).unwrap().zone;
        let b = boxes.get(z).unwrap_or_else(|| panic!("node {} has zone {z:?}, which has no band", n.id));
        assert!(inside(n, b), "node {} ({:.0},{:.0}) escapes box {}", n.id, n.x, n.y, b.id);
    }
}

/// A zone nothing links to has no reason to be at any particular height, and
/// aiming it at the height it happens to be at is not the same as leaving it
/// alone: it climbed four hundred units a pass and ended up alone in the sky
/// above the project — a « Zone par défaut » holding a few stray objects, on a
/// real instance.
#[test]
fn a_zone_with_no_links_stays_with_its_column() {
    let mut nodes = vec![named("hub_r", RC), named("hub_d", DS), named("tail_r", RC), named("tail_d", DS)];
    let mut es = edges(&[("hub_r", "hub_d"), ("hub_d", "tail_r"), ("tail_r", "tail_d")]);
    let mut refs = by_ref(&[("hub_r", "hub"), ("hub_d", "hub"), ("tail_r", "tail"), ("tail_d", "tail")]);
    // Source zones of uneven size, so the column is not uniform, plus one zone
    // joined to nothing at all.
    for (z, n, into) in [("params", 1, "hub_r"), ("newsrc", 6, "hub_r"), ("oldsrc", 1, "hub_r"), ("orphan", 2, "")] {
        for i in 0..n {
            let (ds, rc) = (format!("{z}_d{i}"), format!("{z}_r{i}"));
            nodes.extend([named(&ds, DS), named(&rc, RC)]);
            es.push(GEdge::new(&ds, &rc));
            if !into.is_empty() {
                es.push(GEdge::new(&rc, into));
            }
            refs.insert(ds, z.to_string());
            refs.insert(rc, z.to_string());
        }
    }
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(
        vec![
            zone("orphan", "Zone par défaut"),
            zone("params", "Paramètres"),
            zone("newsrc", "New sources"),
            zone("oldsrc", "Old sources"),
            zone("hub", "Comparaison"),
            zone("tail", "Sortie"),
        ],
        &refs,
    );
    let r = layout(&g);
    let o = Options::default().with_defaults();
    assert_no_overlap(&r.zones);
    let by_id = zone_boxes(&r);

    // The whole rank-0 column, in order, with no space between two boxes beyond
    // the gap. A void anywhere in it is the defect, wherever the orphan landed.
    let mut column: Vec<&ZoneBox> =
        ["orphan", "params", "newsrc", "oldsrc"].iter().map(|id| by_id.get(*id).unwrap_or_else(|| panic!("zone {id} manquante: {:?}", r.zones))).collect();
    column.sort_by(|a, b| a.y.total_cmp(&b.y));
    for w in column.windows(2) {
        let void = w[1].y - (w[0].y + w[0].h);
        assert!(void <= o.zone_gap_y * 1.5, "trou de {void:.0} entre {} et {}, pour un écart attendu de {:.0}", w[0].name, w[1].name, o.zone_gap_y);
    }
    // And they all still share their column.
    let axis = column[0].x + column[0].w / 2.0;
    for z in &column {
        assert!(((z.x + z.w / 2.0) - axis).abs() <= 1.0, "{} n'est pas sur l'axe de sa colonne: {:.0} vs {axis:.0}", z.name, z.x + z.w / 2.0);
    }
}

/// A zone DSS holds nothing in gets a box, on a shelf under the arrangement:
/// under and not beside, so it claims no rank it has no edge to earn.
#[test]
fn an_empty_zone_is_shelved_under_the_flow() {
    let mut g = zones_across_layers();
    g.zones.push(Zone { empty: true, ..zone("zn", "Nouvelle") });
    let r = layout(&g);
    let empty = r.zones.iter().find(|b| b.id == "zn").filter(|b| b.empty && b.w > 0.0 && b.h > 0.0);
    let empty = empty.unwrap_or_else(|| panic!("the empty zone has no box of its own: {:?}", r.zones));
    let bottom = r.zones.iter().filter(|b| b.id != "zn").map(|b| b.y + b.h).fold(0.0, f64::max);
    assert!(empty.y >= bottom, "the empty zone starts at y={:.0}, inside the arrangement that ends at y={bottom:.0}", empty.y);
    assert!(r.height >= empty.y + empty.h, "the result is {:.0} tall and does not reach the shelf", r.height);
    assert_no_overlap(&r.zones);
}

/// Several empty zones go side by side and wrap at the arrangement's width,
/// rather than running off as one long row.
#[test]
fn empty_zones_wrap_at_the_arrangements_width() {
    let mut g = zones_across_layers();
    for i in 0..12 {
        g.zones.push(Zone { empty: true, ..zone(&format!("e{i}"), "Vide") });
    }
    let r = layout(&g);
    let mut rows: Vec<u64> = r.zones.iter().filter(|b| b.empty).map(|b| b.y.to_bits()).collect();
    rows.sort_unstable();
    rows.dedup();
    assert!(rows.len() >= 2, "twelve empty zones on {} row(s)", rows.len());
    assert_no_overlap(&r.zones);
}

/// A zone whose recipe joins a table of its own with two from another zone, and
/// writes one of its outputs into a third.
fn proxy_flow() -> Graph {
    let spec = [
        ("contrats", DS, "src"), ("personnes", DS, "src"),
        ("raw", DS, "work"), ("prep", RC, "work"), ("enhanced", DS, "work"), ("join", RC, "work"), ("joined", DS, "work"),
        ("export", DS, "out"), ("use", RC, "out"), ("final", DS, "out"),
    ];
    let nodes = spec.iter().map(|(id, kind, z)| GNode { zone: z.to_string(), ..named(id, *kind) }).collect();
    let es = edges(&[
        ("raw", "prep"), ("prep", "enhanced"),
        ("enhanced", "join"), ("contrats", "join"), ("personnes", "join"),
        ("join", "joined"), ("join", "export"),
        // Read twice in its own zone, so that one proxy has to serve both.
        ("contrats", "prep"),
        ("export", "use"), ("use", "final"),
    ]);
    let mut g = Graph::new("TEST", nodes, es);
    let refs = spec.iter().map(|(id, _, z)| (id.to_string(), z.to_string())).collect();
    g.attach_zones(vec![zone("src", "Sources"), zone("work", "Travail"), zone("out", "Sorties")], &refs);
    g
}

/// The proxy of `of` drawn in `zone`, and how many there are.
fn proxy_of<'a>(r: &'a LayoutResult, zone: &str, of: &str) -> (Option<&'a Proxy>, usize) {
    let found: Vec<&Proxy> = r.proxies.iter().filter(|p| p.zone == zone && p.of == of).collect();
    (found.last().copied(), found.len())
}

/// What a recipe reads from another zone is drawn beside it, in its own box,
/// wired to it.
#[test]
fn an_input_from_another_zone_is_drawn_beside_its_recipe() {
    let r = layout(&proxy_flow());
    let join = node_by_id(&r, "join");
    let work = &zone_boxes(&r)["work"];
    for of in ["contrats", "personnes"] {
        let (p, n) = proxy_of(&r, "work", of);
        assert_eq!(n, 1, "one proxy of {of} in the zone that reads it");
        let p = p.unwrap();
        assert!(
            p.x >= work.x && p.y >= work.y && p.x + p.w <= work.x + work.w && p.y + p.h <= work.y + work.h,
            "proxy of {of} at ({:.0},{:.0}) is outside the box of the zone it is drawn in",
            p.x,
            p.y
        );
        assert!(p.x + p.w <= join.x, "proxy of {of} ends at x={:.0}, after the recipe that reads it at x={:.0}", p.x + p.w, join.x);
        let wired = p.edges.iter().any(|e: &Edge| e.from == of && e.to == "join" && e.points.len() >= 2);
        assert!(wired, "proxy of {of} is not wired to join under the real names: {:?}", p.edges);
        assert_eq!(proxy_of(&r, "src", of).1, 0, "a proxy of {of} stands in its own zone");
    }
}

/// One proxy per object and zone: a table read by two recipes of a zone is one
/// input with two edges, as it would be if it lived there.
#[test]
fn a_proxy_serves_every_recipe_of_its_zone() {
    let r = layout(&proxy_flow());
    let (p, n) = proxy_of(&r, "work", "contrats");
    assert_eq!(n, 1, "one proxy of contrats in work");
    let to: Vec<&str> = p.unwrap().edges.iter().map(|e| e.to.as_str()).collect();
    assert!(to.contains(&"prep") && to.contains(&"join"), "the proxy should feed both recipes that read contrats, feeds {to:?}");
}

/// What a recipe writes into another zone is drawn after it, and the zone that
/// holds it gets nothing: its own recipe is the one beside it there.
#[test]
fn an_output_in_another_zone_is_drawn_after_its_recipe() {
    let r = layout(&proxy_flow());
    let join = node_by_id(&r, "join");
    let (p, n) = proxy_of(&r, "work", "export");
    assert_eq!(n, 1, "one proxy of export beside the recipe writing it");
    let p = p.unwrap();
    assert!(p.x >= join.x + join.w, "proxy of an output at x={:.0}, before the recipe writing it ends at x={:.0}", p.x, join.x + join.w);
    assert_eq!(proxy_of(&r, "out", "join").1, 0, "a recipe got a proxy; only the objects at the far end of a recipe do");
}

/// A proxy is a picture of a dependency already in the payload, not an object:
/// the nodes, the edges and every zone's counts are what they were.
#[test]
fn proxies_are_not_objects() {
    let g = proxy_flow();
    let r = layout(&g);
    assert_eq!(r.nodes.len(), g.nodes.len());
    assert_eq!(r.edges.len(), g.edges.len());
    for n in &r.nodes {
        assert!(!n.id.starts_with(PROXY_PREFIX), "proxy {} left among the nodes", n.id);
    }
    for e in &r.edges {
        assert!(!e.from.starts_with(PROXY_PREFIX) && !e.to.starts_with(PROXY_PREFIX), "proxy edge {}→{} left among the edges", e.from, e.to);
    }
    assert_eq!(zone_boxes(&r)["work"].datasets, 3, "work holds 3 datasets of its own");
}

/// One zone per name, each holding a table, a recipe and its output, the source
/// zone wired into the recipe of the target zone for every pair in links. A pair
/// given twice is a link that carries two tables. `extra` nodes and edges are
/// added before the graph is built.
pub(crate) fn zone_chains(names: &[&str], links: &[(&str, &str)], extra: (Vec<GNode>, Vec<GEdge>)) -> Graph {
    let (mut nodes, mut es) = extra;
    let mut refs: HashMap<String, String> = nodes.iter().map(|n| (n.id.clone(), n.zone.clone())).collect();
    let mut zones = vec![];
    for z in names {
        let (input, r, out) = (format!("{z}_in"), format!("{z}_r"), format!("{z}_out"));
        nodes.extend([named(&input, DS), named(&r, RC), named(&out, DS)]);
        es.extend([GEdge::new(&input, &r), GEdge::new(&r, &out)]);
        for id in [input, r, out] {
            refs.insert(id, z.to_string());
        }
        zones.push(zone(z, z));
    }
    let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
    for &(a, b) in links {
        let k = seen.entry((a, b)).or_default();
        let mut from = format!("{a}_out");
        if *k > 0 {
            from = format!("{a}_out{k}_{b}");
            nodes.push(named(&from, DS));
            es.push(GEdge::new(format!("{a}_r"), &from));
            refs.insert(from.clone(), a.to_string());
        }
        *k += 1;
        es.push(GEdge::new(from, format!("{b}_r")));
    }
    let mut g = Graph::new("TEST", nodes, es);
    g.attach_zones(zones, &refs);
    g
}

/// Every column of zones is centred on one axis, whatever it holds and whatever
/// is linked to what: the tallest column fixes the axis, and a shorter one
/// stands in the middle of it.
#[test]
fn every_column_of_zones_is_centred_on_one_axis() {
    let g = zone_chains(
        &["s1", "s2", "s3", "a", "b", "c", "d"],
        &[("s1", "a"), ("s2", "b"), ("s3", "c"), ("a", "d"), ("b", "d")],
        (vec![], vec![]),
    );
    let r = layout(&g);
    let mut by_x: HashMap<u64, (f64, f64)> = HashMap::new();
    for z in &r.zones {
        let c = by_x.entry(z.x.to_bits()).or_insert((f64::INFINITY, -f64::INFINITY));
        *c = (c.0.min(z.y), c.1.max(z.y + z.h));
    }
    assert!(by_x.len() >= 3, "want three columns at least, got {}", by_x.len());
    let mut axis = f64::NAN;
    for (x, (lo, hi)) in by_x {
        let mid = (lo + hi) / 2.0;
        if axis.is_nan() {
            axis = mid;
        }
        assert!((mid - axis).abs() <= 1.0, "the column at x={:.0} is centred on {mid:.0}, the others on {axis:.0}", f64::from_bits(x));
    }
    assert_no_overlap(&r.zones);
}

/// A zone of many objects in one column is tall and narrow, yet its card on the
/// map writes « 120 datasets · 120 scripts » on one line: the box is widened for
/// the counts as it is for the name. (The Go wrote recipes; the map says
/// scripts since 2026-12-09.)
#[test]
fn a_zone_is_wide_enough_for_its_counts_on_one_line() {
    let (mut nodes, mut es) = (vec![], vec![]);
    for i in 0..120 {
        let (d, r) = (format!("d{i}"), format!("r{i}"));
        nodes.extend([GNode { zone: "b".into(), ..named(&d, DS) }, GNode { zone: "b".into(), ..named(&r, RC) }]);
        es.push(GEdge::new(d, r));
    }
    let g = zone_chains(&["a", "b"], &[("a", "b")], (nodes, es));
    let o = default_options();
    let b = zone_boxes(&layout(&g));
    let title = o.zone_title_share * b["a"].h.min(b["b"].h);
    let line = format!("{} datasets · {} scripts", b["b"].datasets, b["b"].recipes);
    let need = o.zone_title_around * title + crate::layout::mono_width(&line, title * ZONE_SUB_RATIO);
    assert!(b["b"].w >= need, "b is {:.0} wide, {line:?} needs {need:.0}", b["b"].w);
}
