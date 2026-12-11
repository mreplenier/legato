//! What the project is still reading in the background, beside the zoom
//! (loading.js): the server's own readings, counted as they go and asked
//! every 400 ms while something runs, and the window's (`trackLoading`).
//! The box is there while something runs, says « Loaded » a moment once
//! all went well, and stays when part could not be read; a click opens the
//! detail upwards, `.jobs-panel` rows as the builds' list has them.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::kit;
use super::theme::{Palette, sans};
use crate::ui::Server;
use crate::ui::loading::LoadTask;

/// `POLL`, `LINGER`.
const POLL_S: f64 = 0.4;
const LINGER_S: f64 = 2.2;

/// One of the window's own readings: running (`None`), or ended, with why
/// it failed if it did.
pub(crate) struct Local<'a> {
    pub id: &'static str,
    pub label: &'a str,
    pub state: Option<Result<(), String>>,
}

#[derive(Default)]
pub(crate) struct Loading {
    server: Vec<LoadTask>,
    poll: Option<Task<Result<Vec<LoadTask>, String>>>,
    next_at: f64,
    /// The counters themselves unreadable: said, and the polling stops.
    error: String,
    /// The window's readings seen running: since when, and until when.
    local: Vec<(&'static str, String, f64, Option<(f64, String)>)>,
    seen_running: bool,
    /// When everything had ended well, for LINGER.
    done_at: Option<f64>,
    pub open: bool,
}

/// `data-state`.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Running,
    Done,
    Partial,
    Failed,
}

/// A row of the list, from the server or the window.
struct Row {
    label: String,
    done: i64,
    total: i64,
    failed: i64,
    running: bool,
    note: String,
    waiting: String,
    elapsed_ms: i64,
}

