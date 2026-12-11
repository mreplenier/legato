//! WAVE (flow.js): a lineage draws itself, once, in waves outwards from
//! what was asked about, and then holds still. Every lit route is some hops
//! from the origins — downstream along the edges, upstream against them —
//! and starts drawing HOP_MS after the routes one hop nearer, over DRAW_MS,
//! from the end nearer the origins. A crossing between zones is two pieces,
//! the link between the boxes and the proxy's edge, in the order the data
//! takes them; on the map only the crossings count, a slower hop each. A
//! lineage that would outlast MAX_MS steps faster.
//!
//! Three things draw themselves so: the lineage asked for (`_setOrigins`),
//! and what the card or the zone under the pointer previews
//! (`setNodePreview`, `setZonePreview`), afresh each time the pointer comes
//! onto another one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::Pos2;

use super::kit::{bezier, still};
use crate::ui::flow::FlowResponse;

/// WAVE, in seconds and hops.
const HOP: f64 = 0.16;
const MAP_HOP: f64 = 0.22;
const DRAW: f64 = 0.4;
const MAX: f64 = 2.6;
const LEAD: u32 = 1;
const GAP: u32 = 2;
/// AMBIENT_MS: the margin of frames around a route's start and end.
const AMBIENT: f64 = 1.0 / 64.0;

/// When a lit route starts drawing, in seconds from the plan's start, and
/// whether it is drawn from its target end; `link` and `proxy` are the two
/// pieces of a crossing.
struct Start {
    at: f64,
    link: f64,
    proxy: f64,
    rev: bool,
}

/// `_planWave`.
pub struct Plan {
    t0: f64,
    edges: HashMap<(String, String), Start>,
    zones: HashMap<(String, String), (f64, bool)>,
    end: f64,
}

impl Plan {
    /// `_planWave`: two walks of `set`, down along its edges and up against
    /// them, counting hops from `wanted`. `map` counts only the crossings.
    /// `host` is the zone of the proxy the wave leaves from, when it leaves
    /// from one rather than its object: a crossing between the origin and
    /// that zone is then only the proxy's edge, which starts at once like the
    /// edges of any other card.
    pub fn new(f: &FlowResponse, set: &HashSet<String>, wanted: &[String], map: bool, t0: f64, host: Option<&str>) -> Plan {
        // Under reduced motion the lineage is drawn whole at once, as the
        // page's wave starting at -Infinity.
        let t0 = if still() { f64::NEG_INFINITY } else { t0 };
        let origins: HashSet<&str> = wanted.iter().map(|s| s.as_str()).filter(|id| set.contains(*id)).collect();
        let zone: HashMap<&str, &str> = f.nodes.iter().map(|n| (n.id.as_str(), n.zone.as_str())).collect();
        let weight = |e: &crate::layout::Edge| {
            if !e.cross {
                return if map { 0 } else { 1 };
            }
            let far = if origins.contains(e.from.as_str()) { Some(&e.to) } else if origins.contains(e.to.as_str()) { Some(&e.from) } else { None };
            if host.is_some() && far.map(|far| zone.get(far.as_str()).copied().unwrap_or("")) == host {
                return 1;
            }
            if map { 1 } else { LEAD + GAP + 1 }
        };
        let lit: Vec<_> = f.edges.iter().filter(|e| set.contains(&e.from) && set.contains(&e.to)).collect();
        let mut down: HashMap<&str, Vec<(&str, u32)>> = HashMap::new();
        let mut up: HashMap<&str, Vec<(&str, u32)>> = HashMap::new();
        for e in &lit {
            down.entry(&e.from).or_default().push((&e.to, weight(e)));
            up.entry(&e.to).or_default().push((&e.from, weight(e)));
        }
        let (below, above) = (distances(&down, &origins), distances(&up, &origins));
        let kind: HashMap<&str, &str> = f.nodes.iter().map(|n| (n.id.as_str(), n.kind.as_str())).collect();
        let mut hops = vec![];
        let mut last = 0;
        for e in &lit {
            let (from, to) = (e.from.as_str(), e.to.as_str());
            let (n, rev) = if origins.contains(from) && origins.contains(to) {
                (0, false)
            } else if above.contains_key(to) && above.contains_key(from) && !origins.contains(from) {
                (above[to], true)
            } else if below.contains_key(from) && below.contains_key(to) && !origins.contains(to) {
                (below[from], false)
            } else {
                // From something upstream of the origins to something
                // downstream: drawn once both ends are.
                let reach = |id: &str| above.get(id).or(below.get(id)).copied().unwrap_or(0);
                (reach(from).max(reach(to)), false)
            };
            // The link waits for the inner edge before it: LEAD hops when it
            // opens the crossing, GAP after the piece before it otherwise.
            let writes = kind.get(from) == Some(&"recipe");
            let cross = weight(e) > 1;
            let opens = n + if cross && writes == rev { LEAD } else { 0 };
            let closes = opens + if cross { GAP } else { 0 };
            let (first, next) = if rev { (closes, opens) } else { (opens, closes) };
            let (link, proxy) = if writes { (next, first) } else { (first, next) };
            hops.push((e, n, rev, link, proxy));
            last = last.max(closes);
        }
        let hop = (if map { MAP_HOP } else { HOP }).min((MAX - DRAW) / last.max(1) as f64);
        let mut edges = HashMap::new();
        let mut zones: HashMap<(String, String), (f64, bool)> = HashMap::new();
        for (e, n, rev, link, proxy) in hops {
            let s = Start { at: n as f64 * hop, link: link as f64 * hop, proxy: proxy as f64 * hop, rev };
            if e.cross {
                let pair = (zone.get(e.from.as_str()).unwrap_or(&"").to_string(), zone.get(e.to.as_str()).unwrap_or(&"").to_string());
                let z = zones.entry(pair).or_insert((s.link, rev));
                if s.link < z.0 {
                    *z = (s.link, rev);
                }
            }
            edges.insert((e.from.clone(), e.to.clone()), s);
        }
        Plan { t0, edges, zones, end: t0 + last as f64 * hop + DRAW }
    }

