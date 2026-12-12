//! The zones' columns grouped into lanes by colour.
//!
//! A colour is the one thing a project's authors set on a zone to say what kind
//! of zone it is — sources, staging, entities, aggregates — and a project of
//! thirty zones reads by those kinds before it reads by zone. A lane gives each
//! colour a run of adjacent columns of its own, under one header. Lanes only
//! replace ranks: ordering, placement and routing run as they do without them.

use crate::i18n::tr;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::layered::Options;
use super::zoned::{ZoneDep, ZoneGroup, place_zones};

/// One colour's run of columns, in flow space.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// The word every one of the lane's zone names starts with, or "" — read off
    /// the names, never invented.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The lane's place among the project's lanes, kept by a subflow so the
    /// default header goes on saying "Step 3".
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub zones: usize,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LaneGroup {
    color: String,
    index: usize,
    name: String,
    /// The frame spoke: `name` is final, empty or not.
    named: bool,
    zones: Vec<usize>,
    first: usize,
    mean: f64,
}

/// The zones grouped into lanes, every zone's rank rewritten as its column
/// across all of them — or nothing when the colours do not sort the zones into
/// kinds. A subflow is laid out with the lanes of the project it was cut from.
pub(crate) fn lane_zones(groups: &mut [ZoneGroup], links: &[ZoneDep], frame: &[Lane]) -> Option<Vec<LaneGroup>> {
    let mut by_color: HashMap<String, usize> = HashMap::new();
    let mut lanes: Vec<LaneGroup> = Vec::new();
    let mut shared = false;
    for (i, z) in groups.iter().enumerate() {
        let key = z.color.to_lowercase();
        match by_color.get(&key) {
            Some(&l) => {
                lanes[l].zones.push(i);
                shared = true;
            }
            None => {
                by_color.insert(key, lanes.len());
                lanes.push(LaneGroup { color: z.color.clone(), first: usize::MAX, zones: vec![i], ..Default::default() });
            }
        }
    }
    if frame.is_empty() && (lanes.len() < 2 || !shared) {
        return None;
    }
    if !frame.is_empty() {
        let framed: HashMap<String, usize> = frame.iter().enumerate().map(|(i, f)| (f.color.to_lowercase(), i)).collect();
        let mut unknown = frame.len();
        for l in &mut lanes {
            match framed.get(&l.color.to_lowercase()) {
                Some(&i) => {
                    l.index = i;
                    l.name = frame[i].name.clone();
                    l.named = true;
                }
                None => {
                    // A colour the project's lanes do not know stands after them.
                    l.index = unknown;
                    unknown += 1;
                }
            }
        }
    }
    // In the order their earliest zone comes in the zone graph.
    for l in &mut lanes {
        for &z in &l.zones {
            l.first = l.first.min(groups[z].rank);
            l.mean += groups[z].rank as f64;
        }
        l.mean /= l.zones.len() as f64;
    }
    let framed = !frame.is_empty();
    lanes.sort_by(|a, b| {
        if framed && a.index != b.index {
            return a.index.cmp(&b.index);
        }
        a.first.cmp(&b.first).then_with(|| a.mean.partial_cmp(&b.mean).unwrap())
    });
    let mut lane_of = vec![0usize; groups.len()];
    for (i, l) in lanes.iter_mut().enumerate() {
        if !framed {
            l.index = i;
        }
        for &z in &l.zones {
            lane_of[z] = i;
            groups[z].lane = i;
        }
    }
    // Inside a lane a zone stands one column past the deepest zone of the same
    // lane it depends on, counting only links going down the zone graph.
    let mut within: HashMap<usize, Vec<usize>> = HashMap::new();
    for k in links {
        if lane_of[k.from] == lane_of[k.to] && groups[k.from].rank < groups[k.to].rank {
            within.entry(k.to).or_default().push(k.from);
        }
    }
    let mut local = vec![0usize; groups.len()];
    let mut offset = 0;
    for l in &lanes {
        let mut zs = l.zones.clone();
        zs.sort_by_key(|&z| groups[z].rank);
        let mut last = 0;
        for &z in &zs {
            for &up in within.get(&z).map(Vec::as_slice).unwrap_or(&[]) {
                local[z] = local[z].max(local[up] + 1);
            }
            last = last.max(local[z]);
        }
        for &z in &l.zones {
            groups[z].rank = offset + local[z];
        }
        offset += last + 1;
    }
    Some(lanes)
}