impl Loading {
    /// `startLoading`: the readings of a project just read; the previous
    /// project's are dropped.
    pub fn start(server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Loading {
        let mut l = Loading::default();
        l.ask(server, ctx, instance, project);
        l
    }

    fn ask(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
        self.poll = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            Ok(s.flow_loading(&client, &p))
        }));
    }

    /// Picks up the counters and the window's readings, and asks again
    /// while something runs.
    pub fn tick(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, local: &[Local]) {
        let now = ctx.input(|i| i.time);
        for l in local {
            let at = self.local.iter().position(|x| x.0 == l.id);
            match (&l.state, at) {
                (None, None) => self.local.push((l.id, l.label.to_string(), now, None)),
                // Read again, or another dataset's columns: the same id
                // starts over, as `trackLoading` replaces it.
                (None, Some(k)) if self.local[k].3.is_some() || self.local[k].1 != l.label => self.local[k] = (l.id, l.label.to_string(), now, None),
                (Some(end), Some(k)) if self.local[k].3.is_none() => self.local[k].3 = Some((now, end.clone().err().unwrap_or_default())),
                _ => {}
            }
        }
        // A reading dropped before its answer (the list cleared, the
        // project left) ends there: nothing will come to say otherwise.
        for x in self.local.iter_mut().filter(|x| x.3.is_none() && !local.iter().any(|l| l.id == x.0)) {
            x.3 = Some((now, String::new()));
        }
        if let Some(got) = self.poll.as_mut().and_then(|t| t.ready()) {
            match std::mem::replace(got, Err(String::new())) {
                Ok(tasks) => self.server = tasks,
                Err(e) => self.error = tr(format!("Reading state unreadable: {e}"), format!("État des lectures illisible : {e}")),
            }
            self.poll = None;
            self.next_at = now + POLL_S;
        }
        let running = self.rows(now).iter().any(|r| r.running);
        self.seen_running |= running;
        if running && self.poll.is_none() && self.error.is_empty() {
            if now >= self.next_at {
                self.ask(server, ctx, instance, project);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.next_at - now));
            }
        }
        if running {
            self.done_at = None;
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn rows(&self, now: f64) -> Vec<Row> {
        let mut out: Vec<Row> = self
            .server
            .iter()
            .map(|t| Row { label: t.label.clone(), done: t.done, total: t.total, failed: t.failed, running: t.running, note: t.note.clone(), waiting: t.waiting.clone(), elapsed_ms: t.elapsed_ms })
            .collect();
        for (_, label, since, end) in &self.local {
            let ms = ((end.as_ref().map_or(now, |e| e.0) - since) * 1000.0).round() as i64;
            let note = end.as_ref().map_or(String::new(), |e| e.1.clone());
            out.push(Row { label: label.clone(), done: end.is_some() as i64, total: 1, failed: !note.is_empty() as i64, running: end.is_none(), note, waiting: String::new(), elapsed_ms: ms });
        }
        out
    }

    fn state(&self, rows: &[Row]) -> State {
        if !self.error.is_empty() {
            State::Failed
        } else if rows.iter().any(|r| r.running) {
            State::Running
        } else if rows.iter().any(|r| r.failed > 0 || !r.note.is_empty()) {
            State::Partial
        } else {
            State::Done
        }
    }

    /// The box's word and its width in the dock, `None` while there is
    /// nothing to say: a project reopened from the cache has nothing left
    /// to read, and « Loaded » goes LINGER after the end unless the detail
    /// is open.
    pub fn label(&mut self, now: f64) -> Option<String> {
        let rows = self.rows(now);
        let state = self.state(&rows);
        if state == State::Done {
            if !self.seen_running {
                self.open = false;
                return None;
            }
            let at = *self.done_at.get_or_insert(now);
            if now - at >= LINGER_S && !self.open {
                return None;
            }
        }
        let (done, total) = fraction(&rows);
        Some(match state {
            State::Running if total > 0 => format!("{} {} %", tr("Loading", "Chargement"), (done as f64 / total as f64 * 100.0).floor()),
            State::Running => tr("Loading", "Chargement").into(),
            State::Done => tr("Loaded", "Chargé").into(),
            _ => tr("Incomplete reading", "Lecture incomplète").into(),
        })
    }

    /// `.loading-btn` in its dock box `r`: the ring, the word, the
    /// readings in its `title`; a click opens or closes the detail.
    pub fn button(&mut self, ui: &egui::Ui, p: &Palette, r: Rect, text: &str) {
        let now = ui.input(|i| i.time);
        let rows = self.rows(now);
        let state = self.state(&rows);
        let resp = ui.interact(r, ui.scope_id().with("loading"), Sense::click());
        let h = kit::hover(ui, &resp);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let warn = matches!(state, State::Partial | State::Failed);
        let ink = if warn { p.warn } else { kit::mix(p.text_dim, p.text, h) };
        let c = pos2(r.left() + 1.0 + 9.0 + 6.5, r.center().y);
        let (done, total) = fraction(&rows);
        let indeterminate = state == State::Running && total == 0;
        let (colour, share) = match state {
            State::Running => (p.accent, if total > 0 { done as f32 / total as f32 } else { 0.25 }),
            State::Done => (p.ok, 1.0),
            _ => (p.warn, 1.0),
        };
        // `stroke-dasharray` moves over --dur.
        let share = ui.ctx().animate_value_with_time(ui.scope_id().with("loading-arc"), share, kit::dur());
        // Under reduced motion an arc of unknown length stands still.
        let indeterminate = indeterminate && !kit::still();
        // `.loading-ring`: r 6 of 16 at 13 px, a 2.2 stroke, from the top.
        let k = 13.0 / 16.0;
        let start = if indeterminate { (now / 0.9).fract() as f32 * std::f32::consts::TAU } else { 0.0 };
        ring(ui.painter(), c, 6.0 * k, 2.2 * k, p.border_strong, colour, start, share);
        if indeterminate {
            ui.ctx().request_repaint();
        }
        ui.painter().text(pos2(c.x + 6.5 + 7.0, r.center().y), Align2::LEFT_CENTER, text, sans(12.0, 400), ink);
        let tip = rows.iter().map(|t| format!("{} : {}", t.label, count(t))).collect::<Vec<_>>().join("\n") + &if self.error.is_empty() { String::new() } else { format!("\n{}", self.error) };
        if resp.on_hover_text(tip).clicked() {
            self.open = !self.open;
        }
    }

    /// `#loading-pop`: the readings, one row each, opened upwards from the
    /// box `at`; closed by a press elsewhere.
    pub fn pop(&mut self, ui: &egui::Ui, p: &Palette, at: Rect, project: &str) {
        if !self.open {
            return;
        }
        let now = ui.input(|i| i.time);
        let rows = self.rows(now);
        let w = 340.0f32.min(ui.ctx().content_rect().width() - 24.0);
        let font = sans(12.0, 400);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("loading-pop")));
        let wrap = |s: &str, room: f32| super::inspector::soft_wrap(&painter, s, &font, room);
        let line = 12.0 * 1.45;
        let row_h = |r: &Row| 7.0 + line + 6.0 + 3.0 + if r.note.is_empty() { 0.0 } else { 5.0 + line * wrap(&r.note, w - 16.0 - 10.0).len() as f32 } + 7.0;
        let error_h = if self.error.is_empty() { 0.0 } else { 5.0 + line * wrap(&self.error, w - 16.0).len() as f32 };
        let body: f32 = if rows.is_empty() { 8.0 + line + 8.0 } else { rows.iter().map(row_h).sum() };
        let h = 8.0 + 2.0 + line + 7.0 + error_h + body + 8.0;
        let r = Rect::from_min_size(pos2(at.left() - 1.0, at.top() - 7.0 - h), vec2(w, h));
        let resp = ui.interact(r, ui.scope_id().with("loading-pop"), Sense::click());
        kit::surface(&painter, r, kit::RADIUS_LG, p);
        painter.rect_stroke(r, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let inner = r.shrink(8.0);
        let mut y = inner.top() + 2.0;
        painter.text(pos2(inner.left() + 4.0, y + line / 2.0), Align2::LEFT_CENTER, format!("Lectures en fond · {project}"), sans(12.0, 500), p.text_dim);
        y += line + 7.0;
        if !self.error.is_empty() {
            y += 5.0;
            for l in wrap(&self.error, inner.width()) {
                painter.text(pos2(inner.left(), y + line / 2.0), Align2::LEFT_CENTER, l, font.clone(), p.text_dim);
                y += line;
            }
        }
        if rows.is_empty() {
            painter.text(pos2(inner.left() + 4.0, y + 8.0 + line / 2.0), Align2::LEFT_CENTER, tr("Nothing was started for this project.", "Rien n'a été lancé pour ce projet."), font.clone(), p.text_faint);
        }
        for t in &rows {
            let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), row_h(t)));
            painter.hline(row.x_range(), row.top(), Stroke::new(1.0, p.border));
            let x = row.left() + 5.0;
            let mid = row.top() + 7.0 + line / 2.0;
            let failed = t.failed > 0 || !t.note.is_empty();
            let (state_ink, bar) = if !t.waiting.is_empty() {
                (p.text_dim, p.text_faint)
            } else if t.running {
                (p.accent, p.accent)
            } else if failed {
                (p.warn, p.warn)
            } else {
                (p.ok, p.ok)
            };
            let said = format!("{} · {}", count(t), if t.waiting.is_empty() { duration(t.elapsed_ms) } else { format!("{} {}", tr("after", "après"), t.waiting) });
            let sw = painter.layout_no_wrap(said.clone(), font.clone(), state_ink).size().x;
            painter.text(pos2(row.right() - 5.0, mid), Align2::RIGHT_CENTER, said, font.clone(), state_ink);
            let label = super::canvas::truncate(&t.label, row.width() - 10.0 - sw - 8.0, |s| painter.layout_no_wrap(s.into(), font.clone(), p.text).size().x);
            painter.text(pos2(x, mid), Align2::LEFT_CENTER, label, font.clone(), p.text);
            let track = Rect::from_min_size(pos2(x, mid + line / 2.0 + 6.0), vec2(row.width() - 10.0, 3.0));
            painter.rect_filled(track, 2.0, p.border);
            let pct = if t.total > 0 { t.done.min(t.total) as f32 / t.total as f32 } else if t.running { 0.0 } else { 1.0 };
            painter.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * pct, 3.0)), 2.0, bar);
            let mut ny = track.bottom() + 5.0;
            for l in wrap(&t.note, row.width() - 10.0) {
                painter.text(pos2(x, ny + line / 2.0), Align2::LEFT_CENTER, l, font.clone(), p.text_dim);
                ny += line;
            }
            y += row.height();
        }
        // Outside the box too (`inside: "#loading"`): its own click toggles.
        if resp.clicked_elsewhere() && ui.input(|i| i.pointer.interact_pos()).is_some_and(|q| !at.contains(q)) {
            self.open = false;
        }
    }
}