    /// `_waveAt` for an edge (its proxy's piece when `proxy`): how far it has
    /// drawn itself, 0 to 1, and whether from its target end.
    pub fn edge(&self, from: &str, to: &str, proxy: bool, now: f64) -> (f32, bool) {
        match self.edges.get(&(from.to_string(), to.to_string())) {
            Some(s) => (self.at(if proxy { s.proxy } else { s.at }, now), s.rev),
            None => (1.0, false),
        }
    }

    /// The same for the link between two zones.
    pub fn link(&self, from: &str, to: &str, now: f64) -> (f32, bool) {
        match self.zones.get(&(from.to_string(), to.to_string())) {
            Some(&(at, rev)) => (self.at(at, now), rev),
            None => (1.0, false),
        }
    }

    fn at(&self, at: f64, now: f64) -> f32 {
        bezier(0.3, 0.7, 0.3, 1.0, ((now - self.t0 - at) / DRAW).clamp(0.0, 1.0) as f32)
    }

    /// `_waving`: still drawing, with a few frames' margin.
    pub fn live(&self, now: f64) -> bool {
        now < self.end + 4.0 * AMBIENT
    }
}

/// What the pointer previews: a card, a proxy, or a zone on the map, by index.
#[derive(Clone, Copy, PartialEq)]
pub enum Preview {
    Card(usize),
    Proxy(usize),
    Zone(usize),
}

/// What draws itself now, and since when.
#[derive(Default)]
pub struct Waves {
    /// The lineage asked for: its signature, the flow it was planned on.
    lineage: Option<(String, usize, Plan)>,
    /// The preview, what it lights and its signature.
    preview: Option<(Preview, HashSet<String>, String, Plan)>,
}

impl Waves {
    /// `_setOrigins` and `_wavePlan`: the plan to draw `lit` with, when it
    /// was asked about `origins`; else the one of what `preview` lights, and
    /// that set. `map` is where the lineage starts: the map or the flow.
    /// `stand` is the proxy the selection was made on, by index: its wave
    /// leaves from there, and the same object asked about from another of
    /// its cards starts afresh.
    pub fn update(&mut self, f: &Arc<FlowResponse>, lit: Option<&HashSet<String>>, origins: &[String], keep_map: bool, stand: Option<usize>, preview: Option<Preview>, map: bool, now: f64) -> (Option<&Plan>, Option<&HashSet<String>>) {
        let flow = Arc::as_ptr(f) as usize;
        if let Some(set) = lit {
            if origins.is_empty() {
                self.lineage = None;
                return (None, None);
            }
            let stand = stand.map(|k| &f.proxies[k]);
            let sig = format!("{}|{}", signature(origins, set.len(), keep_map), stand.map_or("", |x| &x.id));
            match &self.lineage {
                Some((s, at, _)) if *s == sig && *at == flow => {}
                // The same lineage handed back by a reload is drawn whole;
                // clicking the zone being previewed carries its wave on.
                old => {
                    let t0 = match (old, &self.preview) {
                        (Some((s, ..)), _) if *s == sig => f64::NEG_INFINITY,
                        (_, Some((_, _, s, p))) if *s == sig => p.t0,
                        _ => now,
                    };
                    let host = stand.filter(|x| origins.len() == 1 && origins[0] == x.of).map(|x| x.zone.as_str());
                    self.lineage = Some((sig, flow, Plan::new(f, set, origins, map, t0, host)));
                }
            }
            self.preview = None;
            return (self.lineage.as_ref().map(|l| &l.2), None);
        }
        self.lineage = None;
        let Some(asked) = preview else {
            self.preview = None;
            return (None, None);
        };
        if self.preview.as_ref().is_none_or(|p| p.0 != asked) {
            let (ids, from, sig, host) = match asked {
                // `previewNodeLineage`: as far as its zone and the shortcuts
                // on its border.
                Preview::Card(i) => {
                    let n = &f.nodes[i];
                    (walk(f, &n.id, Some(&n.zone)), vec![n.id.clone()], String::new(), None)
                }
                // A proxy is walked in the zone it is drawn in, not its
                // object's: that is the zone the pointer is in, and a source
                // alone in a zone of sources has nothing else to show.
                Preview::Proxy(k) => {
                    let x = &f.proxies[k];
                    (walk(f, &x.of, Some(&x.zone)), vec![x.of.clone()], String::new(), Some(x.zone.as_str()))
                }
                Preview::Zone(i) => {
                    let from: Vec<String> = super::zone::members(f, &f.zones[i].id).map(|n| n.id.clone()).collect();
                    let ids: HashSet<String> = from.iter().flat_map(|id| walk(f, id, None)).collect();
                    let sig = signature(&from, ids.len(), true);
                    (ids, from, sig, None)
                }
            };
            let plan = Plan::new(f, &ids, &from, matches!(asked, Preview::Zone(_)), now, host);
            self.preview = Some((asked, ids, sig, plan));
        }
        match &self.preview {
            // A card alone lights nothing; a zone holding nothing neither.
            Some((Preview::Card(_) | Preview::Proxy(_), ids, ..)) if ids.len() < 2 => (None, None),
            Some((_, ids, _, plan)) if !ids.is_empty() => (Some(plan), Some(ids)),
            _ => (None, None),
        }
    }
}

