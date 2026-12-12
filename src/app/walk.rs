//! Walking the flow with the arrows: to the neighbour in a direction,
//! from zone to zone, and to the card nearest the middle.

use std::collections::HashMap;

use eframe::egui::Key;

use crate::ui::flow::FlowResponse;

/// A card a walk stands on: an object, or a proxy drawn for one.
#[derive(Clone, Copy, PartialEq)]
pub enum Card {
    Node(usize),
    Proxy(usize),
}

/// The last step: the opposite arrow, sideways, goes back to `from`.
#[derive(Clone, Copy)]
pub struct Step<T> {
    pub from: T,
    pub to: T,
    pub key: Key,
}

/// Where the walk is: the proxy it stands on, and the last steps taken.
#[derive(Default)]
pub struct Walk {
    pub stand: Option<usize>,
    pub card: Option<Step<Card>>,
    pub zone: Option<Step<usize>>,
}

fn opposite(k: Key) -> Key {
    match k {
        Key::ArrowLeft => Key::ArrowRight,
        Key::ArrowRight => Key::ArrowLeft,
        Key::ArrowUp => Key::ArrowDown,
        _ => Key::ArrowUp,
    }
}

/// A card's box and zone, in flow units.
pub fn rect(f: &FlowResponse, c: Card) -> (f64, f64, f64, f64, &str) {
    match c {
        Card::Node(i) => {
            let n = &f.nodes[i];
            (n.x, n.y, n.w, n.h, &n.zone)
        }
        Card::Proxy(i) => {
            let x = &f.proxies[i];
            (x.x, x.y, x.w, x.h, &x.zone)
        }
    }
}

/// The object a card is.
pub fn real(f: &FlowResponse, c: Card) -> Option<usize> {
    match c {
        Card::Node(i) => Some(i),
        Card::Proxy(i) => f.nodes.iter().position(|n| n.id == f.proxies[i].of),
    }
}

fn centre(f: &FlowResponse, c: Card) -> (f64, f64) {
    let (x, y, w, h, _) = rect(f, c);
    (x + w / 2.0, y + h / 2.0)
}

/// `neighbour`: left and right follow the dependencies — upstream,
/// downstream — within the zone first, through a proxy after; up and down
/// are the picture's, the next card in the column, else the nearest within
/// a cone.
pub fn neighbour(f: &FlowResponse, card: Card, key: Key, back: Option<&Step<Card>>) -> Option<Card> {
    let sideways = matches!(key, Key::ArrowLeft | Key::ArrowRight);
    if let Some(b) = back.filter(|b| sideways && b.to == card && b.key == opposite(key)) {
        return Some(b.from);
    }
    let (cx, cy) = centre(f, card);
    let (_, _, _, _, zone) = rect(f, card);
    if sideways {
        let down = key == Key::ArrowRight;
        let index: HashMap<&str, usize> = f.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
        let me = match card {
            Card::Node(i) => f.nodes[i].id.as_str(),
            Card::Proxy(i) => f.proxies[i].id.as_str(),
        };
        let mut ends: Vec<Card> = vec![];
        let mut via: Vec<usize> = vec![];
        let mut take = |c: Option<Card>| {
            if let Some(c) = c.filter(|c| !ends.contains(c)) {
                ends.push(c);
            }
        };
        // A dependency into a recipe that leaves its zone is drawn through
        // a proxy, whose own edges stand in for it.
        let recipe = |id: &str| index.get(id).is_some_and(|&i| f.nodes[i].kind == "recipe");
        for e in f.edges.iter().filter(|e| !e.cross || (!recipe(&e.from) && !recipe(&e.to))) {
            if down && e.from == me {
                take(index.get(e.to.as_str()).map(|&i| Card::Node(i)));
            } else if !down && e.to == me {
                take(index.get(e.from.as_str()).map(|&i| Card::Node(i)));
            }
        }
        for (pi, p) in f.proxies.iter().enumerate() {
            for e in &p.edges {
                // The proxy end is the one naming the proxy's own object.
                let (fr, to) = if e.from == p.of { (p.id.as_str(), e.to.as_str()) } else { (e.from.as_str(), p.id.as_str()) };
                let card_of = |id: &str| if id == p.id { Some(Card::Proxy(pi)) } else { index.get(id).map(|&i| Card::Node(i)) };
                if down && fr == me {
                    take(card_of(to));
                } else if !down && to == me {
                    take(card_of(fr));
                }
                // From the proxy, on to where the object lives; from the
                // object, on through the proxy beside the recipe using it.
                if card == Card::Proxy(pi) && (if down { to == me } else { fr == me }) {
                    take(index.get(p.of.as_str()).map(|&i| Card::Node(i)));
                }
                if let Card::Node(i) = card
                    && f.nodes[i].id == p.of
                    && (if down { e.from == me } else { e.to == me })
                {
                    take(Some(Card::Proxy(pi)));
                    via.push(pi);
                }
            }
        }
        let cost = |c: &Card| {
            let (x, y) = centre(f, *c);
            let away = if rect(f, *c).4 == zone { 0.0 } else { 1e9 };
            let through = if matches!(c, Card::Proxy(i) if via.contains(i)) { 5e8 } else { 0.0 };
            away + through + (x - cx).hypot(y - cy)
        };
        return ends.into_iter().min_by(|a, b| cost(a).total_cmp(&cost(b)));
    }
    let dir = if key == Key::ArrowDown { 1.0 } else { -1.0 };
    let me = real(f, card);
    let (x0, _, w0, _, _) = rect(f, card);
    let cards = (0..f.nodes.len()).map(Card::Node).chain((0..f.proxies.len()).map(Card::Proxy));
    let (mut column, mut column_dy, mut near, mut near_cost) = (None, f64::INFINITY, None, f64::INFINITY);
    for n in cards {
        if n == card || real(f, n) == me {
            continue;
        }
        let dy = (centre(f, n).1 - cy) * dir;
        if dy <= 0.0 {
            continue;
        }
        let (x, _, w, _, _) = rect(f, n);
        let gap = (x.max(x0) - (x + w).min(x0 + w0)).max(0.0);
        if gap == 0.0 {
            if dy < column_dy {
                (column, column_dy) = (Some(n), dy);
            }
        } else if gap <= dy * 2.0 && dy + gap * 3.0 < near_cost {
            (near, near_cost) = (Some(n), dy + gap * 3.0);
        }
    }
    column.or(near)
}

