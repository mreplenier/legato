//! The flow graph and its zones.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use serde::Deserialize;

use super::{Client, escape, first_non_empty, nullable};
use crate::model::{BuildState, Edge, Graph, Node, NodeKind, Zone};

/// The payload of the flow graph endpoint.
///
/// Nodes are keyed by object ref, and edges are implicit in each node's
/// predecessors and successors. The keys are what predecessors and successors
/// refer to, so they — not the ref field — are the identity used for edges.
/// A `BTreeMap` gives the sorted order the layout needs for free: it breaks ties
/// by index, and an unordered map would make it differ between refreshes.
#[derive(Deserialize, Default, Debug)]
pub struct FlowGraphResponse {
    #[serde(default, deserialize_with = "nullable")]
    pub nodes: BTreeMap<String, FlowNode>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct FlowNode {
    #[serde(deserialize_with = "nullable")]
    pub r#ref: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub ty: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub predecessors: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub successors: Vec<String>,
    /// Present on recipe nodes ("python", "sql_query", "sync"…) and drives the
    /// node's colour and icon.
    #[serde(deserialize_with = "nullable")]
    pub recipe_type: String,
    /// The connection or format type on dataset nodes.
    #[serde(deserialize_with = "nullable")]
    pub dataset_type: String,

    // How up to date the object is, and when it was last written.
    //
    // Read defensively: this is the same client-only endpoint as the rest of
    // the payload, the field has carried more than one name across versions,
    // and an object wrongly marked up to date is worse than one left unmarked.
    #[serde(deserialize_with = "nullable")]
    pub build_state: String,
    #[serde(deserialize_with = "nullable")]
    pub last_build_state: String,
    #[serde(deserialize_with = "nullable")]
    pub state: String,
    #[serde(deserialize_with = "nullable")]
    pub last_built_on: i64,
    #[serde(deserialize_with = "nullable")]
    pub last_build_time: i64,
}

/// Maps what the instance said onto what this client knows.
///
/// Matched on substrings rather than against a fixed list: DSS adds and renames
/// states between versions, and OUT_OF_DATE, OUTOFDATE or NEEDS_REBUILD all
/// mean the one thing a person wants to know.
pub fn build_state(values: &[&str]) -> BuildState {
    for v in values {
        let u = v.replace('_', "").to_uppercase();
        let has = |s: &str| u.contains(s);
        if u.is_empty() {
            continue;
        }
        if has("FAIL") || has("ERROR") || has("ABORT") {
            return BuildState::Failed;
        }
        if has("OUTOFDATE") || has("NEEDSREBUILD") || has("NEEDSBUILD") {
            return BuildState::OutOfDate;
        }
        if has("EMPTY") || has("NOTBUILT") || has("NEVERBUILT") {
            return BuildState::Empty;
        }
        if has("BUILT") || has("OK") || has("DONE") || has("UPTODATE") {
            return BuildState::Built;
        }
    }
    BuildState::Unknown
}

/// Maps a DSS graph node type onto the internal kind.
///
/// COMPUTABLE_ marks data objects and RUNNABLE_ recipes and tasks. Unrecognised
/// types are mapped by prefix rather than rejected: Dataiku adds node types
/// between minor versions, and a new object type should render as a generic
/// node instead of vanishing from the flow.
pub fn node_kind_from_type(t: &str) -> NodeKind {
    match t {
        "COMPUTABLE_DATASET" => NodeKind::Dataset,
        "COMPUTABLE_FOLDER" => NodeKind::ManagedFolder,
        "COMPUTABLE_SAVED_MODEL" => NodeKind::SavedModel,
        "COMPUTABLE_STREAMING_ENDPOINT" => NodeKind::StreamingEndpoint,
        "COMPUTABLE_MODEL_EVALUATION_STORE" => NodeKind::ModelEvaluationStore,
        "RUNNABLE_RECIPE" | "RUNNABLE_IMPLICIT_RECIPE" | "RUNNABLE_LABELING_TASK" => NodeKind::Recipe,
        _ if t.starts_with("RUNNABLE_") => NodeKind::Recipe,
        _ if t.starts_with("COMPUTABLE_") => NodeKind::Dataset,
        _ => NodeKind::Unknown,
    }
}

/// Separates a foreign object reference into its project key and name. DSS
/// writes cross-project references as PROJECTKEY.objectName; local ones carry
/// no prefix. Project keys are uppercase alphanumeric with underscores, which
/// is what makes the prefix safe to detect.
pub fn split_ref(r: &str) -> (&str, &str) {
    match r.find('.') {
        Some(i) if i > 0 => {
            let prefix = &r[..i];
            if prefix.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
                (prefix, &r[i + 1..])
            } else {
                ("", r)
            }
        }
        _ => ("", r),
    }
}