/// Hops from `origins` along `adj`. The weights are 0, 1 and 4: a bucket
/// per distance, a 0 putting the next one back in the bucket being emptied.
fn distances<'a>(adj: &HashMap<&'a str, Vec<(&'a str, u32)>>, origins: &HashSet<&'a str>) -> HashMap<&'a str, u32> {
    let mut dist: HashMap<&str, u32> = origins.iter().map(|&id| (id, 0)).collect();
    let mut buckets: Vec<Vec<&str>> = vec![origins.iter().copied().collect()];
    let mut d = 0;
    while d < buckets.len() {
        while let Some(id) = buckets[d].pop() {
            if dist[id] < d as u32 {
                continue;
            }
            for &(next, w) in adj.get(id).into_iter().flatten() {
                let nd = d as u32 + w;
                if dist.get(next).is_some_and(|&x| x <= nd) {
                    continue;
                }
                dist.insert(next, nd);
                if buckets.len() <= nd as usize {
                    buckets.resize(nd as usize + 1, vec![]);
                }
                buckets[nd as usize].push(next);
            }
        }
        d += 1;
    }
    dist
}

fn signature(origins: &[String], size: usize, keep_map: bool) -> String {
    let mut o = origins.to_vec();
    o.sort();
    format!("{}|{size}|{keep_map}", o.join("\0"))
}

/// `walkLineage`: every object upstream and downstream of `start`, itself
/// included. With `within`, a zone, the walk does not step out of it, but
/// still names the tables of other zones read or written there.
pub fn walk(f: &FlowResponse, start: &str, within: Option<&str>) -> HashSet<String> {
    let mut up: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut down: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &f.edges {
        down.entry(&e.from).or_default().push(&e.to);
        up.entry(&e.to).or_default().push(&e.from);
    }
    let node: HashMap<&str, &crate::ui::flow::FlowNode> = f.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut seen: HashSet<String> = HashSet::from([start.to_string()]);
    for adj in [&up, &down] {
        let mut queue = vec![start];
        while let Some(at) = queue.pop() {
            for &next in adj.get(at).into_iter().flatten() {
                if seen.contains(next) {
                    continue;
                }
                if let Some(zone) = within {
                    let far = node.get(next);
                    if far.map_or("", |n| n.zone.as_str()) != zone {
                        if far.is_some_and(|n| n.kind != "recipe") {
                            seen.insert(next.to_string());
                        }
                        continue;
                    }
                }
                seen.insert(next.to_string());
                queue.push(next);
            }
        }
    }
    seen
}

/// `traceRouteRange`: the part `p` of a route of cubic pieces, from its
/// start or, `rev`, back from its end, as a polyline in screen pixels.
pub fn part(segs: &[[Pos2; 4]], p: f32, rev: bool) -> Vec<Pos2> {
    let mut pts = vec![segs[0][0]];
    for &[a, c1, c2, b] in segs {
        let straight = a == c1 && b == c2;
        let n = if straight { 1 } else { ((a.distance(c1) + c1.distance(c2) + c2.distance(b)) / 2.0).ceil().max(1.0) as usize };
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let u = 1.0 - t;
            pts.push((a.to_vec2() * (u * u * u) + c1.to_vec2() * (3.0 * u * u * t) + c2.to_vec2() * (3.0 * u * t * t) + b.to_vec2() * (t * t * t)).to_pos2());
        }
    }
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let (from, to) = if rev { (total * (1.0 - p), total) } else { (0.0, total * p) };
    let mut out = vec![];
    let mut d = 0.0;
    for w in pts.windows(2) {
        let len = w[0].distance(w[1]);
        let (a, b) = (d, d + len);
        d = b;
        if b < from || a > to || len == 0.0 {
            continue;
        }
        let at = |x: f32| w[0] + (w[1] - w[0]) * ((x - a) / len).clamp(0.0, 1.0);
        if out.is_empty() {
            out.push(at(from));
        }
        out.push(at(to.min(b)));
    }
    out
}
