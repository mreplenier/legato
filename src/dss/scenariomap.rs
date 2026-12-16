//! The scenarios of a project, as a graph of what sets off what.
//!
//! On the instance measured, 95 % of scenarios have no trigger of their own:
//! they are subroutines another scenario runs. So "when does this run" is
//! answered by whoever runs it, or by the dataset whose change sets it off, and
//! by whoever builds that dataset. Two kinds of link, both declared in the
//! settings: a `run_scenario` step (A runs B), and a dataset-change trigger (B
//! watches X, A builds X: drawn A → X → B). What the reading cannot see — a
//! Python step running any scenario it likes — is not drawn, and the scenarios
//! where it is possible carry their own mark.

use crate::i18n::tr;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::scenarios::ScenarioView;
use crate::layout::{self, Options, Point};
use crate::model::{Edge, Graph, Node, NodeKind};

fn is_false(b: &bool) -> bool {
    !*b
}

/// The project's scenarios and the links between them, laid out.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ScenarioMap {
    pub nodes: Vec<MapNode>,
    pub links: Vec<MapLink>,
    pub width: f64,
    pub height: f64,
    /// Each scenario's own links, for the inspector.
    pub deps: BTreeMap<String, ScenarioDeps>,
    /// The scenarios linked to nothing: named rather than drawn.
    pub alone: Vec<String>,
}

/// One box of the map.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MapNode {
    /// "s:" plus a scenario id, "d:" plus a flow ref, "x:" for a missing one.
    pub id: String,
    /// "scenario", "dataset" or "missing".
    pub kind: String,
    pub r#ref: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_false")]
    pub active: bool,
    /// What sets it off, in a few words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub when: String,
    #[serde(skip_serializing_if = "is_false")]
    pub partial: bool,
    /// Every node this one depends on and every node depending on it,
    /// transitively: what a click lights.
    pub up: Vec<String>,
    pub down: Vec<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// One arrow of the map.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MapLink {
    pub from: String,
    pub to: String,
    /// "runs", "builds" or "watches".
    pub kind: String,
    /// Declared and not firing: the step disabled, the trigger off, or the
    /// scenario at its start inactive.
    #[serde(skip_serializing_if = "is_false")]
    pub off: bool,
    pub points: Vec<Point>,
}

/// One scenario's links, in both directions.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioDeps {
    pub calls: Vec<Dep>,
    pub called_by: Vec<Dep>,
    pub triggered_by: Vec<Dep>,
    pub triggers: Vec<Dep>,
    /// Datasets its triggers watch that no scenario builds.
    pub sources: Vec<String>,
    /// Scenarios a step runs that are not in this project's listing.
    pub missing: Vec<String>,
    /// A step whose effect could not be read.
    pub partial: bool,
}

/// One link seen from one end.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Dep {
    pub scenario: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub via: String,
    #[serde(skip_serializing_if = "is_false")]
    pub off: bool,
}

fn append_once(list: &mut Vec<String>, s: &str) {
    if !list.iter().any(|x| x == s) {
        list.push(s.into());
    }
}

fn append_dep(list: &mut Vec<Dep>, d: Dep) {
    if !list.iter().any(|x| x.scenario == d.scenario && x.via == d.via) {
        list.push(d);
    }
}

