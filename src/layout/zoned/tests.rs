//! zoned_test.go and text_test.go, ported: a grid of sources as wide as its
//! longest name, and the operation a recipe chip says.

use super::*;
use crate::layout::{default_options, recipe_label};

#[test]
fn a_source_grid_column_holds_its_longest_name() {
    let long = "int_r_core_spider_t_cartes_nationales_identite";
    let node = |id: &str| GNode { id: id.into(), name: id.into(), kind: NodeKind::Dataset, ..Default::default() };
    let nodes = [node("a"), node(long), node("b")];
    let opts = default_options();
    let res = grid_layout(&nodes, 2, &opts);
    let (want, _) = size_of(&nodes[1], &opts);
    assert!(want > opts.node_width, "test needs a name wider than a default card, got {want}");
    for n in &res.nodes {
        if n.id == "b" {
            assert_eq!(n.w, opts.node_width, "b: width, want the default");
            assert_eq!(n.x, want + opts.layer_gap, "b: x");
        } else {
            assert_eq!(n.w, want, "{}: width, want the column's", n.id);
        }
    }
    assert_eq!(res.width, want + opts.layer_gap + opts.node_width);
}

#[test]
fn a_recipe_chip_says_the_operation_as_dss_names_it() {
    for (sub_type, want) in [
        ("sql_query", "SQL"),
        ("shaker", "Prepare"),
        ("grouping", "Group"),
        ("join", "Join"),
        ("sparksql_query", "Spark SQL"),
        ("window_thing", "Window thing"),
    ] {
        let n = GNode { kind: NodeKind::Recipe, sub_type: sub_type.into(), ..Default::default() };
        assert_eq!(recipe_label(&n), want, "{sub_type}");
    }
    let n = GNode { kind: NodeKind::Recipe, name: "compute_x".into(), ..Default::default() };
    assert_eq!(recipe_label(&n), "compute_x", "no type: the name");
}