/// The lanes measured once the boxes are placed.
pub(crate) fn lane_boxes(lanes: &[LaneGroup], groups: &[ZoneGroup], height: f64, opts: &Options) -> Vec<Lane> {
    lanes
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
            for &z in &l.zones {
                x0 = x0.min(groups[z].x);
                x1 = x1.max(groups[z].x + groups[z].width(opts));
            }
            // The last lane has no next header to run on to.
            let mut w = x1 - x0;
            if i == lanes.len() - 1 {
                w = w.max(opts.lane_min);
            }
            Lane {
                color: l.color.clone(),
                name: if l.named { l.name.clone() } else { lane_name(groups, &l.zones) },
                index: l.index,
                zones: l.zones.len(),
                x: x0,
                y: 0.0,
                w,
                h: height,
            }
        })
        .collect()
}

/// The first word every zone name of the lane starts with.
fn lane_name(groups: &[ZoneGroup], zones: &[usize]) -> String {
    let mut name = String::new();
    for (i, &z) in zones.iter().enumerate() {
        let n = &groups[z].name;
        let word = match n.find(['_', '-', ' ', '.']) {
            Some(cut) => &n[..cut],
            None => n.as_str(),
        };
        if word.is_empty() {
            return String::new();
        }
        if i == 0 {
            name = word.to_string();
        } else if word.to_lowercase() != name.to_lowercase() {
            return String::new();
        }
    }
    name
}

// What the canvas writes a lane's header in, in screen pixels
// (`app::canvas::LANE_FONT`); a change there belongs here.
const LANE_FONT: f64 = 11.0;
const LANE_TRACK: f64 = 0.06;
const LANE_MARKER: f64 = 6.0 + 8.0;
const LANE_COUNT_GAP: f64 = 12.0;
const LANE_GAP: f64 = 16.0;
/// The window width the fit is assumed to draw the project in.
const LANE_REF_VIEW: f64 = 1600.0;
/// The share of that window the headers may take between them.
const LANE_BUDGET: f64 = 0.85;

/// The room the header of a lane asks for on screen.
fn lane_header_px(l: &LaneGroup, groups: &[ZoneGroup], given: &HashMap<String, String>) -> f64 {
    let mut name = given.get(&l.color.to_lowercase()).cloned().unwrap_or_default();
    if name.is_empty() && l.named {
        name = l.name.clone();
    }
    if name.is_empty() && !l.named {
        name = lane_name(groups, &l.zones);
    }
    if name.is_empty() {
        name = format!("{} {}", tr("Step", "Étape"), l.index + 1);
    }
    let em = LANE_FONT * (0.61 + LANE_TRACK);
    let chars = name.chars().count() + l.zones.len().to_string().len();
    LANE_MARKER + LANE_COUNT_GAP + LANE_GAP + chars as f64 * em
}

/// Widens the lanes' pitch until the longest header fits in a lane at the
/// fitted zoom, and returns that pitch — one width for every lane. The fit zoom
/// depends on the width it widens, so it is asked again a few times over.
pub(crate) fn fit_lane_headers(lanes: &[LaneGroup], groups: &mut [ZoneGroup], opts: &Options) -> f64 {
    let need = lanes.iter().map(|l| lane_header_px(l, groups, &opts.lane_names)).fold(0.0, f64::max);
    if need * lanes.len() as f64 >= LANE_BUDGET * LANE_REF_VIEW {
        return 0.0;
    }
    let mut opts = opts.clone();
    for _ in 0..24 {
        let extent = groups.iter().map(|z| z.x + z.width(&opts)).fold(0.0, f64::max);
        let want = need * extent / LANE_REF_VIEW;
        let settled = (want - opts.lane_min).abs() < 0.01 * want;
        opts.lane_min = want;
        place_zones(groups, &opts);
        if settled {
            break;
        }
    }
    opts.lane_min
}

#[cfg(test)]
mod tests;