/// Of steps, not of time: a reading that does not know its size yet
/// weighs nothing until it does.
fn fraction(rows: &[Row]) -> (i64, i64) {
    rows.iter().filter(|t| t.total > 0).fold((0, 0), |(d, n), t| (d + t.done.min(t.total), n + t.total))
}

/// `count`.
fn count(t: &Row) -> String {
    if t.running {
        return if t.total > 1 { format!("{} / {}", t.done, t.total) } else { tr("running", "en cours").into() };
    }
    let bad = if t.failed > 0 { tr(format!(" · {} unreadable", t.failed), format!(" · {} illisible{}", t.failed, if t.failed > 1 { "s" } else { "" })) } else { String::new() };
    format!("{}{bad}", if t.total > 1 { format!("{} / {}", t.done, t.total) } else { tr("read", "lu").into() })

}

/// `duration`.
fn duration(ms: i64) -> String {
    if ms < 1000 {
        format!("{} ms", ms.max(0))
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{} min {:02} s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// A track and the part `share` of it, clockwise from `start` past the top.
#[allow(clippy::too_many_arguments)]
fn ring(painter: &egui::Painter, c: egui::Pos2, radius: f32, width: f32, track: Color32, arc: Color32, start: f32, share: f32) {
    painter.circle_stroke(c, radius, Stroke::new(width, track));
    if share <= 0.0 {
        return;
    }
    let from = -std::f32::consts::FRAC_PI_2 + start;
    let n = (48.0 * share).ceil().max(2.0) as usize;
    let pts: Vec<egui::Pos2> = (0..=n).map(|k| from + std::f32::consts::TAU * share * k as f32 / n as f32).map(|a| c + vec2(a.cos(), a.sin()) * radius).collect();
    // `stroke-linecap: round`.
    if share < 1.0 {
        for e in [pts[0], pts[pts.len() - 1]] {
            painter.circle_filled(e, width / 2.0, arc);
        }
    }
    painter.add(egui::Shape::line(pts, Stroke::new(width, arc)));
}
