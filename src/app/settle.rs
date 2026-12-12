//! A flow that replaces another of the same project
//! — isolated, given back whole, read again — settles from the one on screen
//! instead of replacing it. Each card present on both sides travels from its
//! old place to its new one, the links follow their ends, the zone boxes
//! stretch, what leaves fades out in the first half and what arrives fades in
//! in the second, and the camera travels with the cards.
//!
//! The frame painted is a flow of its own, the new layout followed by what
//! leaves, rewritten in place on each frame: hit testing, framing and every
//! caller only ever see the new layout.

use std::collections::{HashMap, HashSet};

use eframe::egui;

use super::View;
use super::canvas::{self, Labels};
use super::kit::ease_in_out;
use super::theme::Palette;
use crate::layout::{Edge, Point};
use crate::ui::flow::FlowResponse;

/// MOTION.LAYOUT_MS.
const LAYOUT_S: f64 = 0.56;

/// How much of each card, proxy and zone of a frame shows, by index.
#[derive(Default)]
pub struct Fades {
    pub nodes: Vec<f32>,
    pub proxies: Vec<f32>,
    pub zones: Vec<f32>,
}

/// How a thing comes and goes: rising from the opacity it had (0 for what
/// arrives, 1 for what was all there), or leaving from it.
#[derive(Clone, Copy)]
enum Fade {
    Rise(f32),
    Leave(f32),
}

/// When a link shows: links switch rather than fade, those of what leaves
/// until the middle, those of what arrives after it.
#[derive(PartialEq)]
enum Show {
    Always,
    Before,
    After,
}

/// A link's points from one side to the other, both stretched to as many
/// points, and the final ones.
struct Path {
    from: Vec<Point>,
    to: Vec<Point>,
    last: Vec<Point>,
    show: Show,
}

pub struct Settle {
    since: f64,
    /// The frame: what is painted while the layout settles.
    pub flow: FlowResponse,
    pub labels: (Vec<Labels>, Vec<Labels>),
    pub fades: Fades,
    /// The camera it starts from; the one it ends on is the window's.
    cam: View,
    /// The frame's cards, proxies and zones: from, to, and how they fade.
    nodes: Vec<([f64; 4], [f64; 4], Fade)>,
    proxies: Vec<([f64; 4], [f64; 4], Fade)>,
    zones: Vec<([f64; 4], [f64; 4], Fade)>,
    edges: Vec<Path>,
    /// Each proxy's own links, by proxy.
    proxy_edges: Vec<Vec<Path>>,
    links: Vec<Path>,
}

/// Each of `after` with its index in `before`, then the indices of what in
/// `before` is not in `after`.
fn pair<T>(before: &[T], after: &[T], key: impl Fn(&T) -> &str) -> (Vec<Option<usize>>, Vec<usize>) {
    let old: HashMap<&str, usize> = before.iter().enumerate().map(|(i, x)| (key(x), i)).collect();
    let new: HashSet<&str> = after.iter().map(&key).collect();
    let kept = after.iter().map(|x| old.get(key(x)).copied()).collect();
    let gone = before.iter().enumerate().filter(|(_, x)| !new.contains(key(x))).map(|(i, _)| i).collect();
    (kept, gone)
}

/// `stretch`: `m` points along `pts`, repeating some.
fn stretch(pts: &[Point], m: usize) -> Vec<Point> {
    if pts.len() == m {
        return pts.to_vec();
    }
    (0..m).map(|i| pts[((i * (pts.len() - 1)) as f64 / (m - 1) as f64).round() as usize]).collect()
}

