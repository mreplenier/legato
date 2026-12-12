//! The column lineage of a dataset, ready to paint.
//!
//! The walk needs the recipes along the way and the page has only the flow, so
//! this is a request; the layout is done here too, so that what reaches the
//! page is boxes, rows and wires at their final coordinates, and the page only
//! has to grow the cards it already shows into them.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use super::flow::flow_scale;
use super::{Server, project_key, within};
use crate::dss::Client;
use crate::dss::coltrace::{DatasetLineage, LineageEnd};
use crate::layout::columns::{ColBox, ColCell, ColPlacedBox, ColPlacedLane, ColPlacedWire, ColWire, layout_columns};
use crate::layout::{self, Lane};
use crate::model::{Graph, NodeKind};

/// A dataset's column lineage, laid out.
#[derive(Serialize, Default)]
pub(crate) struct ColumnLineageResponse {
    pub(crate) project: String,
    pub(crate) dataset: String,
    pub(crate) boxes: Vec<LineageBox>,
    pub(crate) links: Vec<LineageLink>,
    /// The flow's lanes the tables stand in, with the header the flow writes
    /// over each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) lanes: Vec<LineageLane>,
    /// The recipes the lineage could not read, once each: what the page's
    /// impasses name them in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) stops: Vec<LineageStopInfo>,
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// The counts the page writes in its pill and its list of impasses.
    pub(crate) summary: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) partial: String,
}

/// A table.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineageBox {
    #[serde(flatten)]
    pub(crate) placed: ColPlacedBox,
    /// "dataset"; `sub_type` is the connection the card's icon is drawn from.
    pub(crate) kind: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) sub_type: String,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) sub: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) focus: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) others: usize,
    /// The table has no schema: its rows are only what links named.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) undeclared: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) foreign: bool,
    /// The places a row's lineage stopped, by row name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) ends: BTreeMap<String, Vec<LineageEnd>>,
}

/// A run of columns under the header of a flow lane, named as the flow names
/// it.
#[derive(Serialize)]
pub(crate) struct LineageLane {
    #[serde(flatten)]
    pub(crate) placed: ColPlacedLane,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) color: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) name: String,
    pub(crate) index: usize,
}

/// A recipe that could not be read: what it is as the flow says it, why, how
/// many columns run into it, and the first of them — where the page takes
/// someone who asks to see it.
#[derive(Serialize)]
pub(crate) struct LineageStopInfo {
    pub(crate) recipe: String,
    pub(crate) label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) reason: String,
    pub(crate) columns: usize,
    pub(crate) table: String,
    pub(crate) column: String,
}

/// How far a link into a recipe that could not be read runs out of its row:
/// far enough to read as going somewhere, well short of the next layer.
const STUB_LEN: f64 = 44.0;

/// A hop between two rows, or a link out of a row into a recipe that could
/// not be read.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineageLink {
    #[serde(flatten)]
    pub(crate) placed: ColPlacedWire,
    pub(crate) from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) from_col: String,
    pub(crate) to: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) to_col: String,
    pub(crate) recipe: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) derived: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) expr: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) inner: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) note: String,
    /// The far end is a recipe that was not read, and nothing past it was
    /// found by name either: a stub out of its row, labelled with what the
    /// recipe is.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) stop: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) label: String,
    /// The two rows are joined by their name across a recipe that was not
    /// read — a guess, drawn dotted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) by_name: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Server {
    /// A dataset's column lineage, laid out at the flow's scale for `em`;
    /// the inner error when it is not a dataset of this flow.
    pub(crate) async fn column_lineage(&self, client: &Client, project: &str, dataset: &str, em: &str) -> anyhow::Result<Result<ColumnLineageResponse, String>> {
        // One read per recipe crossed, against an instance that may be slow,
        // and asked once per click rather than polled.
        let work = async {
            let graph = self.graph_for(client, project).await?;
            if graph.node(dataset).is_none_or(|n| n.kind != NodeKind::Dataset) {
                return Ok((graph, None));
            }
            let lineage = client.trace_dataset(project, Some(&graph), dataset).await?;
            Ok((graph, Some(lineage)))
        };
        let (graph, lineage) = match within(90, work).await? {
            (g, Some(l)) => (g, l),
            (_, None) => return Ok(Err(tr(format!("« {dataset} » is not a dataset of this flow"), format!("« {dataset} » n'est pas un dataset de ce flow")))),
        };
        let scale = flow_scale(em);
        // The flow's lanes, off its cached layout when it is warm, as a
        // subflow does: the tables stand in the lanes the flow shows them in.
        let lanes = match self.cached(&project_key(client, project)) {
            Some((payload, ..)) => payload.lanes.clone(),
            None => {
                let lane_names = self.lane_names(&client.instance().name, project);
                layout::compute(&graph, &layout::Options { char_scale: scale, lane_names, ..Default::default() }).lanes
            }
        };
        Ok(Ok(layout_lineage(&lineage, &graph, scale, &lanes)))
    }
}

