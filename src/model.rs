//! The internal representation of Dataiku objects.
//!
//! These types are deliberately independent of the DSS REST payloads: the API
//! shape varies between DSS versions and carries volatile fields we do not want
//! leaking into layout, rendering or the git mirror. Adapters in `dss`
//! translate API responses into these types.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// The families of nodes a DSS flow contains. A flow alternates between
/// datasets and recipes: datasets are produced and consumed by recipes, so any
/// path through the graph visits the kinds in turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NodeKind {
    #[default]
    Unknown,
    Dataset,
    Recipe,
    ManagedFolder,
    SavedModel,
    StreamingEndpoint,
    ModelEvaluationStore,
}

impl NodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NodeKind::Dataset => "dataset",
            NodeKind::Recipe => "recipe",
            NodeKind::ManagedFolder => "managed_folder",
            NodeKind::SavedModel => "saved_model",
            NodeKind::StreamingEndpoint => "streaming_endpoint",
            NodeKind::ModelEvaluationStore => "model_evaluation_store",
            NodeKind::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for NodeKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How up to date an object is.
///
/// It is the one thing a flow view can say that a diagram cannot: which of
/// these tables actually holds what it claims to. Anything DSS reports that
/// this client does not recognise stays `Unknown` — an object left unmarked is
/// honest, an object marked wrongly is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BuildState {
    #[default]
    Unknown,
    /// Never built, or built and then emptied.
    Empty,
    /// Built, and nothing upstream has changed since.
    Built,
    /// Built, but something it depends on has moved on.
    OutOfDate,
    /// The last build did not finish.
    Failed,
}

impl BuildState {
    pub fn as_str(self) -> &'static str {
        match self {
            BuildState::Empty => "empty",
            BuildState::Built => "built",
            BuildState::OutOfDate => "out_of_date",
            BuildState::Failed => "failed",
            BuildState::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for BuildState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One vertex of the flow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// Unique within a project and stable across fetches, so it is safe to use
    /// as a selection anchor and as a cache key.
    pub id: String,
    pub name: String,
    pub kind: NodeKind,

    /// The specific flavour: for recipes the recipe type ("python",
    /// "sql_query", "sync"...), for datasets the connection type.
    pub sub_type: String,

    /// The DSS flow zone this node belongs to, empty for the default zone.
    pub zone: String,

    /// Set when the object lives in another project, which DSS reports as a
    /// PROJECTKEY.name reference. Such nodes are read-only from this project's
    /// point of view and drawn differently, so that a flow crossing a project
    /// boundary is obvious rather than surprising.
    pub foreign_project: String,

    /// How up to date the object is, and when it was last written, in
    /// milliseconds since the epoch — zero when it never was, or when the
    /// instance did not say.
    pub state: BuildState,
    pub last_built: i64,

    /// The inspector's lines about this object, read with the flow so that they
    /// are there the moment it is selected. `None` when the listing that
    /// carries them was not read — for an object of another project, say.
    pub details: Option<Vec<Detail>>,
}

impl Node {
    pub fn foreign(&self) -> bool {
        !self.foreign_project.is_empty()
    }
}

/// One line of what the inspector says about an object that the canvas cannot
/// show. Worked out here from the definition, so that the inspector prints
/// lines rather than taking a definition apart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    pub label: String,
    pub value: String,
    /// "prose" for a sentence, which the inspector sets in the text font rather
    /// than the one names are copied from. Empty otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

impl Detail {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Detail { label: label.into(), value: value.into(), kind: String::new() }
    }

    pub fn prose(label: impl Into<String>, value: impl Into<String>) -> Self {
        Detail { label: label.into(), value: value.into(), kind: "prose".into() }
    }
}

/// A DSS flow zone: a named grouping of objects that the project's authors
/// made themselves, with a colour they chose. It is the one piece of structure
/// in a flow that comes from people rather than from the dependency graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub id: String,
    pub name: String,
    /// "#rrggbb" as DSS stores it; empty when the zone has none.
    pub color: String,
    /// A zone DSS holds nothing in at all — just created, or emptied. Not the
    /// same as a zone with nothing in this graph: that one holds objects the
    /// graph does not show, and is dropped.
    pub empty: bool,
}