/// The card nearest `mid`, in flow units.
pub fn nearest(f: &FlowResponse, mid: (f64, f64)) -> Option<Card> {
    let d = |c: &Card| {
        let (x, y) = centre(f, *c);
        (x - mid.0).hypot(y - mid.1)
    };
    (0..f.nodes.len()).map(Card::Node).chain((0..f.proxies.len()).map(Card::Proxy)).min_by(|a, b| d(a).total_cmp(&d(b)))
}

/// Left and right follow the links between zones, up and
/// down the picture, as for cards.
pub fn neighbour_zone(f: &FlowResponse, zone: usize, key: Key, back: Option<&Step<usize>>) -> Option<usize> {
    let sideways = matches!(key, Key::ArrowLeft | Key::ArrowRight);
    if let Some(b) = back.filter(|b| sideways && b.to == zone && b.key == opposite(key)) {
        return Some(b.from);
    }
    let z0 = &f.zones[zone];
    let (cx, cy) = (z0.x + z0.w / 2.0, z0.y + z0.h / 2.0);
    let dist = |i: usize| {
        let z = &f.zones[i];
        (z.x + z.w / 2.0 - cx).hypot(z.y + z.h / 2.0 - cy)
    };
    if sideways {
        let down = key == Key::ArrowRight;
        let mut ends: Vec<usize> = vec![];
        for l in &f.zone_links {
            if (if down { &l.from } else { &l.to }) != &z0.id {
                continue;
            }
            let other = if down { &l.to } else { &l.from };
            if let Some(i) = f.zones.iter().position(|z| &z.id == other).filter(|&i| i != zone && !ends.contains(&i)) {
                ends.push(i);
            }
        }
        return ends.into_iter().min_by(|&a, &b| dist(a).total_cmp(&dist(b)));
    }
    let dir = if key == Key::ArrowDown { 1.0 } else { -1.0 };
    let (mut column, mut column_dy, mut near, mut near_cost) = (None, f64::INFINITY, None, f64::INFINITY);
    for (i, z) in f.zones.iter().enumerate() {
        if i == zone {
            continue;
        }
        let dy = (z.y + z.h / 2.0 - cy) * dir;
        if dy <= 0.0 {
            continue;
        }
        let gap = (z.x.max(z0.x) - (z.x + z.w).min(z0.x + z0.w)).max(0.0);
        if gap == 0.0 {
            if dy < column_dy {
                (column, column_dy) = (Some(i), dy);
            }
        } else if gap <= dy * 2.0 && dy + gap * 3.0 < near_cost {
            (near, near_cost) = (Some(i), dy + gap * 3.0);
        }
    }
    column.or(near)
}

/// The zone nearest `mid`.
pub fn nearest_zone(f: &FlowResponse, mid: (f64, f64)) -> Option<usize> {
    let d = |i: &usize| {
        let z = &f.zones[*i];
        (z.x + z.w / 2.0 - mid.0).hypot(z.y + z.h / 2.0 - mid.1)
    };
    (0..f.zones.len()).min_by(|a, b| d(a).total_cmp(&d(b)))
}
