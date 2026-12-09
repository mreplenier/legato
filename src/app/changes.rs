//! « Changes », as changes.js shows them: the cards painted born in
//! green and changed in amber (`changeStates`), and the list the island
//! turns into — the period, the activity in bars, who worked, and the
//! sessions on their rail under their days.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use chrono::TimeZone;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::Task;
use super::kit::{self, Item};
use super::motion::{self, Look};
use super::scenarios::paint;
use super::theme::{Palette, mono, sans};
use super::views::{Ask, Pop};
use crate::dss::timeline::ObjectChange;
use crate::ui::Server;
use crate::ui::changes::ChangesResponse;

/// `line-height: 1.45` at `--fs-xs` and `--fs-2xs`, `1.5` at `--fs-xs`.
const LINE: f32 = 12.0 * 1.45;
const LINE_2XS: f32 = 11.0 * 1.45;
const LINE_15: f32 = 12.0 * 1.5;
/// Past this many, a session shows its first objects and says how many more.
const SESSION_ROWS: usize = 5;
const PERIODS: [(i64, [&str; 2]); 3] = [(1, ["24 h", "24 h"]), (7, ["7 days", "7 jours"]), (30, ["30 days", "30 jours"])];

pub struct Changes {
    pub pop: Pop,
    read: Option<(Task<Result<ChangesResponse, String>>, bool)>,
    current: Option<ChangesResponse>,
    failed: Option<String>,
    states: HashMap<String, bool>,
    days: i64,
    /// The logins left out, kept across periods; a new project is a new
    /// flow, and so a new `Changes`.
    hide: HashSet<String>,
    /// The sessions opened past their first objects; a new read forgets them.
    expanded: HashSet<usize>,
    /// `.tl-session.flash`: which, since when.
    flash: Option<(usize, f64)>,
    /// A bar pressed: the session to bring to the top of the list, and
    /// where it was drawn.
    reveal: Option<usize>,
    reveal_at: Option<f32>,
    source: Option<(Server, String, String)>,
}

impl Default for Changes {
    fn default() -> Changes {
        Changes {
            pop: Pop::default(),
            read: None,
            current: None,
            failed: None,
            states: HashMap::new(),
            days: 7,
            hide: HashSet::new(),
            expanded: HashSet::new(),
            flash: None,
            reveal: None,
            reveal_at: None,
            source: None,
        }
    }
}

/// `KIND_WORDS` and `TYPE_WORDS`.
fn kind_word(k: &str) -> &str {
    match k {
        "created" => tr("created", "créé"),
        "changed" => tr("changed", "modifié"),
        "deleted" => tr("deleted", "supprimé"),
        _ => k,
    }
}

fn type_word(t: &str) -> String {
    match t {
        "DATASET" => "dataset".into(),
        "RECIPE" => "script".into(),
        "SCENARIO" => tr("scenario", "scénario").into(),
        "PROJECT" => tr("project", "projet").into(),
        "MANAGED_FOLDER" => tr("folder", "dossier").into(),
        "SAVED_MODEL" => tr("model", "modèle").into(),
        "JUPYTER_NOTEBOOK" => "notebook".into(),
        _ => t.to_lowercase(),
    }
}