/// A directed dependency: the object produced by `from` is consumed by `to`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Edge {
    pub from: String,
    pub to: String,
}

impl Edge {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Edge { from: from.into(), to: to.into() }
    }
}

/// How DSS names the zone every object without one is in.
pub const DEFAULT_ZONE_ID: &str = "default";

/// A whole project flow.
///
/// Nodes are kept in a vector rather than a map so that iteration order is
/// deterministic: layout ties are broken by index, and the same flow must lay
/// out identically between runs. `index` gives O(1) lookup by ID.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub project_key: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// The project's flow zones, in the order DSS reports them. Empty when the
    /// project has none, or when they could not be read — they are decoration
    /// over a graph that is complete without them.
    pub zones: Vec<Zone>,
    index: HashMap<String, usize>,
}

impl Graph {
    /// Builds a graph and its lookup index, dropping edges that reference
    /// unknown nodes. DSS occasionally reports edges to objects outside the
    /// project; ignoring them keeps layout total rather than making every
    /// caller handle a partial graph.
    pub fn new(project_key: impl Into<String>, nodes: Vec<Node>, edges: Vec<Edge>) -> Graph {
        let index: HashMap<String, usize> =
            nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
        let edges = edges
            .into_iter()
            .filter(|e| index.contains_key(&e.from) && index.contains_key(&e.to))
            .collect();
        Graph { project_key: project_key.into(), nodes, edges, zones: Vec::new(), index }
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.index.get(id).map(|&i| &self.nodes[i])
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        let i = *self.index.get(id)?;
        Some(&mut self.nodes[i])
    }

