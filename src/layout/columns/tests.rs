//! columns_test.go, columns_chain_test.go and columns_lanes_test.go, ported:
//! a column lineage's tables laid out facing the one asked about.

use std::collections::HashMap;

use super::*;

fn col_box(id: &str, focus: bool, cols: &[String]) -> ColBox {
    let columns = cols.iter().map(|c| ColCell { name: c.clone(), r#type: "string".into() }).collect();
    ColBox { id: id.into(), title: id.into(), focus, columns, ..Default::default() }
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn wire(from: &str, from_col: &str, to: &str, to_col: &str) -> ColWire {
    ColWire { from: from.into(), from_col: from_col.into(), to: to.into(), to_col: to_col.into() }
}

fn placed<'a>(l: &'a ColLayout, id: &str) -> &'a ColPlacedBox {
    l.boxes.iter().find(|b| b.id == id).unwrap_or_else(|| panic!("no box {id}"))
}

fn row_names(b: &ColPlacedBox) -> String {
    b.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(",")
}

/// Upstream on the left, downstream on the right, the table asked about in its
/// own schema's order, and every other one ordered to face it.
#[test]
fn a_column_lineage_faces_the_table_asked_about() {
    let boxes = [col_box("mid", true, &names(&["a", "b", "c"])), col_box("src", false, &names(&["z_c", "y_b", "x_a"])), col_box("out", false, &names(&["c2", "a2"]))];
    let wires = [wire("src", "x_a", "mid", "a"), wire("src", "y_b", "mid", "b"), wire("src", "z_c", "mid", "c"), wire("mid", "a", "out", "a2"), wire("mid", "c", "out", "c2")];
    let l = layout_columns(&boxes, &wires, 1.0);
    let (src, mid, out) = (placed(&l, "src"), placed(&l, "mid"), placed(&l, "out"));
    assert!(src.x + src.w < mid.x && mid.x + mid.w < out.x, "pas de gauche à droite: src {}, mid {}, out {}", src.x, mid.x, out.x);
    assert_eq!(row_names(mid), "a,b,c", "la table demandée a changé d'ordre");
    assert_eq!(row_names(src), "x_a,y_b,z_c", "l'amont ne fait pas face");
    assert_eq!(row_names(out), "a2,c2", "l'aval ne fait pas face");
    // Each wire leaves the right edge of its row and enters the left edge of
    // the other.
    let w = &l.wires[0];
    assert!(w.x1 == src.x + src.w && w.y1 == src.rows[0].y && w.x2 == mid.x && w.y2 == mid.rows[0].y, "fil mal posé: {w:?}");
}

/// Two tables of one layer never overlap, and a header is a flow card's height.
#[test]
fn column_tables_of_one_layer_do_not_overlap() {
    let mut boxes = vec![col_box("mid", true, &names(&["a", "b"]))];
    let mut wires = vec![];
    for id in ["s1", "s2", "s3"] {
        boxes.push(col_box(id, false, &names(&["a", "b", "c", "d"])));
        wires.push(wire(id, "a", "mid", "a"));
    }
    let l = layout_columns(&boxes, &wires, 1.0);
    let layer: Vec<&ColPlacedBox> = l.boxes.iter().filter(|b| b.layer == 0).collect();
    assert_eq!(layer.len(), 3, "tables en amont");
    for a in &layer {
        for b in &layer {
            assert!(!(a.id != b.id && a.y < b.y && a.y + a.h + COL_GAP > b.y + 0.001), "{} et {} se chevauchent", a.id, b.id);
        }
    }
    let mid = placed(&l, "mid");
    assert_eq!(mid.rows[0].y - mid.y, COL_HEADER + COL_ROW / 2.0, "la première ligne n'est pas sous un en-tête de carte");
}

/// A wire to a box the layout was not given keeps its place in the list, so
/// that the caller can still match wires to links by index.
#[test]
fn a_wire_to_no_box_keeps_its_place() {
    let boxes = [col_box("mid", true, &names(&["a", "b"])), col_box("up", false, &names(&["a"]))];
    let l = layout_columns(&boxes, &[wire("mid", "a", "compute_x", ""), wire("up", "a", "mid", "a")], 1.0);
    assert!(l.wires.len() == 2 && l.wires[0] == ColPlacedWire::default() && l.wires[1].x2 == placed(&l, "mid").x, "fils = {:?}", l.wires);
}

/// A table read whole by the next one, and so on: the wires between them run
/// straight across, whatever pulls on the chain's two ends.
#[test]
fn a_chain_of_tables_runs_straight() {
    let cols = |p: &str, n: usize| (0..n).map(|i| format!("{p}{i}")).collect::<Vec<_>>();
    let f_cols: Vec<String> = cols("k", 4).into_iter().chain(cols("e", 6)).collect();
    let boxes = [
        col_box("big", false, &cols("b", 12)),
        col_box("s", false, &cols("k", 4)),
        col_box("c1", false, &cols("k", 4)),
        col_box("c2", false, &cols("k", 4)),
        col_box("c3", false, &cols("k", 4)),
        col_box("f", true, &f_cols),
        col_box("x1", false, &cols("e", 6)),
        col_box("x2", false, &cols("e", 6)),
    ];
    let mut wires = vec![];
    let mut link = |from: &str, to: &str, names: &[String]| wires.extend(names.iter().map(|c| wire(from, c, to, c)));
    // The chain's first table hangs under a tall one it is also fed by, and the
    // last one meets a focus pulled up by a second branch.
    link("big", "c1", &cols("b", 12)[8..]);
    link("s", "c1", &cols("k", 4));
    link("c1", "c2", &cols("k", 4));
    link("c2", "c3", &cols("k", 4));
    link("c3", "f", &cols("k", 4));
    link("x1", "x2", &cols("e", 6));
    link("x2", "f", &cols("e", 6));
    let l = layout_columns(&boxes, &wires, 1.0);
    for (a, b) in [("c1", "c2"), ("c2", "c3")] {
        let d = (placed(&l, a).y - placed(&l, b).y).abs();
        assert!(d <= 0.5, "{a} → {b} : une marche de {d:.0} entre deux tables qui se lisent ligne à ligne");
    }
}

/// A lane is a run of columns of its own: a table of the second lane stands
/// right of every table of the first, whatever its layer, and the layers a lane
/// does not use leave no empty column in it.
#[test]
fn column_lanes_are_runs_of_columns() {
    let in_lane = |id: &str, cols: &[&str], lane: usize, focus: bool| ColBox { lane, focus, ..col_box(id, focus, &names(cols)) };
    let boxes = [
        in_lane("src", &["a"], 1, false),
        in_lane("stg", &["a"], 2, false),
        in_lane("mid", &["a"], 2, false),
        in_lane("late_src", &["b"], 1, false),
        in_lane("out", &["a", "b"], 2, true),
    ];
    let wires = [wire("src", "a", "stg", "a"), wire("stg", "a", "mid", "a"), wire("mid", "a", "out", "a"), wire("late_src", "b", "out", "b")];
    let got = layout_columns(&boxes, &wires, 1.0);
    let at: HashMap<&str, &ColPlacedBox> = got.boxes.iter().map(|b| (b.id.as_str(), b)).collect();
    // late_src feeds the last layer, but it is a source of the first lane.
    assert!(at["late_src"].x < at["stg"].x, "late_src at x={} should stand left of stg at x={}", at["late_src"].x, at["stg"].x);
    // Its layers 0 and 2 keep their order and close up: the next column, at
    // the usual gap, and not one further on.
    assert_eq!(at["late_src"].x - (at["src"].x + at["src"].w), COL_LAYER_GAP, "late_src after src");
    assert_eq!(got.lanes.len(), 2, "lanes: {:?}", got.lanes);
    let (l1, l2) = (&got.lanes[0], &got.lanes[1]);
    assert!(l1.tables == 2 && l2.tables == 3, "tables per lane: {} and {}", l1.tables, l2.tables);
    assert!(l2.x - (l1.x + l1.w) >= COL_LANE_GAP - 1.0, "lanes {} apart, want at least {COL_LANE_GAP}", l2.x - (l1.x + l1.w));
    // The headers have a band of their own above every table.
    for b in &got.boxes {
        assert!(b.y >= COL_LANE_HEAD - 0.01, "{} at y={}, in the headers' band", b.id, b.y);
    }
    // The layer the wave goes by is the lineage's, not the column's.
    assert_eq!(at["late_src"].layer, 2, "late_src keeps layer 2 for the wave");
}

/// Without lanes nothing moves: no band, no lanes, a column per layer.
#[test]
fn column_layout_without_lanes_is_unchanged() {
    let boxes = [col_box("a", false, &names(&["x"])), col_box("b", false, &names(&["x"]))];
    let got = layout_columns(&boxes, &[wire("a", "x", "b", "x")], 1.0);
    assert!(got.lanes.is_empty(), "lanes without lanes: {:?}", got.lanes);
    for b in &got.boxes {
        assert_eq!(b.y, 0.0, "{} at y={}", b.id, b.y);
    }
}