/// A lineage turned into boxes and wires; apart from the handler so that it
/// can be tested on a lineage written by hand.
fn layout_lineage(l: &DatasetLineage, graph: &Graph, scale: f64, lanes: &[Lane]) -> ColumnLineageResponse {
    let mut out = ColumnLineageResponse {
        project: l.project.clone(),
        dataset: l.dataset.clone(),
        reason: l.reason.clone(),
        partial: l.partial.clone(),
        ..Default::default()
    };

    // A lane is a colour: a box stands in the lane of its zone's colour, by its
    // place, from 1, in the flow's lanes.
    let lane_of_color: HashMap<String, usize> = lanes.iter().enumerate().map(|(i, ln)| (ln.color.to_lowercase(), i + 1)).collect();
    let zone = |id: &str| graph.zones.iter().find(|z| z.id == id);
    let lane_of = |id: &str| {
        let color = graph.node(id).and_then(|n| zone(&n.zone)).map(|z| z.color.to_lowercase());
        color.and_then(|c| lane_of_color.get(&c).copied()).unwrap_or(0)
    };

    let mut boxes = vec![];
    let mut metas = vec![];
    for t in &l.tables {
        let mut b = ColBox {
            id: t.name.clone(),
            title: t.name.clone(),
            others: t.others,
            focus: t.name == l.dataset,
            lane: if lanes.is_empty() { 0 } else { lane_of(&t.name) },
            columns: t.columns.iter().map(|c| ColCell { name: c.name.clone(), r#type: c.r#type.clone() }).collect(),
            ..Default::default()
        };
        let mut meta = LineageBox {
            placed: ColPlacedBox::default(),
            kind: "dataset",
            sub_type: String::new(),
            title: t.name.clone(),
            sub: if t.undeclared { tr("undeclared schema", "schéma non déclaré").into() } else { String::new() },
            focus: b.focus,
            others: t.others,
            undeclared: t.undeclared,
            foreign: false,
            ends: BTreeMap::new(),
        };
        if let Some(n) = graph.node(&t.name) {
            meta.sub_type = n.sub_type.clone();
            if !t.undeclared {
                meta.sub = n.sub_type.clone();
            }
            meta.foreign = !n.foreign_project.is_empty();
            if !n.name.is_empty() {
                (meta.title, b.title) = (n.name.clone(), n.name.clone());
            }
            // The lane says the kind of zone, not which one: the zone's own
            // name goes on the card, after what it already said.
            if let Some(z) = zone(&n.zone).filter(|z| !z.name.is_empty()) {
                meta.sub = format!("{} · {}", meta.sub, z.name).trim_start_matches(" · ").to_string();
            }
        }
        b.sub = meta.sub.clone();
        boxes.push(b);
        metas.push(meta);
    }
    let mut stop_at = HashMap::new();
    for st in &l.stops {
        let label = graph.node(&st.recipe).map(layout::recipe_label).unwrap_or_else(|| st.r#type.clone());
        stop_at.insert(st.recipe.clone(), out.stops.len());
        out.stops.push(LineageStopInfo {
            recipe: st.recipe.clone(),
            label: format!("{label} · {}", tr("not read", "non lu")),
            reason: st.reason.clone(),
            columns: 0,
            table: String::new(),
            column: String::new(),
        });
    }

    let mut wires = vec![];
    let by_name = l.links.iter().filter(|s| s.by_name).count();
    for s in &l.links {
        wires.push(ColWire { from: s.from_dataset.clone(), from_col: s.from_column.clone(), to: s.to_dataset.clone(), to_col: s.to_column.clone() });
        out.links.push(LineageLink {
            from: s.from_dataset.clone(),
            from_col: s.from_column.clone(),
            to: s.to_dataset.clone(),
            to_col: s.to_column.clone(),
            recipe: s.recipe.clone(),
            derived: s.derived,
            kind: s.kind.clone(),
            expr: s.expr.clone(),
            inner: s.inner.clone(),
            note: s.note.clone(),
            by_name: s.by_name,
            ..Default::default()
        });
    }
    let mut ends: HashMap<&str, BTreeMap<String, Vec<LineageEnd>>> = HashMap::new();
    let mut cut = HashSet::new();
    let mut impasses = 0;
    for e in &l.lost {
        let end = &e.end;
        ends.entry(&end.dataset).or_default().entry(end.column.clone()).or_default().push(e.clone());
        // A column born in its recipe is where it starts, not where the reading
        // failed; a recipe that could not be read is one impasse however many
        // columns run into it.
        if !end.origin && !e.stop {
            impasses += 1;
        }
        if !e.stop || !cut.insert((&end.dataset, &end.column, &end.recipe)) {
            continue;
        }
        let mut link = if e.side == "up" {
            LineageLink { from: end.recipe.clone(), to: end.dataset.clone(), to_col: end.column.clone(), ..Default::default() }
        } else {
            LineageLink { from: end.dataset.clone(), from_col: end.column.clone(), to: end.recipe.clone(), ..Default::default() }
        };
        (link.recipe, link.stop) = (end.recipe.clone(), true);
        if let Some(&i) = stop_at.get(&end.recipe) {
            let st = &mut out.stops[i];
            link.label = st.label.clone();
            if st.columns == 0 {
                (st.table, st.column) = (end.dataset.clone(), end.column.clone());
            }
            st.columns += 1;
        }
        // The layout skips a wire to a box it was not given, and keeps its
        // place: the stub's ends are set once its row is placed.
        wires.push(ColWire { from: link.from.clone(), from_col: link.from_col.clone(), to: link.to.clone(), to_col: link.to_col.clone() });
        out.links.push(link);
    }

    let placed = layout_columns(&boxes, &wires, scale);
    let mut row_at = HashMap::new();
    for b in &placed.boxes {
        for r in &b.rows {
            row_at.insert((b.id.as_str(), r.name.to_lowercase()), r.y);
        }
    }
    let box_at: HashMap<&str, &ColPlacedBox> = placed.boxes.iter().map(|b| (b.id.as_str(), b)).collect();
    for (link, wire) in out.links.iter_mut().zip(&placed.wires) {
        link.placed = *wire;
        if !link.stop {
            continue;
        }
        let y = |b: &ColPlacedBox, col: &str| row_at.get(&(b.id.as_str(), col.to_lowercase())).copied().unwrap_or(0.0);
        if let Some(b) = box_at.get(link.from.as_str()) {
            let y = y(b, &link.from_col);
            link.placed = ColPlacedWire { x1: b.x + b.w, y1: y, x2: b.x + b.w + STUB_LEN, y2: y };
        } else if let Some(b) = box_at.get(link.to.as_str()) {
            let y = y(b, &link.to_col);
            link.placed = ColPlacedWire { x1: b.x - STUB_LEN, y1: y, x2: b.x, y2: y };
        }
    }
    for (p, mut m) in placed.boxes.iter().zip(metas) {
        m.ends = ends.remove(p.id.as_str()).unwrap_or_default();
        m.placed = p.clone();
        out.boxes.push(m);
    }
    for p in &placed.lanes {
        let ln = &lanes[p.lane - 1];
        out.lanes.push(LineageLane { placed: p.clone(), color: ln.color.clone(), name: ln.name.clone(), index: ln.index });
    }
    (out.width, out.height) = (placed.width, placed.height);
    out.summary = columns_summary(l.tables.len(), l.links.len(), by_name, impasses + l.stops.len());
    out
}

fn columns_summary(tables: usize, links: usize, by_name: usize, impasses: usize) -> String {
    let mut s = format!("{} · {}", plural(tables, "table", "tables"), plural(links, tr("link", "lien"), tr("links", "liens")));
    if by_name > 0 {
        s += &tr(format!(" of which ≈ {by_name} by name"), format!(" dont ≈ {by_name} par le nom"));
    }
    if impasses > 0 {
        s += &format!(" · {}", plural(impasses, tr("dead end", "impasse"), tr("dead ends", "impasses")));
    }
    s
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dss::datasets::DatasetColumn;
    use crate::dss::coltrace::{LineageStop, LineageTable, LostEnd, TrailStep};
    use crate::model::{Edge, Node, Zone};

    fn node(id: &str, kind: NodeKind, sub_type: &str) -> Node {
        Node { id: id.into(), name: id.into(), kind, sub_type: sub_type.into(), ..Default::default() }
    }

    fn table(name: &str, cols: &[&str]) -> LineageTable {
        LineageTable { name: name.into(), columns: cols.iter().map(|c| DatasetColumn { name: (*c).into(), r#type: String::new() }).collect(), ..Default::default() }
    }

    fn step(recipe: &str, from: &str, col: &str, to: &str) -> TrailStep {
        TrailStep { recipe: recipe.into(), from_dataset: from.into(), from_column: col.into(), to_dataset: to.into(), to_column: col.into(), ..Default::default() }
    }

    // A recipe that could not be read is no box of its own: every column that
    // runs into it gets a stub out of its row, labelled with the recipe, and the
    // recipe is counted once; a column born in its recipe is said on its row and
    // not counted as an impasse.
    #[test]
    fn a_column_lineage_draws_where_it_stopped() {
        let graph = Graph::new(
            "P",
            vec![
                node("a", NodeKind::Dataset, "Snowflake"),
                node("b", NodeKind::Dataset, "Snowflake"),
                node("compute_a", NodeKind::Recipe, "sql_query"),
                node("compute_py", NodeKind::Recipe, "python"),
            ],
            vec![],
        );
        let lost = |col: &str, recipe: &str, reason: &str, origin: bool, side: &str, stop: bool| LineageEnd {
            end: LostEnd { dataset: "a".into(), column: col.into(), recipe: recipe.into(), reason: reason.into(), origin },
            side: side.into(),
            stop,
        };
        let l = DatasetLineage {
            project: "P".into(),
            dataset: "a".into(),
            tables: vec![table("a", &["x", "y", "d"]), table("b", &["x"])],
            links: vec![step("compute_a", "b", "x", "a")],
            lost: vec![
                lost("x", "compute_py", "pas du SQL", false, "down", true),
                lost("y", "compute_py", "pas du SQL", false, "down", true),
                lost("d", "compute_a", "née ici", true, "up", false),
            ],
            stops: vec![LineageStop { recipe: "compute_py".into(), r#type: "python".into(), side: "down".into(), reason: "pas du SQL".into() }],
            ..Default::default()
        };
        let got = layout_lineage(&l, &graph, 1.0, &[]);
        assert!(got.boxes.iter().all(|b| b.placed.id != "compute_py"));
        let st = &got.stops[..];
        assert!(st.len() == 1 && st[0].label == "Python · non lu" && st[0].columns == 2 && st[0].table == "a", "{:?}", st.len());
        let a = &got.boxes[0];
        let stubs: Vec<&LineageLink> = got.links.iter().filter(|l| l.stop).collect();
        assert_eq!(stubs.len(), 2);
        for link in stubs {
            let y = a.placed.rows.iter().find(|r| r.name == link.from_col).map(|r| r.y).unwrap();
            let w = link.placed;
            assert!(link.label == "Python · non lu" && w.x1 == a.placed.x + a.placed.w && w.x2 > w.x1 && w.y1 == y && w.y2 == y);
        }
        assert_eq!((a.placed.id.as_str(), a.ends.get("d").map(Vec::len)), ("a", Some(1)));
        assert_eq!(got.summary, "2 tables · 1 lien · 1 impasse");
    }

    // The tables stand in the flow's lanes: a lane per colour their zones have,
    // named as the flow's header says it, and a table of another project in
    // none. Each card names its own zone.
    #[test]
    fn a_column_lineage_stands_in_the_flows_lanes() {
        let mut graph = Graph::new(
            "P",
            vec![
                node("src_a", NodeKind::Dataset, ""),
                node("src_b", NodeKind::Dataset, ""),
                node("out", NodeKind::Dataset, ""),
                Node { foreign_project: "Q".into(), ..node("other", NodeKind::Dataset, "") },
                node("r1", NodeKind::Recipe, ""),
                node("r2", NodeKind::Recipe, ""),
            ],
            vec![Edge::new("src_a", "r1"), Edge::new("r1", "out"), Edge::new("src_b", "r2"), Edge::new("r2", "out")],
        );
        let zone = |id: &str, name: &str, color: &str| Zone { id: id.into(), name: name.into(), color: color.into(), ..Default::default() };
        let by_ref = [("src_a", "z1"), ("r1", "z1"), ("src_b", "z2"), ("r2", "z2"), ("out", "z3")];
        graph.attach_zones(
            vec![zone("z1", "SRC_ONE", "#2ab1ac"), zone("z2", "SRC_TWO", "#2AB1AC"), zone("z3", "MART", "#9e7cf2")],
            &by_ref.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        );
        let lanes = [
            Lane { color: "#2ab1ac".into(), name: "SRC".into(), index: 0, ..Default::default() },
            Lane { color: "#9e7cf2".into(), index: 1, ..Default::default() },
        ];
        let l = DatasetLineage {
            project: "P".into(),
            dataset: "out".into(),
            tables: vec![table("out", &["x", "y", "z"]), table("src_a", &["x"]), table("src_b", &["y"]), table("other", &["z"])],
            links: vec![step("r1", "src_a", "x", "out"), step("r2", "src_b", "y", "out"), step("r2", "other", "z", "out")],
            ..Default::default()
        };
        let got = layout_lineage(&l, &graph, 1.0, &lanes);
        assert_eq!(got.lanes.len(), 2);
        let (first, second) = (&got.lanes[0], &got.lanes[1]);
        assert_eq!((first.name.as_str(), first.placed.tables, first.color.as_str()), ("SRC", 2, "#2ab1ac"));
        assert_eq!((second.index, second.placed.tables), (1, 1));
        let at: HashMap<&str, &LineageBox> = got.boxes.iter().map(|b| (b.placed.id.as_str(), b)).collect();
        assert!(at["src_a"].placed.x < second.placed.x && at["out"].placed.x >= second.placed.x);
        assert_eq!((at["src_a"].sub.as_str(), at["out"].sub.as_str(), at["other"].sub.as_str()), ("SRC_ONE", "MART", ""));
        assert!(at["other"].placed.x < first.placed.x, "la table d'un autre projet devrait précéder les lanes");
    }

    // A link by name reaches the page as one, and the count says how many of
    // the links are only that. A table with no lineage at all still sends a
    // list of links, empty.
    #[test]
    fn a_column_lineage_counts_its_links_by_name() {
        let graph = Graph::new("P", vec![node("a", NodeKind::Dataset, ""), node("b", NodeKind::Dataset, ""), node("compute_py", NodeKind::Recipe, "python")], vec![]);
        let by_name = TrailStep { by_name: true, note: "≈ relié par le nom".into(), ..step("compute_py", "b", "x", "a") };
        let l = DatasetLineage {
            project: "P".into(),
            dataset: "a".into(),
            tables: vec![table("a", &["x", "y"]), table("b", &["x", "y"])],
            links: vec![by_name, step("compute_py", "b", "y", "a")],
            ..Default::default()
        };
        let got = layout_lineage(&l, &graph, 1.0, &[]);
        assert!(got.links[0].by_name && !got.links[1].by_name);
        assert_eq!(got.summary, "2 tables · 2 liens dont ≈ 1 par le nom");

        let alone = DatasetLineage { project: "P".into(), dataset: "a".into(), tables: vec![table("a", &["x"])], ..Default::default() };
        let json = serde_json::to_value(layout_lineage(&alone, &graph, 1.0, &[])).unwrap();
        assert_eq!(json["links"], serde_json::json!([]));
    }
}
