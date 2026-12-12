//! Back and forward through the places the window has been.
//!
//! A place is the home screen, or a project and the object looked at in it.
//! The window keeps its
//! own list, with these rules: a new place drops those ahead, and a walk — the
//! arrows over a dozen cards, a project opened and its first object chosen —
//! is one place, not one per step.
//!
//! What a place does not hold is what is on screen around it: the open panel,
//! the lineage, the zoom. Coming back to an object selects it and frames it.

/// A second arrival in the same project within this long replaces the place
/// instead of adding one (`WALK_MS`).
const WALK: f64 = 1.5;

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Home,
    Flow { instance: String, project: String, object: String },
}

#[derive(Default)]
pub struct Places {
    list: Vec<Place>,
    at: usize,
    pushed_at: f64,
}

impl Places {
    /// `arrive({ home: true })`.
    pub fn home(&mut self, now: f64) {
        if self.list.get(self.at) != Some(&Place::Home) {
            self.add(now, Place::Home, false);
        }
    }

    /// `arrive` on a flow. `object` left out means "the project, whatever is
    /// selected in it": the same place as any in that project.
    pub fn flow(&mut self, now: f64, instance: &str, project: &str, object: Option<&str>) {
        let walking = match self.list.get(self.at) {
            Some(Place::Flow { instance: i, project: p, object: o }) if i == instance && p == project => {
                if object.is_none_or(|x| x == o) {
                    return;
                }
                now - self.pushed_at < WALK
            }
            _ => false,
        };
        let place = Place::Flow { instance: instance.into(), project: project.into(), object: object.unwrap_or("").into() };
        self.add(now, place, walking);
    }

    fn add(&mut self, now: f64, place: Place, walking: bool) {
        if self.list.is_empty() || walking {
            self.list.truncate(self.at);
            self.list.push(place);
        } else {
            self.list.truncate(self.at + 1);
            self.list.push(place);
            self.at += 1;
        }
        if !walking {
            self.pushed_at = now;
        }
    }

    /// The place one step back (`by` −1) or forward (+1), now the current
    /// one; none at either end.
    pub fn step(&mut self, by: isize) -> Option<Place> {
        let to = self.at.checked_add_signed(by).filter(|&i| i < self.list.len())?;
        self.at = to;
        Some(self.list[to].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(o: &str) -> Place {
        Place::Flow { instance: "dev".into(), project: "P".into(), object: o.into() }
    }

    #[test]
    fn walks_are_one_place_and_back_goes_home() {
        let mut p = Places::default();
        p.home(0.0);
        p.flow(1.0, "dev", "P", None);
        // Opened and its first object chosen at once: one place.
        p.flow(1.5, "dev", "P", Some("a"));
        p.flow(5.0, "dev", "P", Some("b"));
        // Deselecting, or a proxy, is no new place.
        p.flow(6.0, "dev", "P", None);
        assert_eq!(p.step(-1), Some(flow("a")));
        assert_eq!(p.step(-1), Some(Place::Home));
        assert_eq!(p.step(-1), None);
        assert_eq!(p.step(1), Some(flow("a")));
        // Coming back is no arrival; a new place drops those ahead.
        p.flow(7.0, "dev", "P", Some("a"));
        p.flow(9.0, "dev", "P", Some("c"));
        assert_eq!(p.step(1), None);
        assert_eq!(p.step(-1), Some(flow("a")));
    }
}