/// The links of `after` matched to those of `before` by their ends, then
/// those that leave when `gone` keeps them.
fn paths<T>(before: &[T], after: &[T], key: impl Fn(&T) -> String, pts: impl Fn(&T) -> &Vec<Point>, gone: bool) -> (Vec<Path>, Vec<usize>) {
    let old: HashMap<String, usize> = before.iter().enumerate().map(|(i, x)| (key(x), i)).collect();
    let new: HashSet<String> = after.iter().map(&key).collect();
    let mut out = vec![];
    for x in after {
        let last = pts(x).clone();
        match old.get(&key(x)).map(|&i| pts(&before[i])).filter(|from| from.len() >= 2 && last.len() >= 2) {
            Some(from) => {
                let m = from.len().max(last.len());
                out.push(Path { from: stretch(from, m), to: stretch(&last, m), last, show: Show::Always });
            }
            None => out.push(Path { from: last.clone(), to: last.clone(), last, show: Show::After }),
        }
    }
    let leaving: Vec<usize> = if gone { (0..before.len()).filter(|&i| !new.contains(&key(&before[i]))).collect() } else { vec![] };
    for &i in &leaving {
        let last = pts(&before[i]).clone();
        out.push(Path { from: last.clone(), to: last.clone(), last, show: Show::Before });
    }
    (out, leaving)
}

fn edge_key(e: &Edge) -> String {
    format!("{}\0{}", e.from, e.to)
}

impl Settle {
    /// From `before` as it is on screen — `fades` when it is itself a frame
    /// — under `cam`, to `after`. None when nothing would move.
    #[allow(clippy::too_many_arguments)]
    pub fn new(ctx: &egui::Context, p: &Palette, before: &FlowResponse, fades: Option<&Fades>, cam: View, after: &FlowResponse, now: f64, marks: bool) -> Option<Settle> {
        let had = |v: Option<&Vec<f32>>, i: usize| v.and_then(|v| v.get(i)).copied().unwrap_or(1.0);
        let mut flow = after.clone();
        let mut still = true;
        let mut moves = |kept: &[Option<usize>], gone: &[usize], old: &dyn Fn(usize) -> [f64; 4], new: &dyn Fn(usize) -> [f64; 4], fade: Option<&Vec<f32>>| {
            let mut out = vec![];
            for (i, k) in kept.iter().enumerate() {
                let to = new(i);
                let (from, f) = k.map_or((to, 0.0), |k| (old(k), had(fade, k)));
                still &= from == to && f == 1.0;
                out.push((from, to, Fade::Rise(f)));
            }
            for &k in gone {
                still = false;
                out.push((old(k), old(k), Fade::Leave(had(fade, k))));
            }
            out
        };

        let (kept, gone) = pair(&before.nodes, &after.nodes, |n| &n.id);
        let nodes = moves(&kept, &gone, &|i| rect(&before.nodes[i]), &|i| rect(&after.nodes[i]), fades.map(|f| &f.nodes));
        flow.nodes.extend(gone.iter().map(|&i| before.nodes[i].clone()));

        let (kept_p, gone_p) = pair(&before.proxies, &after.proxies, |x| &x.id);
        let proxies = moves(&kept_p, &gone_p, &|i| rect_p(&before.proxies[i]), &|i| rect_p(&after.proxies[i]), fades.map(|f| &f.proxies));
        flow.proxies.extend(gone_p.iter().map(|&i| before.proxies[i].clone()));

        let (kept_z, gone_z) = pair(&before.zones, &after.zones, |z| &z.id);
        let zones = moves(&kept_z, &gone_z, &|i| rect_z(&before.zones[i]), &|i| rect_z(&after.zones[i]), fades.map(|f| &f.zones));
        flow.zones.extend(gone_z.iter().map(|&i| before.zones[i].clone()));

        let (edges, gone_e) = paths(&before.edges, &after.edges, edge_key, |e| &e.points, true);
        flow.edges.extend(gone_e.iter().map(|&i| before.edges[i].clone()));
        // A proxy's links are matched within the proxy, and leave with it.
        let mut proxy_edges = vec![];
        for (i, k) in kept_p.iter().enumerate() {
            let old = k.map_or(&[][..], |k| &before.proxies[k].edges[..]);
            let (out, gone) = paths(old, &after.proxies[i].edges, edge_key, |e| &e.points, true);
            flow.proxies[i].edges.extend(gone.iter().map(|&g| old[g].clone()));
            proxy_edges.push(out);
        }
        for &k in &gone_p {
            let own = &before.proxies[k].edges;
            proxy_edges.push(own.iter().map(|e| Path { from: e.points.clone(), to: e.points.clone(), last: e.points.clone(), show: Show::Before }).collect());
        }
        let (links, _) = paths(&before.zone_links, &after.zone_links, |l| format!("{}\0{}", l.from, l.to), |l| &l.points, false);
        let moved = |v: &[Path]| v.iter().any(|x| x.show != Show::Always || x.from != x.to);
        if still && !moved(&edges) && !moved(&links) && !proxy_edges.iter().any(|v| moved(v)) {
            return None;
        }
        let labels = canvas::labels(ctx, &flow, p, marks);
        Some(Settle { since: now, flow, labels, fades: Fades::default(), cam, nodes, proxies, zones, edges, proxy_edges, links })
    }