impl Client {
    /// A project's flow, converted into the internal model.
    ///
    /// Called by Dataiku's Python client but absent from the published REST
    /// reference, so its shape carries no stability contract.
    pub async fn flow_graph(&self, project_key: &str) -> Result<Graph> {
        // The trailing slash is required; without it DSS answers 404.
        let path = format!("/projects/{}/flow/graph/", escape(project_key));
        let resp: FlowGraphResponse = self.get(&path, &[]).await?;
        Ok(build_graph(project_key, &resp))
    }

    /// A project's flow zones and the zone each object belongs to, keyed by the
    /// reference the flow graph uses. Client-only endpoint, no contract.
    pub async fn flow_zones(&self, project_key: &str) -> Result<(Vec<Zone>, HashMap<String, String>)> {
        let path = format!("/projects/{}/flow/zones/", escape(project_key));
        let resp: Vec<ZoneResponse> = self.get(&path, &[]).await?;
        Ok(build_zones(project_key, &resp))
    }
}

/// Converts the API payload into a model graph, apart from the request so it
/// can be tested against recorded payloads.
pub fn build_graph(project_key: &str, resp: &FlowGraphResponse) -> Graph {
    let mut nodes = Vec::with_capacity(resp.nodes.len());
    for (k, n) in &resp.nodes {
        let (foreign, name) = split_ref(k);
        let mut node = Node {
            id: k.clone(),
            name: if n.name.is_empty() { name.to_string() } else { n.name.clone() },
            kind: node_kind_from_type(&n.ty),
            sub_type: first_non_empty(&[&n.recipe_type, &n.dataset_type]).to_string(),
            state: build_state(&[&n.build_state, &n.last_build_state, &n.state]),
            last_built: if n.last_built_on != 0 { n.last_built_on } else { n.last_build_time },
            ..Default::default()
        };
        // Only a reference to a *different* project makes the node foreign;
        // DSS sometimes prefixes local objects with their own project key.
        if !foreign.is_empty() && foreign != project_key {
            node.foreign_project = foreign.to_string();
        }
        nodes.push(node);
    }

    // Edges from successors, then any predecessor relation not already covered.
    // DSS reports both directions and they should agree, but deriving from one
    // side only would drop an edge whenever they do not, and a missing edge in
    // a flow view is worse than a duplicate.
    let mut seen = HashSet::new();
    let mut edges = Vec::with_capacity(resp.nodes.len() * 2);
    let mut add = |from: &str, to: &str| {
        if seen.insert((from.to_string(), to.to_string())) {
            edges.push(Edge::new(from, to));
        }
    };
    for (k, n) in &resp.nodes {
        for s in &n.successors {
            add(k, s);
        }
    }
    for (k, n) in &resp.nodes {
        for p in &n.predecessors {
            add(p, k);
        }
    }
    Graph::new(project_key, nodes, edges)
}

/// One entry of the flow zones payload.
///
/// Client-only endpoint whose field names have moved between versions; the
/// alternate spellings are read defensively, because a zone this client cannot
/// name is worse than no zones at all.
#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct ZoneResponse {
    #[serde(deserialize_with = "nullable")]
    pub id: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(deserialize_with = "nullable")]
    pub color: String,
    #[serde(deserialize_with = "nullable")]
    pub items: Vec<ZoneItem>,
}

/// One object in a zone. objectId/objectType is the spelling the probe found;
/// ref/id/name and type are accepted as fallbacks.
#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct ZoneItem {
    #[serde(deserialize_with = "nullable")]
    pub object_id: String,
    #[serde(deserialize_with = "nullable")]
    pub object_type: String,
    #[serde(deserialize_with = "nullable")]
    pub project_key: String,
    #[serde(deserialize_with = "nullable")]
    pub r#ref: String,
    #[serde(deserialize_with = "nullable")]
    pub id: String,
    #[serde(deserialize_with = "nullable")]
    pub name: String,
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub ty: String,
}

