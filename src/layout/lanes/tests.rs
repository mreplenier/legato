//! lanes_test.go, ported: the zones of one colour standing in one run of
//! columns, each lane wide enough for its header, a subflow keeping its
//! project's lanes.

use std::collections::HashMap;

use super::*;
use crate::layout::layered::tests::{assert_no_overlap, zone_boxes, zone_chains};
use crate::layout::{LayoutResult, compute, default_options};
use crate::model::Graph;

fn coloured(mut g: Graph, colours: &HashMap<&str, &str>) -> Graph {
    for z in &mut g.zones {
        z.color = colours.get(z.id.as_str()).copied().unwrap_or("").into();
    }
    g
}

/// The zones of one colour stand in one run of columns, whatever their depth
/// in the zone graph: a staging zone fed straight from a source stands with the
/// other staging zones, after the base tables, not beside them.
#[test]
fn zones_of_one_colour_share_a_lane() {
    let colours = HashMap::from([("SRC_A", "#aa00aa"), ("SRC_B", "#AA00AA"), ("STG_A", "#eecc00"), ("STG_B", "#eecc00"), ("BASE_B", "#00aa00")]);
    let g = zone_chains(
        &["SRC_A", "SRC_B", "STG_A", "BASE_B", "STG_B"],
        &[("SRC_A", "STG_A"), ("SRC_B", "BASE_B"), ("BASE_B", "STG_B")],
        (vec![], vec![]),
    );
    let r = compute(&coloured(g, &colours), &Options::default());
    let b = zone_boxes(&r);
    assert_eq!(b["STG_A"].x, b["STG_B"].x, "the two staging zones are not in one column");
    assert!(b["STG_A"].x > b["BASE_B"].x, "staging at x={:.0} is not after the base lane at x={:.0}", b["STG_A"].x, b["BASE_B"].x);
    let lanes: Vec<(&str, usize)> = r.lanes.iter().map(|l| (l.name.as_str(), l.zones)).collect();
    assert_eq!(lanes, [("SRC", 2), ("BASE", 1), ("STG", 2)]);
    // Lanes stand further apart than the columns inside one.
    let o = default_options();
    let src = &r.lanes[0];
    let gap = r.lanes[1].x - (src.x + src.w);
    assert!(gap >= o.zone_gap_x + o.lane_gap_x, "the SRC and BASE lanes are {gap:.0} apart, want at least {:.0}", o.zone_gap_x + o.lane_gap_x);
    // The headers have a band of their own above every box.
    for z in &r.zones {
        assert!(z.y >= r.lanes[0].y + o.lane_head, "{} at y={:.0} reaches into the headers' band", z.id, z.y);
    }
    assert_no_overlap(&r.zones);
}

/// A colour per zone, or the same colour everywhere, does not sort the zones
/// into kinds: no lanes, and the columns are the zone graph's ranks.
#[test]
fn colours_that_sort_nothing_make_no_lanes() {
    for same in [true, false] {
        let mut g = zone_chains(&["a", "b", "c"], &[("a", "b"), ("b", "c")], (vec![], vec![]));
        for (i, z) in g.zones.iter_mut().enumerate() {
            z.color = if same { "#123456" } else { ["#111111", "#222222", "#333333"][i] }.into();
        }
        let r = compute(&g, &Options::default());
        assert!(r.lanes.is_empty(), "same colour={same}: got lanes {:?}", r.lanes);
    }
}