/// A time of day, as `toLocaleTimeString("fr-FR")` gives it.
fn hm(ms: i64) -> String {
    chrono::Local.timestamp_millis_opt(ms).single().map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

impl Changes {
    pub fn on(&self) -> bool {
        self.current.is_some()
    }

    pub fn busy(&self) -> bool {
        self.read.as_ref().is_some_and(|r| !r.1)
    }

    /// For the reading box (`openOnAnswer` tracks it): out (`None`), or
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

    pub fn states(&self) -> Option<&HashMap<String, bool>> {
        self.current.as_ref().map(|_| &self.states).filter(|s| !s.is_empty())
    }

    fn period(&self) -> &'static str {
        PERIODS.iter().find(|p| p.0 == self.days).map_or(tr("7 days", "7 jours"), |p| tr(p.1[0], p.1[1]))
    }

    /// `#changes-title`.
    pub fn title(&self) -> String {
        let actions: usize = self.current.as_ref().map_or(0, |c| c.changes.sessions.iter().map(|s| s.count).sum());
        if actions > 0 {
            format!("{} · {} · {actions} action{}", tr("Changes", "Changements"), self.period(), if actions > 1 { "s" } else { "" })
        } else {
            format!("{} · {}", tr("Changes", "Changements"), self.period())
        }
    }

    /// `clearChanges`.
    pub fn clear(&mut self, now: f64) {
        self.read = None;
        self.current = None;
        self.states.clear();
        self.pop.set_open(false, now);
    }

    /// `loadChanges`: a new period keeps the old picture on the flow until
    /// its answer is in.
    pub fn load(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if self.busy() {
            return;
        }
        self.source = Some((server.clone(), instance.into(), project.into()));
        let (s, i, p, days) = (server.clone(), instance.to_string(), project.to_string(), self.days);
        let mut hide: Vec<String> = self.hide.iter().cloned().collect();
        hide.sort();
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.changes(&client, &p, days, hide).await.map_err(|e| format!("{e:#}"))
        });
        self.read = Some((task, self.pop.open));
    }

    fn reload(&mut self, ctx: &egui::Context) {
        if let Some((s, i, p)) = self.source.clone() {
            // A newer read replaces the one out.
            self.read = None;
            self.load(&s, ctx, &i, &p);
        }
    }

    fn poll(&mut self, now: f64) {
        let Some(got) = self.read.as_mut().and_then(|r| r.0.ready()).map(|g| std::mem::replace(g, Err(String::new()))) else { return };
        let was_open = self.read.take().is_some_and(|r| r.1);
        self.expanded.clear();
        self.flash = None;
        match got {
            Ok(c) => {
                self.states = c.changes.objects.iter().filter(|o| !o.r#ref.is_empty() && o.kind != "deleted").map(|o| (o.r#ref.clone(), o.kind == "created")).collect();
                self.current = Some(c);
                self.failed = None;
            }
            Err(e) => {
                self.current = None;
                self.states.clear();
                self.failed = Some(e);
            }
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
        let top = island.top() + 1.0;
        let outside = pop.show(ui, p, "changes-panel", island, items, full, |ui, r, y| self.content(ui, p, r, y, &mut asked));
        self.pop = pop;
        // `scrollIntoView` with `scroll-margin-top: 22px`, the session
        // flashing as it arrives.
        self.reveal = None;
        if let Some(at) = self.reveal_at.take() {
            self.pop.scroll += at - (top + 22.0);
            self.pop.scroll = self.pop.scroll.max(0.0);
        }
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
        let now = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();

        // `.jobs-head`.
        let mid = y + 2.0 + 10.0;
        painter.text(pos2(x + 4.0, mid), Align2::LEFT_CENTER, self.title(), sans(12.0, 500), p.text_dim);
        let cw = kit::tiny_width(&painter, p, tr("Clear", "Effacer"));
        if kit::tiny(ui, &painter, p, Rect::from_min_size(pos2(x + w - 4.0 - cw, y + 2.0), vec2(cw, 20.0)), ui.scope_id().with("changes-clear"), tr("Clear", "Effacer"), false) {
            self.clear(now);
        }
        y += 29.0;

        // `.changes-controls`: the period, lit at once on a press.
        let labels: Vec<&str> = PERIODS.iter().map(|p| tr(p.1[0], p.1[1])).collect();
        let pressed = PERIODS.iter().position(|p| p.0 == self.days);
        let (_, picked) = kit::seg(ui, &painter, p, pos2(x, y), ui.scope_id().with("changes-days"), &labels, pressed);
        if let Some(k) = picked.filter(|&k| Some(k) != pressed) {
            self.days = PERIODS[k].0;
            self.reload(&ctx);
        }
        y += 28.0 + 8.0;

        // The rest is the previous answer while a read is out: dimmed, and
        // out of reach (`.diff-panel[aria-busy]`).
        let busy = kit::fade(ui, ui.scope_id().with("changes-busy"), self.read.is_some() && self.current.is_some());
        let pic = motion::begin(ui, Look { opacity: 1.0 - 0.55 * busy, ..motion::STILL });
        let painter = ui.painter_at(r.shrink(1.0));
        let reach = self.read.is_none();
        let Some(c) = self.current.take() else {
            let text = match &self.failed {
                Some(e) if self.read.is_none() => tr(format!("Unreadable history: {e}"), format!("Historique illisible : {e}")),
                _ => tr("Reading the history…", "Lecture de l'historique…").into(),
            };
            y += paint(&painter, pos2(x, y), w, &[(text, sans(12.0, 400), p.text_faint)], LINE_15);
            motion::end(ui, pic);
            return y;
        };
        let who = |login: &str| c.changes.people.get(login).cloned().unwrap_or_else(|| login.to_string());

        // `renderStrip`: a bar per hour or day, hatched where the history
        // does not reach.
        let bs = &c.changes.buckets;
        if !bs.is_empty() {
            let max = bs.iter().map(|b| b.count).max().unwrap_or(0).max(1);
            let n = bs.len() as f32;
            let bw = (w - 2.0 * (n - 1.0)) / n;
            let floor = y + 31.0;
            for (k, b) in bs.iter().enumerate() {
                let bx = x + k as f32 * (bw + 2.0);
                if b.unread {
                    let br = Rect::from_min_max(pos2(bx, y), pos2(bx + bw, floor));
                    let hatch = painter.with_clip_rect(br.intersect(painter.clip_rect()));
                    let mut d = -31.0;
                    while d < bw {
                        hatch.line_segment([pos2(bx + d, floor), pos2(bx + d + 31.0, y)], Stroke::new(1.0, p.border_strong));
                        d += 4.0 * std::f32::consts::SQRT_2;
                    }
                    continue;
                }
                if b.count == 0 {
                    continue;
                }
                // Never under a fifth of the strip.
                let h = ((b.count as f32 / max as f32) * 100.0).round().max(20.0) / 100.0 * 31.0;
                let br = Rect::from_min_max(pos2(bx, floor - h), pos2(bx + bw, floor));
                let resp = ui.interact(br, ui.scope_id().with(("tl-bar", k)), Sense::click());
                let hov = kit::hover(ui, &resp);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                painter.rect_filled(br, egui::CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, kit::mix(p.text_faint, p.accent, hov));
                // A bar brings the list to the newest session that ended in it.
                if resp.clicked() && reach {
                    if let Some(i) = c.changes.sessions.iter().position(|s| s.end >= b.start && s.end < b.end) {
                        self.flash = Some((i, now));
                        self.reveal = Some(i);
                    }
                }
            }
            painter.hline(x..=x + w, floor + 0.5, Stroke::new(1.0, p.border));
            let left = if self.days == 1 { hm(bs[0].start) } else { bs[0].label.clone() };
            let ay = floor + 1.0 + 3.0 + LINE_2XS / 2.0;
            painter.text(pos2(x, ay), Align2::LEFT_CENTER, left, sans(11.0, 400), p.text_faint);
            painter.text(pos2(x + w, ay), Align2::RIGHT_CENTER, tr("now", "maintenant"), sans(11.0, 400), p.text_faint);
            y = floor + 1.0 + 3.0 + LINE_2XS + 8.0;
        }

        // `renderPeople`: a chip each, a click turning one off or back on.
        if !c.changes.contributors.is_empty() {
            let (mut cx, mut cy) = (x, y);
            for person in &c.changes.contributors {
                let mine = person.login == c.me;
                let name = if mine { tr("You", "Vous").to_string() } else { who(&person.login) };
                let count = person.count.to_string();
                let nw = painter.layout_no_wrap(name.clone(), sans(12.0, 400), p.text).size().x;
                let ccw = painter.layout_no_wrap(count.clone(), sans(12.0, 400), p.text).size().x;
                let cw = 1.0 + 2.0 + 18.0 + 5.0 + nw + 5.0 + ccw + 8.0 + 1.0;
                if cx + cw > x + w && cx > x {
                    cx = x;
                    cy += 24.0 + 4.0;
                }
                let chip = Rect::from_min_size(pos2(cx, cy), vec2(cw, 24.0));
                let resp = ui.interact(chip, ui.scope_id().with(("tl-person", &person.login)), Sense::click());
                let hov = kit::hover(ui, &resp);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let off = self.hide.contains(&person.login);
                let a = kit::mix_f(1.0, 0.55, kit::fade(ui, resp.id.with("off"), off));
                painter.rect_filled(chip, 12.0, p.bg_hover.gamma_multiply(hov * a));
                painter.rect_stroke(chip, 12.0, Stroke::new(1.0, p.border.gamma_multiply(a)), egui::StrokeKind::Inside);
                avatar(&painter, p, pos2(chip.left() + 3.0 + 9.0, chip.center().y), 9.0, 8.5, &initials(&who(&person.login)), mine, false, a);
                let nx = chip.left() + 3.0 + 18.0 + 5.0;
                let ink = kit::mix(p.text_dim, p.text, hov).gamma_multiply(a);
                painter.text(pos2(nx, chip.center().y), Align2::LEFT_CENTER, &name, sans(12.0, 400), ink);
                if off {
                    painter.hline(nx..=nx + nw, chip.center().y + 0.5, Stroke::new(1.0, ink));
                }
                painter.text(pos2(nx + nw + 5.0, chip.center().y), Align2::LEFT_CENTER, &count, sans(12.0, 400), p.text_faint.gamma_multiply(a));
                if resp.clicked() && reach {
                    if !self.hide.remove(&person.login) {
                        self.hide.insert(person.login.clone());
                    }
                    self.reload(&ctx);
                }
                cx += cw + 4.0;
            }
            y = cy + 24.0 + 8.0;
        }

        // `#changes-note`: never folded.
        let mut notes = vec![];
        if !c.changes.note.is_empty() {
            notes.push(c.changes.note.clone());
        }
        if !c.me_unread.is_empty() {
            notes.push(tr(format!("Impossible to know which ones are yours: {}.", c.me_unread), format!("Impossible de savoir lesquels sont les vôtres : {}.", c.me_unread)));
        }
        if c.changes.skipped > 0 {
            let s = if c.changes.skipped > 1 { "s" } else { "" };
            notes.push(tr(format!("{} action{s} without a named object, not counted.", c.changes.skipped), format!("{} action{s} sans objet nommé, non comptée{s}.", c.changes.skipped)));
        }
        if !notes.is_empty() {
            let color = if c.changes.partial { p.warn } else { p.text_faint };
            y += paint(&painter, pos2(x, y), w, &[(notes.join(" "), sans(12.0, 400), color)], LINE) + 8.0;
        }

        // `.tl`: the sessions on their rail, under their days.
        let sessions = &c.changes.sessions;
        if sessions.is_empty() {
            let text = if !self.hide.is_empty() && !c.changes.contributors.is_empty() {
                tr(format!("Nothing from the people kept in {}.", self.period()), format!("Rien de la part des personnes retenues en {}.", self.period()))
            } else {
                tr(format!("Nothing changed in {}.", self.period()), format!("Rien n'a changé en {}.", self.period()))
            };
            y += paint(&painter, pos2(x, y), w, &[(text, sans(12.0, 400), p.text_faint)], LINE_15);
            self.current = Some(c);
            motion::end(ui, pic);
            return y;
        }
        let list_top = y;
        let rail = painter.add(Shape::Noop);
        let mut days: Vec<(f32, &str, bool)> = vec![];
        let mut day = None;
        for (i, s) in sessions.iter().enumerate() {
            if day != Some(&s.day) {
                let first = day.is_none();
                day = Some(&s.day);
                days.push((y, &s.day, first));
                y += if first { 2.0 } else { 8.0 } + LINE_2XS + 4.0;
            }
            let top = y;
            let objs = &s.objects;
            let folded = objs.len() > SESSION_ROWS + 1 && !self.expanded.contains(&i);
            let rows = if folded { SESSION_ROWS } else { objs.len() };
            let h = 4.0 + 22.0 + 2.0 + 24.0 * rows as f32 + if folded { 22.0 } else { 0.0 } + 6.0;
            // `tl-flash`: from the accent's wash, over 900 ms.
            if let Some((_, since)) = self.flash.filter(|f| f.0 == i) {
                let t = kit::progress(ui, now, since, 0.0, 0.9, kit::ease);
                if t >= 1.0 {
                    self.flash = None;
                }
                painter.rect_filled(Rect::from_min_size(pos2(x, top), vec2(w, h)), kit::RADIUS_SM, p.accent_soft.gamma_multiply(1.0 - t));
            }
            let mine = s.user == c.me;
            let head = top + 4.0 + 11.0;
            let name = if mine { format!("{} (vous)", who(&s.user)) } else { who(&s.user) };
            avatar(&painter, p, pos2(x + 11.0, head), 11.0, 9.0, &initials(&who(&s.user)), mine, true, 1.0);
            let when = if hm(s.start) == hm(s.end) { hm(s.start) } else { format!("{} – {}", hm(s.start), hm(s.end)) };
            let g = painter.layout_no_wrap(when, sans(11.0, 400), p.text_faint);
            let ww = g.size().x;
            painter.galley(pos2(x + w - 4.0 - ww, head - g.size().y / 2.0), g, p.text_faint);
            let font = sans(12.0, 550);
            let name = super::canvas::truncate(&name, w - 30.0 - 8.0 - ww - 4.0, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
            painter.text(pos2(x + 30.0, head), Align2::LEFT_CENTER, name, font, p.text);
            let mut oy = top + 4.0 + 22.0 + 2.0;
            for (k, o) in objs.iter().take(rows).enumerate() {
                let row = Rect::from_min_size(pos2(x + 26.0, oy), vec2(w - 26.0, 24.0));
                if let Some(a) = object(ui, &painter, p, row, o, (i, k), reach) {
                    *asked = Some(a);
                }
                oy += 24.0;
            }
            if folded {
                let more = objs.len() - SESSION_ROWS;
                let text = tr(format!("+ {more} more"), format!("+ {more} autre{}", if more > 1 { "s" } else { "" }));
                let mw = kit::tiny_width(&painter, p, &text);
                if kit::tiny(ui, &painter, p, Rect::from_min_size(pos2(x + 26.0, oy + 2.0), vec2(mw, 20.0)), ui.scope_id().with(("tl-more", i)), &text, false) && reach {
                    self.expanded.insert(i);
                }
            }
            if self.reveal == Some(i) {
                self.reveal_at = Some(top);
            }
            y = top + h;
        }
        // The rail, down the left, behind the avatars and their rings.
        painter.set(rail, Shape::line_segment([pos2(x + 11.0, list_top + 6.0), pos2(x + 11.0, y - 6.0)], Stroke::new(1.0, p.border_strong)));
        // `.tl-day`: sticky, its 8 px over the panel's padding.
        let stick = r.top() + 1.0;
        let held = days.iter().rposition(|d| d.0 < stick);
        for (k, &(dy, label, first)) in days.iter().enumerate() {
            let pad = if first { 2.0 } else { 8.0 };
            let h = pad + LINE_2XS + 4.0;
            let next = days.get(k + 1).map_or(y, |d| d.0);
            let at = if Some(k) == held { stick.min(next - h).max(dy) } else { dy };
            painter.rect_filled(Rect::from_min_size(pos2(x, at), vec2(w, h)), 0.0, p.bg_panel);
            let job = egui::text::LayoutJob::single_section(label.to_uppercase(), egui::TextFormat { font_id: sans(11.0, 550), color: p.text_faint, extra_letter_spacing: 0.03 * 11.0, ..Default::default() });
            let g = painter.layout_job(job);
            painter.galley(pos2(x + 30.0, at + pad + LINE_2XS / 2.0 - g.size().y / 2.0), g, p.text_faint);
        }
        self.current = Some(c);
        motion::end(ui, pic);
        y
    }
}

/// `avatar`: a person's initials — two words of a name, or a login's two
/// first letters.
fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-')).filter(|w| !w.is_empty()).collect();
    let s: String = if words.len() > 1 { words[0].chars().take(1).chain(words[1].chars().take(1)).collect() } else { name.chars().take(2).collect() };
    s.to_uppercase()
}

/// `.tl-avatar`: a disc, the panel's ring around it on the rail.
#[allow(clippy::too_many_arguments)]
fn avatar(painter: &egui::Painter, p: &Palette, c: Pos2, r: f32, size: f32, text: &str, mine: bool, ring: bool, a: f32) {
    if ring {
        painter.circle_filled(c, r + 3.0, p.bg_panel);
        painter.circle_filled(c, r, p.bg_panel);
    }
    let (bg, ink) = if mine { (p.accent_soft, p.accent) } else { (p.bg_active, p.text_dim) };
    painter.circle_filled(c, r, bg.gamma_multiply(a));
    let job = egui::text::LayoutJob::single_section(text.into(), egui::TextFormat { font_id: sans(size, 600), color: ink.gamma_multiply(a), extra_letter_spacing: 0.02 * size, ..Default::default() });
    let g = painter.layout_job(job);
    painter.galley(c - g.size() / 2.0, g, ink.gamma_multiply(a));
}

/// `object`: one row of a session — the mark, the name, what happened,
/// and « History » in the status's place under the pointer.
fn object(ui: &mut Ui, painter: &egui::Painter, p: &Palette, row: Rect, o: &ObjectChange, key: (usize, usize), reach: bool) -> Option<Ask> {
    let scenario = o.r#type == "SCENARIO" && o.kind != "deleted";
    let clickable = !o.r#ref.is_empty() || scenario;
    let history = (!o.r#ref.is_empty() && (o.r#type == "RECIPE" || o.r#type == "DATASET")) || scenario;
    let resp = ui.interact(row, ui.scope_id().with(("tl-obj", key)), Sense::click());
    let hovered = resp.hovered() && reach;
    if hovered && clickable {
        painter.rect_filled(row, kit::RADIUS_SM, p.bg_hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let mid = row.center().y;
    let dot = pos2(row.left() + 4.0 + 3.5, mid);
    match o.kind.as_str() {
        "created" => painter.circle_filled(dot, 3.5, p.ok),
        "changed" => painter.circle_filled(dot, 3.5, p.warn),
        "deleted" => painter.circle_stroke(dot, 3.0, Stroke::new(1.0, p.text_faint)),
        _ => painter.circle_filled(dot, 3.5, p.text_faint),
    };
    let where_ = if o.gone {
        tr(" · deleted since", " · supprimé depuis")
    } else if clickable || o.kind == "deleted" {
        ""
    } else {
        tr(" · not on the flow", " · pas sur le flow")
    };
    let count = if o.count > 1 { format!(" ×{}", o.count) } else { String::new() };
    let status = format!("{} {}{count}{where_}", type_word(&o.r#type), kind_word(&o.kind));
    let mut asked = None;
    let right = row.right() - 4.0;
    let used = if hovered && history {
        let hw = kit::tiny_width(painter, p, tr("History", "Historique"));
        let b = Rect::from_min_size(pos2(right - hw, mid - 10.0), vec2(hw, 20.0));
        if kit::tiny(ui, painter, p, b, ui.scope_id().with(("tl-hist", key)), tr("History", "Historique"), false) {
            asked = Some(if scenario { Ask::Scenario { id: o.id.clone(), history: true } } else { Ask::History(o.r#ref.clone()) });
        }
        hw
    } else {
        let g = painter.layout_no_wrap(status, sans(11.0, 400), p.text_faint);
        let sw = g.size().x;
        painter.galley(pos2(right - sw, mid - g.size().y / 2.0), g, p.text_faint);
        sw
    };
    let deleted = o.kind == "deleted";
    let font = mono(12.0, 400);
    let nx = row.left() + 4.0 + 7.0 + 7.0;
    let ink = if deleted { p.text_dim } else { p.text };
    let name = super::canvas::truncate(&o.name, right - used - 7.0 - nx, |t| painter.layout_no_wrap(t.into(), font.clone(), ink).size().x);
    let g = painter.layout_no_wrap(name, font, ink);
    let nw = g.size().x;
    painter.galley(pos2(nx, mid - 1.0 - g.size().y / 2.0), g, ink);
    if deleted {
        painter.hline(nx..=nx + nw, mid + 0.5, Stroke::new(1.0, ink));
    }
    if asked.is_none() && resp.clicked() && reach && clickable {
        asked = Some(if scenario { Ask::Scenario { id: o.id.clone(), history: false } } else { Ask::Pick(o.r#ref.clone()) });
    }
    asked
}