/// The links between scenarios read and laid out. Pure, over the readings the
/// listing already made.
pub fn map_scenarios(views: &[ScenarioView], opts: &Options) -> ScenarioMap {
    let by_id: HashMap<&str, &ScenarioView> = views.iter().map(|v| (v.id.as_str(), v)).collect();
    let name_of = |id: &str| by_id.get(id).filter(|v| !v.name.is_empty()).map(|v| v.name.clone()).unwrap_or_else(|| id.into());
    let mut out = ScenarioMap::default();
    let mut builders: HashMap<&str, Vec<&str>> = HashMap::new();
    for v in views {
        out.deps.entry(v.id.clone()).or_default().partial = v.partial;
        for r in &v.builds {
            builders.entry(r).or_default().push(&v.id);
        }
    }
    let mut edges: Vec<(String, String, &str, bool)> = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |edges: &mut Vec<(String, String, &str, bool)>, from: String, to: String, kind: &'static str, off: bool| {
        if seen.insert((from.clone(), to.clone(), kind)) {
            edges.push((from, to, kind, off));
        }
    };
    let mut missing = BTreeSet::new();
    for v in views {
        for st in &v.steps {
            for target in &st.scenarios {
                let off = !st.enabled || !v.active;
                if !by_id.contains_key(target.as_str()) {
                    missing.insert(target.clone());
                    append_once(&mut out.deps.entry(v.id.clone()).or_default().missing, target);
                    add(&mut edges, format!("s:{}", v.id), format!("x:{target}"), "runs", off);
                    continue;
                }
                append_dep(&mut out.deps.entry(v.id.clone()).or_default().calls, Dep { scenario: target.clone(), name: name_of(target), via: String::new(), off });
                append_dep(&mut out.deps.entry(target.clone()).or_default().called_by, Dep { scenario: v.id.clone(), name: name_of(&v.id), via: String::new(), off });
                add(&mut edges, format!("s:{}", v.id), format!("s:{target}"), "runs", off);
            }
        }
        for t in &v.triggers {
            for r in &t.datasets {
                let off = !t.active || !v.active;
                let bs = builders.get(r.as_str()).cloned().unwrap_or_default();
                if bs.is_empty() {
                    append_once(&mut out.deps.entry(v.id.clone()).or_default().sources, r);
                }
                add(&mut edges, format!("d:{r}"), format!("s:{}", v.id), "watches", off);
                for b in bs {
                    // A scenario building what it watches is not worth an arrow
                    // back to itself.
                    if b == v.id {
                        continue;
                    }
                    let src_active = by_id[b].active;
                    let o = off || !src_active;
                    append_dep(&mut out.deps.entry(v.id.clone()).or_default().triggered_by, Dep { scenario: b.into(), name: name_of(b), via: r.clone(), off: o });
                    append_dep(&mut out.deps.entry(b.into()).or_default().triggers, Dep { scenario: v.id.clone(), name: name_of(&v.id), via: r.clone(), off: o });
                    add(&mut edges, format!("s:{b}"), format!("d:{r}"), "builds", !src_active);
                }
            }
        }
    }
    // The graph the layout reads: only what is linked.
    let linked: HashSet<&str> = edges.iter().flat_map(|e| [e.0.as_str(), e.1.as_str()]).collect();
    let mut g_nodes = Vec::new();
    let mut nodes_at: HashMap<String, usize> = HashMap::new();
    let mut add_node = |out: &mut ScenarioMap, n: MapNode, kind: NodeKind| {
        if !linked.contains(n.id.as_str()) || nodes_at.contains_key(&n.id) {
            return;
        }
        nodes_at.insert(n.id.clone(), out.nodes.len());
        g_nodes.push(Node { id: n.id.clone(), name: n.label.clone(), kind, ..Default::default() });
        out.nodes.push(n);
    };
    let mut sorted: Vec<&ScenarioView> = views.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    for v in sorted {
        let id = format!("s:{}", v.id);
        if !linked.contains(id.as_str()) {
            out.alone.push(v.id.clone());
            continue;
        }
        let when = when_words(v, out.deps.get(&v.id));
        add_node(
            &mut out,
            MapNode { id, kind: "scenario".into(), r#ref: v.id.clone(), label: name_of(&v.id), active: v.active, when, partial: v.partial, ..Default::default() },
            NodeKind::Unknown,
        );
    }
    let mut refs: Vec<String> =
        edges.iter().flat_map(|e| [&e.0, &e.1]).filter_map(|id| id.strip_prefix("d:").filter(|_| id.len() > 2)).map(String::from).collect();
    refs.sort();
    for r in refs {
        add_node(&mut out, MapNode { id: format!("d:{r}"), kind: "dataset".into(), r#ref: r.clone(), label: r, ..Default::default() }, NodeKind::Dataset);
    }
    for id in missing {
        add_node(&mut out, MapNode { id: format!("x:{id}"), kind: "missing".into(), r#ref: id.clone(), label: id, ..Default::default() }, NodeKind::Unknown);
    }
    let g = Graph::new("", g_nodes, edges.iter().map(|e| Edge::new(&e.0, &e.1)).collect());
    // Up and down, walked once per node over the edges the picture draws.
    let (mut succ, mut pred): (HashMap<&str, Vec<&str>>, HashMap<&str, Vec<&str>>) = Default::default();
    for e in &edges {
        succ.entry(&e.0).or_default().push(&e.1);
        pred.entry(&e.1).or_default().push(&e.0);
    }
    for n in &mut out.nodes {
        n.up = reach(&n.id, &pred);
        n.down = reach(&n.id, &succ);
    }
    let res = layout::compute(&g, opts);
    for ln in &res.nodes {
        if let Some(&i) = nodes_at.get(&ln.id) {
            let n = &mut out.nodes[i];
            (n.x, n.y, n.w, n.h) = (ln.x, ln.y, ln.w, ln.h);
        }
    }
    let info: HashMap<(&str, &str), (&str, bool)> = edges.iter().map(|e| ((e.0.as_str(), e.1.as_str()), (e.2, e.3))).collect();
    for le in &res.edges {
        let (kind, off) = info.get(&(le.from.as_str(), le.to.as_str())).copied().unwrap_or(("", false));
        let mut pts = le.points.clone();
        if le.reversed {
            // The layout drew a back edge the other way round; the arrow still
            // points where the link does.
            pts.reverse();
        }
        out.links.push(MapLink { from: le.from.clone(), to: le.to.clone(), kind: kind.into(), off, points: pts });
    }
    (out.width, out.height) = (res.width, res.height);
    out
}

/// The line under a scenario's name: its first active trigger, or who runs it.
fn when_words(v: &ScenarioView, d: Option<&ScenarioDeps>) -> String {
    let mut out = v.triggers.iter().find(|t| t.active && !t.summary.is_empty()).map(|t| t.summary.clone()).unwrap_or_default();
    if out.is_empty() {
        if let Some(first) = d.and_then(|d| d.called_by.first()) {
            out = format!("{} {}", tr("run by", "lancé par"), first.name);
            let n = d.unwrap().called_by.len() - 1;
            if n > 0 {
                let s = if n > 1 { "s" } else { "" };
                out += &tr(format!(" and {n} other{s}"), format!(" et {n} autre{s}"));
            }
        }
    }
    if out.is_empty() {
        out = tr("no trigger", "sans déclencheur").into();
    }
    if !v.active {
        out = format!("{} · {out}", tr("inactive", "inactif"));
    }
    out
}

fn reach(from: &str, next: &HashMap<&str, Vec<&str>>) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::from([from]);
    let mut queue = std::collections::VecDeque::from([from]);
    let mut out = Vec::new();
    while let Some(cur) = queue.pop_front() {
        for &n in next.get(cur).map(Vec::as_slice).unwrap_or(&[]) {
            if seen.insert(n) {
                out.push(n.to_string());
                queue.push_back(n);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests;