    /// Writes where the layout has got to, towards `to`, and
    /// the camera on the way there; None once it has arrived.
    pub fn step(&mut self, now: f64, to: View) -> Option<View> {
        let t = ((now - self.since) / LAYOUT_S) as f32;
        if t >= 1.0 {
            return None;
        }
        let e = ease_in_out(t.max(0.0));
        let lerp = |a: f64, b: f64| a + (b - a) * e as f64;
        let (out, inn) = ((1.0 - t * 2.0).clamp(0.0, 1.0), (t * 2.0 - 1.0).clamp(0.0, 1.0));
        let fade = |f: Fade| match f {
            Fade::Rise(f) => f + (1.0 - f) * inn,
            Fade::Leave(f) => f * out,
        };
        let at = |a: [f64; 4], b: [f64; 4]| [lerp(a[0], b[0]), lerp(a[1], b[1]), lerp(a[2], b[2]), lerp(a[3], b[3])];
        self.fades.nodes.clear();
        for (n, &(a, b, f)) in self.flow.nodes.iter_mut().zip(&self.nodes) {
            [n.x, n.y, _, _] = at(a, b);
            self.fades.nodes.push(fade(f));
        }
        self.fades.proxies.clear();
        for (x, &(a, b, f)) in self.flow.proxies.iter_mut().zip(&self.proxies) {
            [x.x, x.y, _, _] = at(a, b);
            self.fades.proxies.push(fade(f));
        }
        self.fades.zones.clear();
        for (z, &(a, b, f)) in self.flow.zones.iter_mut().zip(&self.zones) {
            [z.x, z.y, z.w, z.h] = at(a, b);
            self.fades.zones.push(fade(f));
        }
        let half = t < 0.5;
        let write = |pts: &mut Vec<Point>, p: &Path| {
            pts.clear();
            match p.show {
                Show::Always => pts.extend(p.from.iter().zip(&p.to).map(|(a, b)| Point { x: lerp(a.x, b.x), y: lerp(a.y, b.y) })),
                Show::Before if half => pts.extend_from_slice(&p.last),
                Show::After if !half => pts.extend_from_slice(&p.last),
                _ => {}
            }
        };
        for (edge, p) in self.flow.edges.iter_mut().zip(&self.edges) {
            write(&mut edge.points, p);
        }
        for (x, own) in self.flow.proxies.iter_mut().zip(&self.proxy_edges) {
            for (edge, p) in x.edges.iter_mut().zip(own) {
                write(&mut edge.points, p);
            }
        }
        for (link, p) in self.flow.zone_links.iter_mut().zip(&self.links) {
            write(&mut link.points, p);
        }
        // The scale geometrically, so that a zoom reads as even.
        let from = self.cam;
        Some(View { offset: from.offset + (to.offset - from.offset) * e, zoom: from.zoom * (to.zoom / from.zoom).powf(e) })
    }
}

fn rect(n: &crate::ui::flow::FlowNode) -> [f64; 4] {
    [n.x, n.y, n.w, n.h]
}

fn rect_p(x: &crate::layout::Proxy) -> [f64; 4] {
    [x.x, x.y, x.w, x.h]
}

fn rect_z(z: &crate::layout::ZoneBox) -> [f64; 4] {
    [z.x, z.y, z.w, z.h]
}