    /// The position of a node in `nodes`.
    pub fn index(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn zone(&self, id: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    /// Records the project's zones and stamps each node with the zone it
    /// belongs to. `by_ref` maps a node ID to a zone ID; anything it does not
    /// mention keeps an empty zone, which is how DSS represents the default one.
    ///
    /// Zones that end up with no node in this graph are dropped: DSS reports a
    /// project's zones whole, including ones holding only objects the graph does
    /// not show. A zone that holds nothing at all is kept, marked empty: it is a
    /// place someone made to put work in, and hiding it gave no way to see it
    /// existed, let alone to move anything into it.
    pub fn attach_zones(&mut self, zones: Vec<Zone>, by_ref: &HashMap<String, String>) {
        let mut used: HashSet<String> = HashSet::with_capacity(zones.len());
        // DSS lists objects of the default zone in no zone's items, so they
        // would be drawn in an anonymous box while the default zone itself —
        // the one carrying the name and colour someone gave it — sat apart as
        // an empty one. When the instance declares it, unzoned objects are its.
        let default_declared = zones.iter().any(|z| z.id == DEFAULT_ZONE_ID);
        for node in &mut self.nodes {
            match by_ref.get(&node.id) {
                Some(zone_id) => {
                    node.zone = zone_id.clone();
                    used.insert(zone_id.clone());
                }
                None => {
                    if default_declared && node.foreign_project.is_empty() {
                        node.zone = DEFAULT_ZONE_ID.to_string();
                        used.insert(DEFAULT_ZONE_ID.to_string());
                    }
                }
            }
        }
        let held: HashSet<&String> = by_ref.values().collect();
        self.zones = zones
            .into_iter()
            .filter_map(|mut z| {
                if used.contains(&z.id) {
                    z.empty = false;
                    Some(z)
                } else if !held.contains(&z.id) {
                    z.empty = true;
                    Some(z)
                } else {
                    None
                }
            })
            .collect();
    }

    /// The graph reduced to the given objects: the edges between them, and the
    /// zones that still hold something.
    ///
    /// It is what showing a lineage on its own is built on. A lineage drawn in
    /// place answers where the path runs through the project; one laid out by
    /// itself answers what the path is, which on a real flow is unreadable
    /// otherwise. The second question needs its own layout, not a filter.
    pub fn subset(&self, keep: &HashSet<String>) -> Graph {
        let nodes: Vec<Node> = self.nodes.iter().filter(|n| keep.contains(&n.id)).cloned().collect();
        let used: HashSet<&str> = nodes.iter().map(|n| n.zone.as_str()).collect();
        let zones = self.zones.iter().filter(|z| used.contains(z.id.as_str())).cloned().collect();
        let mut sub = Graph::new(self.project_key.clone(), nodes, self.edges.clone());
        sub.zones = zones;
        sub
    }

    /// The adjacency list keyed by node index, using indices rather than IDs
    /// because the layout passes are index-driven and hot.
    pub fn successors(&self) -> Vec<Vec<usize>> {
        let mut adj = vec![Vec::new(); self.nodes.len()];
        for e in &self.edges {
            adj[self.index[&e.from]].push(self.index[&e.to]);
        }
        adj
    }

    /// The reverse adjacency list, keyed by node index.
    pub fn predecessors(&self) -> Vec<Vec<usize>> {
        let mut adj = vec![Vec::new(); self.nodes.len()];
        for e in &self.edges {
            adj[self.index[&e.to]].push(self.index[&e.from]);
        }
        adj
    }

    /// Rebuilds the index after `nodes` was changed in place.
    pub fn reindex(&mut self) {
        self.index = self.nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: NodeKind, zone: &str) -> Node {
        Node { id: id.into(), kind, zone: zone.into(), ..Default::default() }
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    // Subset has to keep the edges between what it kept, drop the ones reaching
    // outside, and forget the zones that no longer hold anything.
    #[test]
    fn subset_keeps_only_what_is_inside_it() {
        let mut g = Graph::new(
            "TEST",
            vec![
                node("a", NodeKind::Dataset, "z1"),
                node("mk", NodeKind::Recipe, "z1"),
                node("b", NodeKind::Dataset, "z1"),
                node("side", NodeKind::Dataset, "z2"),
            ],
            vec![Edge::new("a", "mk"), Edge::new("mk", "b"), Edge::new("b", "side")],
        );
        g.zones = vec![
            Zone { id: "z1".into(), name: "Un".into(), ..Default::default() },
            Zone { id: "z2".into(), name: "Deux".into(), ..Default::default() },
        ];
        let sub = g.subset(&set(&["a", "mk", "b"]));
        assert_eq!(sub.nodes.len(), 3);
        assert_eq!(sub.edges.len(), 2);
        assert!(sub.edges.iter().all(|e| e.from != "side" && e.to != "side"));
        assert_eq!(sub.zones.len(), 1);
        assert_eq!(sub.zones[0].id, "z1");
        // The graph it was cut out of is untouched.
        assert_eq!((g.nodes.len(), g.edges.len(), g.zones.len()), (4, 3, 2));
    }

    // A zone holding objects the graph does not show is dropped; a zone holding
    // nothing at all is kept and said to be empty.
    #[test]
    fn attach_zones_keeps_a_truly_empty_zone() {
        let mut g = Graph::new("P", vec![node("a", NodeKind::Dataset, "")], vec![]);
        let zones = ["here", "elsewhere", "new"]
            .iter()
            .map(|id| Zone { id: id.to_string(), ..Default::default() })
            .collect();
        let by_ref: HashMap<String, String> =
            [("a", "here"), ("ghost", "elsewhere")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        g.attach_zones(zones, &by_ref);
        let got: HashMap<&str, bool> = g.zones.iter().map(|z| (z.id.as_str(), z.empty)).collect();
        assert_eq!(got.get("here"), Some(&false));
        assert!(!got.contains_key("elsewhere"));
        assert_eq!(got.get("new"), Some(&true));
        assert_eq!(g.subset(&set(&["a"])).zones.len(), 1);
    }

    // The objects the default zone holds are listed in no zone, so they must
    // land in it or its name never reaches the box.
    #[test]
    fn attach_zones_puts_unzoned_objects_in_the_declared_default_zone() {
        let mut g =
            Graph::new("P", vec![node("a", NodeKind::Dataset, ""), node("b", NodeKind::Dataset, "")], vec![]);
        let zones = vec![
            Zone { id: "default".into(), name: "Socle".into(), color: "#4c8dff".into(), empty: false },
            Zone { id: "x".into(), name: "X".into(), ..Default::default() },
        ];
        let by_ref: HashMap<String, String> = [("b".to_string(), "x".to_string())].into_iter().collect();
        g.attach_zones(zones, &by_ref);
        assert_eq!(g.node("a").unwrap().zone, "default");
        assert!(g.zones.iter().all(|z| !(z.id == "default" && z.empty)));
    }
}