impl ZoneItem {
    /// The key this item has in the flow graph. A cross-project item carries
    /// its own project key and is referenced as PROJECTKEY.name, exactly as the
    /// graph spells it.
    pub fn graph_ref(&self, project_key: &str) -> String {
        let name = first_non_empty(&[&self.object_id, &self.r#ref, &self.id, &self.name]);
        if name.is_empty() {
            return String::new();
        }
        if !self.project_key.is_empty() && self.project_key != project_key {
            return format!("{}.{}", self.project_key, name);
        }
        name.to_string()
    }
}

/// Converts the payload, apart from the request so it can be tested.
pub fn build_zones(project_key: &str, resp: &[ZoneResponse]) -> (Vec<Zone>, HashMap<String, String>) {
    let mut zones = Vec::with_capacity(resp.len());
    let mut by_ref = HashMap::new();
    for z in resp {
        let id = first_non_empty(&[&z.id, &z.name]);
        if id.is_empty() {
            continue;
        }
        let name = first_non_empty(&[&z.name, &z.id]);
        zones.push(Zone { id: id.into(), name: name.into(), color: z.color.clone(), empty: false });
        for item in &z.items {
            let r = item.graph_ref(project_key);
            // First zone wins. DSS holds an object in exactly one zone, so a
            // duplicate means the payload disagrees with itself, and picking
            // deterministically beats picking by map order.
            if !r.is_empty() {
                by_ref.entry(r).or_insert_with(|| id.to_string());
            }
        }
    }
    (zones, by_ref)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const REALISTIC_FLOW: &str = r#"{"nodes":{
      "orders": {"ref":"orders","type":"COMPUTABLE_DATASET","datasetType":"PostgreSQL","predecessors":[],"successors":["compute_orders_clean"]},
      "REFDATA.countries": {"ref":"REFDATA.countries","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["compute_orders_clean"]},
      "compute_orders_clean": {"ref":"compute_orders_clean","type":"RUNNABLE_RECIPE","recipeType":"python","predecessors":["orders","REFDATA.countries"],"successors":["orders_clean"]},
      "orders_clean": {"ref":"orders_clean","type":"COMPUTABLE_DATASET","predecessors":["compute_orders_clean"],"successors":[]}
    }}"#;

    #[test]
    fn flow_graph_parses_nodes_and_derives_edges() {
        let resp: FlowGraphResponse = serde_json::from_str(REALISTIC_FLOW).unwrap();
        let g = build_graph("SALES", &resp);
        assert_eq!(g.nodes.len(), 4);
        let recipe = g.node("compute_orders_clean").unwrap();
        assert_eq!(recipe.kind, NodeKind::Recipe);
        assert_eq!(recipe.sub_type, "python");
        let foreign = g.node("REFDATA.countries").unwrap();
        assert!(foreign.foreign());
        assert_eq!(foreign.foreign_project, "REFDATA");
        assert_eq!(foreign.name, "countries");
        let got: HashSet<String> = g.edges.iter().map(|e| format!("{}->{}", e.from, e.to)).collect();
        assert_eq!(g.edges.len(), 3);
        for want in
            ["orders->compute_orders_clean", "REFDATA.countries->compute_orders_clean", "compute_orders_clean->orders_clean"]
        {
            assert!(got.contains(want), "missing {want}");
        }
    }

    #[test]
    fn edges_are_the_union_of_both_directions() {
        let resp: FlowGraphResponse = serde_json::from_str(
            r#"{"nodes":{"a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":[],"successors":[]},
                         "b":{"ref":"b","type":"RUNNABLE_RECIPE","predecessors":["a"],"successors":null}}}"#,
        )
        .unwrap();
        let g = build_graph("P", &resp);
        assert_eq!(g.edges, vec![Edge::new("a", "b")]);
    }

    #[test]
    fn node_kinds_map_by_prefix_when_unknown() {
        for (t, want) in [
            ("COMPUTABLE_DATASET", NodeKind::Dataset),
            ("COMPUTABLE_FOLDER", NodeKind::ManagedFolder),
            ("COMPUTABLE_SAVED_MODEL", NodeKind::SavedModel),
            ("COMPUTABLE_STREAMING_ENDPOINT", NodeKind::StreamingEndpoint),
            ("RUNNABLE_RECIPE", NodeKind::Recipe),
            ("RUNNABLE_IMPLICIT_RECIPE", NodeKind::Recipe),
            ("RUNNABLE_LABELING_TASK", NodeKind::Recipe),
            ("COMPUTABLE_SOMETHING_NEW", NodeKind::Dataset),
            ("RUNNABLE_SOMETHING_NEW", NodeKind::Recipe),
            ("WHAT_IS_THIS", NodeKind::Unknown),
        ] {
            assert_eq!(node_kind_from_type(t), want, "{t}");
        }
    }

    #[test]
    fn refs_split_only_on_a_project_key() {
        for (r, p, n) in [
            ("orders", "", "orders"),
            ("REFDATA.countries", "REFDATA", "countries"),
            ("MY_PROJ_2.some_dataset", "MY_PROJ_2", "some_dataset"),
            ("sales.2024", "", "sales.2024"),
            (".leading", "", ".leading"),
        ] {
            assert_eq!(split_ref(r), (p, n), "{r}");
        }
    }

    #[test]
    fn edges_to_unknown_nodes_are_dropped() {
        let resp: FlowGraphResponse = serde_json::from_str(
            r#"{"nodes":{"a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["ghost"]}}}"#,
        )
        .unwrap();
        let g = build_graph("P", &resp);
        assert_eq!((g.nodes.len(), g.edges.len()), (1, 0));
    }

    #[test]
    fn build_states_are_read_by_substring() {
        assert_eq!(build_state(&["", "OUT_OF_DATE"]), BuildState::OutOfDate);
        assert_eq!(build_state(&["NEVER_BUILT"]), BuildState::Empty);
        assert_eq!(build_state(&["FAILED"]), BuildState::Failed);
        assert_eq!(build_state(&["UP_TO_DATE"]), BuildState::Built);
        assert_eq!(build_state(&["whatever"]), BuildState::Unknown);
    }

    fn item(f: impl FnOnce(&mut ZoneItem)) -> ZoneItem {
        let mut i = ZoneItem::default();
        f(&mut i);
        i
    }

    #[test]
    fn zones_are_parsed_and_mapped_to_graph_refs() {
        let (zones, by_ref) = build_zones(
            "SALES",
            &[
                ZoneResponse {
                    id: "z1".into(),
                    name: "Ingestion".into(),
                    color: "#4c8dff".into(),
                    items: vec![item(|i| i.object_id = "raw_sales".into()), item(|i| i.object_id = "clean".into())],
                },
                ZoneResponse {
                    id: "z2".into(),
                    name: "Exposition".into(),
                    color: String::new(),
                    items: vec![
                        item(|i| {
                            i.object_id = "refdata".into();
                            i.project_key = "REF".into()
                        }),
                        item(|i| {
                            i.object_id = "mart".into();
                            i.project_key = "SALES".into()
                        }),
                    ],
                },
            ],
        );
        assert_eq!(zones.len(), 2);
        assert_eq!((zones[0].name.as_str(), zones[0].color.as_str()), ("Ingestion", "#4c8dff"));
        for (r, z) in [("raw_sales", "z1"), ("clean", "z1"), ("REF.refdata", "z2"), ("mart", "z2")] {
            assert_eq!(by_ref.get(r).map(String::as_str), Some(z), "{r}");
        }
    }

    #[test]
    fn zone_item_alternate_spellings_are_accepted() {
        let (_, by_ref) = build_zones(
            "SALES",
            &[ZoneResponse {
                id: "z".into(),
                name: "Z".into(),
                color: String::new(),
                items: vec![
                    item(|i| i.r#ref = "by_ref".into()),
                    item(|i| i.id = "by_id".into()),
                    item(|i| i.name = "by_name".into()),
                ],
            }],
        );
        for r in ["by_ref", "by_id", "by_name"] {
            assert_eq!(by_ref.get(r).map(String::as_str), Some("z"));
        }
    }

    #[test]
    fn a_nameless_zone_is_skipped_and_a_named_one_falls_back_to_its_id() {
        let (zones, _) = build_zones(
            "SALES",
            &[
                ZoneResponse { items: vec![item(|i| i.object_id = "orphan".into())], ..Default::default() },
                ZoneResponse { id: "only-id".into(), items: vec![item(|i| i.object_id = "x".into())], ..Default::default() },
            ],
        );
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].name, "only-id");
    }

    /// client_test.go: map iteration order is random, so node order must be
    /// sorted or the layout would shift between refreshes.
    #[test]
    fn node_order_is_deterministic() {
        let resp: FlowGraphResponse = serde_json::from_str(REALISTIC_FLOW).unwrap();
        let first: Vec<String> = build_graph("SALES", &resp).nodes.into_iter().map(|n| n.id).collect();
        for _ in 0..20 {
            let again: Vec<String> = build_graph("SALES", &resp).nodes.into_iter().map(|n| n.id).collect();
            assert_eq!(again, first);
        }
    }

    /// client_test.go: an empty flow is legitimate, not an error.
    #[tokio::test]
    async fn an_empty_flow_is_not_an_error() {
        let c = crate::dss::fake::client(std::sync::Arc::new(|_, _, _| crate::dss::fake::body(r#"{"nodes":{}}"#))).await;
        assert!(c.flow_graph("EMPTY").await.unwrap().nodes.is_empty());
    }
}
