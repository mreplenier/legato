//! « Durations »: every card painted by how long it
//! took, and the list the island turns into — the two totals,
//! what they cover, the longest chain with its « Show the chain », and the
//! forty slowest objects with their bars.

use crate::i18n::tr;
use std::collections::HashMap;

use eframe::egui::{self, Align2, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::Task;
use super::kit::{self, Item};
use super::motion::{self, Look};
use super::scenarios::paint;
use super::theme::{Palette, mono, sans};
use super::views::{Ask, Pop, ramp};
use crate::ui::Server;
use crate::ui::timing::TimingResponse;

/// `line-height: 1.45` and `1.5` at 12 px.
const LINE: f32 = 12.0 * 1.45;
const LINE_15: f32 = 12.0 * 1.5;

#[derive(Default)]
pub struct Timing {
    pub pop: Pop,
    /// The read out, and whether the list was open when it left.
    read: Option<(Task<Result<TimingResponse, String>>, bool)>,
    current: Option<TimingResponse>,
    failed: Option<String>,
    heat: HashMap<String, f32>,
}

impl Timing {
    pub fn on(&self) -> bool {
        self.current.is_some()
    }

    pub fn busy(&self) -> bool {
        self.read.as_ref().is_some_and(|r| !r.1)
    }

    /// For the reading box: out (`None`), or
    /// in, with why it failed; nothing before the first read.
    pub fn reading(&self) -> Option<Option<Result<(), String>>> {
        if self.read.is_some() {
            Some(None)
        } else if let Some(e) = &self.failed {
            Some(Some(Err(e.clone())))
        } else {
            self.current.as_ref().map(|_| Some(Ok(())))
        }
    }

    pub fn heat(&self) -> Option<&HashMap<String, f32>> {
        (!self.heat.is_empty()).then_some(&self.heat)
    }

    /// The list's title.
    pub fn title(&self) -> String {
        match &self.current {
            Some(t) if !t.timing.objects.is_empty() => format!("{} · {} builds", tr("Durations", "Durées"), t.timing.jobs),
            _ => tr("Durations", "Durées").into(),
        }
    }

    pub fn clear(&mut self, now: f64) {
        self.read = None;
        self.current = None;
        self.heat.clear();
        self.pop.set_open(false, now);
    }

    /// The history and every dataset's metrics; the list
    /// opens on the answer.
    pub fn load(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        // A second press while the first read is out: it is on its way.
        if self.read.is_some() {
            return;
        }
        self.current = None;
        self.heat.clear();
        self.failed = None;
        let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.timing(&client, &p, 0, true).await.map_err(|e| format!("{e:#}"))
        });
        self.read = Some((task, self.pop.open));
    }

    /// The answer, once in: written, and the list opened on it — or, open
    /// already, its height travelling to the new one.
    fn poll(&mut self, now: f64) {
        let Some(got) = self.read.as_mut().and_then(|r| r.0.ready()).map(|g| std::mem::replace(g, Err(String::new()))) else { return };
        let was_open = self.read.take().is_some_and(|r| r.1);
        match got {
            Ok(t) => {
                // The square root lifts the middle without flattening the top.
                if t.slowest > 0 {
                    self.heat = t.timing.objects.iter().map(|o| (o.r#ref.clone(), (o.last_ms as f32 / t.slowest as f32).sqrt())).collect();
                }
                self.current = Some(t);
            }
            Err(e) => self.failed = Some(e),
        }
        if was_open {
            self.pop.grow(now);
        } else {
            self.pop.set_open(true, now);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, p: &Palette, island: Rect, items: &[Item], full: Rect) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        self.poll(now);
        let mut asked = None;
        let mut pop = std::mem::take(&mut self.pop);
        let outside = pop.show(ui, p, "timing-panel", island, items, full, |ui, r, y| self.content(ui, p, r, y, &mut asked));
        self.pop = pop;
        if outside {
            self.pop.set_open(false, now);
        }
        if !self.pop.open {
            asked = None;
        }
        asked
    }

    /// `render`, from `y`: answers where it ended.
    fn content(&mut self, ui: &mut Ui, p: &Palette, r: Rect, mut y: f32, asked: &mut Option<Ask>) -> f32 {
        let painter = ui.painter_at(r.shrink(1.0));
        let x = r.left() + 1.0 + 8.0;
        let w = r.width() - 2.0 - 16.0;

        // The title against Clear.
        let mid = y + 2.0 + 10.0;
        painter.text(pos2(x + 4.0, mid), Align2::LEFT_CENTER, self.title(), sans(12.0, 500), p.text_dim);
        let cw = kit::tiny_width(&painter, p, tr("Clear", "Effacer"));
        if kit::tiny(ui, &painter, p, Rect::from_min_size(pos2(x + w - 4.0 - cw, y + 2.0), vec2(cw, 20.0)), ui.scope_id().with("timing-clear"), tr("Clear", "Effacer"), false) {
            self.clear(ui.input(|i| i.time));
        }
        y += 29.0;

        // What the list showed stays while the next read runs, dimmed and
        // out of reach.
        let busy = kit::fade(ui, ui.scope_id().with("timing-busy"), self.read.is_some());
        let pic = motion::begin(ui, Look { opacity: 1.0 - 0.55 * busy, ..motion::STILL });
        let painter = ui.painter_at(r.shrink(1.0));
        let reach = self.read.is_none();

        // The work, and the wait.
        y += 4.0;
        let t = self.current.as_ref();
        if let Some(t) = t.filter(|t| !t.timing.objects.is_empty()) {
            let line = |b: &str, rest: &str| [(b.to_string(), sans(12.0, 550), p.text), (rest.to_string(), sans(12.0, 400), p.text_dim)];
            y += paint(&painter, pos2(x + 4.0, y), w - 8.0, &line(&t.total_text, tr(" of computing in all", " de calcul en tout")), LINE);
            if !t.critical_text.is_empty() {
                y += 2.0 + paint(&painter, pos2(x + 4.0, y), w - 8.0, &line(&t.critical_text, tr(" on the longest path", " sur le chemin le plus long")), LINE);
            }
        }
        y += 9.0;

        // The total's boxes: what the total covers, never folded,
        // then the chain.
        let rule = |y: f32| painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
        if let Some(t) = t.filter(|t| !t.timing.coverage.is_empty()) {
            rule(y);
            y += 1.0 + 8.0;
            y += paint(&painter, pos2(x + 4.0, y), w - 8.0, &[(t.timing.coverage.clone(), sans(12.0, 400), p.text_faint)], LINE);
            y += 8.0;
            rule(y);
            y += 1.0;
        }
        let chain = t.map_or(&[][..], |t| &t.timing.critical[..]);
        if t.is_some_and(|t| !t.timing.objects.is_empty()) && !chain.is_empty() {
            rule(y);
            y += 1.0 + 8.0;
            let bw = kit::tiny_width(&painter, p, tr("Show the chain", "Montrer la chaîne"));
            let text = tr(format!("The build cannot finish before this chain of {} objects. Shortening what is not part of it changes nothing.", chain.len()), format!("Le build ne peut pas finir avant cette chaîne de {} objets. Raccourcir ce qui n'en fait pas partie ne change rien.", chain.len()));
            let h = paint(&painter, pos2(x + 4.0, y), w - 8.0 - 8.0 - bw, &[(text, sans(12.0, 400), p.text_faint)], LINE);
            let b = Rect::from_min_size(pos2(x + w - 4.0 - bw, y), vec2(bw, 20.0));
            if kit::tiny(ui, &painter, p, b, ui.scope_id().with("timing-show"), tr("Show the chain", "Montrer la chaîne"), false) && reach {
                *asked = Some(Ask::Critical(chain.to_vec()));
            }
            y += h.max(20.0) + 8.0;
            rule(y);
            y += 1.0;
        }

        // The slowest forty, or why there is nothing.
        let empty = |painter: &egui::Painter, y: f32, text: String| y + paint(painter, pos2(x, y), w, &[(text, sans(12.0, 400), p.text_faint)], LINE_15);
        match (t, &self.failed) {
            (_, Some(e)) => y = empty(&painter, y, tr(format!("Durations unavailable: {e}"), format!("Durées indisponibles : {e}"))),
            (None, _) => y = empty(&painter, y, tr("Reading the builds and the metrics…", "Lecture des builds et des métriques…").into()),
            (Some(t), _) if t.timing.objects.is_empty() => {
                y = empty(&painter, y, tr("DSS keeps no finished build for this project: there is nothing to measure.", "DSS ne garde aucun build terminé pour ce projet : il n'y a rien à mesurer.").into());
            }
            (Some(t), _) => {
                let slowest = t.slowest.max(1) as f32;
                let objects = &t.timing.objects[..t.timing.objects.len().min(40)];
                for (k, o) in objects.iter().enumerate() {
                    // 7 px, the row, the bar, the sub, 7 px.
                    let item = Rect::from_min_size(pos2(x, y), vec2(w, 7.0 + 18.39 + 12.0 + 18.94 + 7.0));
                    let resp = ui.interact(item, ui.scope_id().with(("timing-item", k)), Sense::click());
                    if resp.hovered() && reach {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        painter.rect_filled(item, 0.0, p.bg_hover);
                    }
                    if resp.clicked() && reach {
                        *asked = Some(Ask::Pick(o.r#ref.clone()));
                    }
                    let on_path = chain.contains(&o.r#ref);
                    let ms = human(o.last_ms);
                    let g = painter.layout_no_wrap(ms, sans(12.0, 400), p.text);
                    let ms_w = g.size().x;
                    let row = y + 7.0;
                    painter.galley(pos2(x + w - 4.0 - ms_w, row + 18.39 / 2.0 - 1.0 - g.size().y / 2.0), g, p.text);
                    let font = mono(12.0, 400);
                    let room = w - 8.0 - 8.0 - ms_w;
                    let name = super::canvas::truncate(&o.r#ref, room, |s| painter.layout_no_wrap(s.into(), font.clone(), p.text).size().x);
                    painter.text(pos2(x + 4.0, row - 0.5 + 17.39 / 2.0), Align2::LEFT_CENTER, name, font, if on_path { p.accent } else { p.text });
                    // Never under 2 % of the slowest.
                    let bar = Rect::from_min_size(pos2(x + 4.0, row + 18.39 + 5.0), vec2(w - 8.0, 3.0));
                    painter.rect_filled(bar, 2.0, p.bg_active);
                    let share = ((o.last_ms as f32 / slowest) * 100.0).round().max(2.0) / 100.0;
                    ramp(&painter, p, Rect::from_min_size(bar.min, vec2(bar.width() * share, 3.0)), 1.0);
                    let sub = if o.from_metric {
                        tr("last build, from its metric", "dernier build, d'après sa métrique").to_string()
                    } else {
                        { let s = if o.runs > 1 { "s" } else { "" }; tr(format!("average {} over {} build{s}", human(o.mean_ms), o.runs), format!("moyenne {} sur {} build{s}", human(o.mean_ms), o.runs)) }
                    };
                    let sub = if on_path { format!("{sub} · {}", tr("on the longest path", "sur le chemin le plus long")) } else { sub };
                    painter.text(pos2(x + 4.0, bar.bottom() + 4.0 + 18.94 / 2.0), Align2::LEFT_CENTER, sub, sans(11.0, 400), p.text_faint);
                    y = item.bottom();
                    if k + 1 < objects.len() {
                        painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
                        y += 1.0;
                    }
                }
            }
        }
        motion::end(ui, pic);
        y
    }
}

/// `human`: a duration as the server says it (`humanise`).
pub fn human(ms: i64) -> String {
    match ms {
        ..=0 => String::new(),
        1..1000 => format!("{ms} ms"),
        1000..60_000 => format!("{:.1} s", ms as f64 / 1000.0),
        60_000..3_600_000 => format!("{} min {:02} s", ms / 60_000, ms % 60_000 / 1000),
        _ => format!("{} h {:02} min", ms / 3_600_000, ms % 3_600_000 / 60_000),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_as_the_page_writes_them() {
        assert_eq!(super::human(0), "");
        assert_eq!(super::human(850), "850 ms");
        assert_eq!(super::human(12_345), "12.3 s");
        assert_eq!(super::human(913_789), "15 min 13 s");
        assert_eq!(super::human(6_480_000), "1 h 48 min");
    }
}