/// A lane's header is written at a size that does not follow the zoom, so a
/// lane narrower than its name cuts it off. Every lane stands at least as wide
/// as the longest header asks for — the lanes of short names too — and a
/// project whose names are short is left as it was.
#[test]
fn every_lane_is_as_wide_as_the_longest_header() {
    let mut ids = vec!["SRC_A".to_string(), "STG_A".to_string()];
    let mut links = vec![("SRC_A".to_string(), "STG_A".to_string())];
    let mut colours = HashMap::from([("SRC_A".to_string(), "#aa00aa"), ("STG_A".to_string(), "#eecc00")]);
    for i in 0..40 {
        let id = format!("EXP_{i}");
        links.push((ids.last().unwrap().clone(), id.clone()));
        colours.insert(id.clone(), "#00aa00");
        ids.push(id);
    }
    let run = |names: HashMap<String, String>| -> LayoutResult {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let links: Vec<(&str, &str)> = links.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mut g = zone_chains(&ids, &links, (vec![], vec![]));
        for z in &mut g.zones {
            z.color = colours[&z.id].into();
        }
        compute(&g, &Options { lane_names: names, ..Default::default() })
    };
    let pitches = |r: &LayoutResult| -> [f64; 2] {
        assert_eq!(r.lanes.len(), 3, "lanes: {:?}", r.lanes);
        [r.lanes[1].x - r.lanes[0].x, r.lanes[2].x - r.lanes[1].x]
    };
    let given = HashMap::from([("#eecc00".to_string(), "Rolling history".to_string())]);
    let plain = run(HashMap::new());
    let named = run(given.clone());
    let (before, after) = (pitches(&plain), pitches(&named));

    let groups = [ZoneGroup { name: "STG_A".into(), ..Default::default() }];
    let need = lane_header_px(&LaneGroup { color: "#eecc00".into(), index: 1, zones: vec![0], ..Default::default() }, &groups, &given);
    // Asked for at the zoom the fit gives the width it ends up with; the width
    // moves a little as the pitch is found, hence the margin.
    let want = 0.8 * need * named.width / LANE_REF_VIEW;
    for (i, p) in after.iter().enumerate() {
        assert!(*p >= want, "lane {i} stands {p:.0} before the next, want at least {want:.0} for a {need:.0} px header");
    }
    assert!(after[0] > before[0] && after[1] > before[1], "the pitch is {after:?} with the long name and {before:?} without: the other lane did not widen with it");
    // The last lane's header has no next one to run on to: its width is all it has.
    assert!(named.lanes[2].w >= want, "the last lane is {:.0} wide, want at least {want:.0}", named.lanes[2].w);
}

/// A subflow keeps the lanes of the project it was cut from: laid out under
/// the project's lanes, its zones keep their order, their names and their
/// numbers, so the header still says which kind of zone the path is in.
#[test]
fn a_subflow_keeps_the_lanes_of_its_project() {
    let frame = vec![
        Lane { color: "#aa00aa".into(), name: "SRC".into(), index: 0, ..Default::default() },
        Lane { color: "#00aa00".into(), index: 1, ..Default::default() },
        Lane { color: "#eecc00".into(), name: "STG".into(), index: 2, ..Default::default() },
    ];
    let colours = HashMap::from([("SRC_A", "#aa00aa"), ("BASE_B", "#00AA00"), ("STG_A", "#eecc00")]);
    let cut = |ids: &[&str], frame: &[Lane]| {
        let g = coloured(zone_chains(ids, &[], (vec![], vec![])), &colours);
        compute(&g, &Options { lane_frame: frame.to_vec(), ..Default::default() })
    };

    let r = cut(&["STG_A", "BASE_B"], &frame);
    assert_eq!(r.lanes.len(), 2, "two zones of two colours under a frame: {:?}", r.lanes);
    assert!(r.lanes[0].index == 1 && r.lanes[1].index == 2 && r.lanes[1].name == "STG", "the lanes lost their place or their name: {:?}", r.lanes);
    // BASE_B alone shares a word with itself, which the project's lane, of
    // other names, does not: the header must not claim it.
    assert_eq!(r.lanes[0].name, "", "the lane was named from a subset, the project's lane has no name");
    assert!(r.lanes[0].x < r.lanes[1].x, "the project's order was not kept: {:?}", r.lanes);

    let one = cut(&["STG_A"], &frame);
    assert!(one.lanes.len() == 1 && one.lanes[0].index == 2 && one.lanes[0].zones == 1, "a single zone should keep its lane: {:?}", one.lanes);
    for z in &one.zones {
        assert!(z.y >= one.lanes[0].y + default_options().lane_head, "{} at y={:.0} reaches into the header's band", z.id, z.y);
    }

    // Without a frame nothing changes: the same zones make no lane.
    assert!(cut(&["STG_A", "BASE_B"], &[]).lanes.is_empty(), "no frame, no shared colour: got lanes");
}
