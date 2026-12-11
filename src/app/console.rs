//! The SQL console, as sqlconsole.js and app.css's `.console` have it: a
//! query typed by hand and sent to Snowflake, in a panel that rises from the
//! bottom of the canvas above the dock and stops where the right-hand panel
//! starts. What it sends and what comes back are the recipe editor's — the
//! code field with its lint and completion (editor::Assist), the press and
//! its two questions, the result sheet (run.rs) — so this is the part that is
//! not shared: where the text comes from, which connection scopes the
//! completion, and what is kept between two openings (in ui.json, under the
//! page's own keys).

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::Task;
use super::code::{self, CodeField};
use super::editor::{Assist, foot_button, icon_button};
use super::kit;
use super::motion::{self, Look, STILL};
use super::run::{self, Answer, Run};
use super::theme::{Palette, mono, sans};
use crate::dss::sqllint::LintContext;
use crate::ui::Server;
use crate::ui::run::{ConsoleResponse, ConsoleTable};

/// What is kept between two openings, under the page's keys.
const DRAFT: &str = "legato.consoleDraft";
const HISTORY: &str = "legato.consoleHistory";
const LAYOUT: &str = "legato.consoleLayout";
const HEIGHT: &str = "legato.consoleH";
const RUN_H: &str = "legato.consoleRunH";
const RUN_W: &str = "legato.consoleRunW";
/// Bounds, because prefs are stamped into every page. A text over the bound
/// is not cut — a query with its tail missing is a different query — it is
/// not kept, and that is said.
const MAX_ENTRIES: usize = 25;
const MAX_ENTRY: usize = 8000;
const MAX_DRAFT: usize = 50000;
fn placeholder() -> &'static str {
    tr("SELECT …   (Ctrl+Enter to run, the selection alone if there is one)", "SELECT …   (Ctrl+Entrée pour exécuter, la sélection seule si elle existe)")
}

/// A query of the history, as the page writes it.
#[derive(Serialize, Deserialize)]
struct Entry {
    sql: String,
    #[serde(default)]
    connection: String,
    /// When, in milliseconds since the epoch.
    #[serde(default)]
    at: i64,
    /// Sent, rather than kept because it was about to be replaced.
    #[serde(default)]
    ran: bool,
}

pub(crate) struct Console {
    /// Up, or on its way down, and since when.
    pub open: bool,
    since: f64,
    /// What the server says the console can do, and a read of it.
    info: Option<ConsoleResponse>,
    reading: Option<Task<Result<ConsoleResponse, String>>>,
    /// A dataset's table asked for, by name.
    table: Option<(String, Task<Result<ConsoleTable, String>>)>,
    field: CodeField,
    assist: Assist,
    run: Run,
    /// The text the last press sent — the one an armed press sends again —
    /// and the field as it was then, with where in it the text started: a
    /// refusal's marks are about that text alone.
    pinned: (String, String, usize),
    ran_at: f64,
    history: Vec<Entry>,
    hist_open: bool,
    hist_scroll: f32,
    conn_menu: bool,
    note: (String, bool),
    /// The heights and the width as pulled.
    height: Option<f32>,
    run_h: Option<f32>,
    run_w: Option<f32>,
    /// The draft is kept once the typing has paused 600 ms.
    draft_due: Option<f64>,
    /// `--console-r`, moving over --dur: from, to, since.
    right: (f32, f32, f64),
}

/// What the console asks of the flow.
pub(crate) enum Ask {
    /// « Open the settings ».
    Settings,
}

impl Console {
    pub fn new(server: &Server) -> Console {
        let prefs = server.prefs.snapshot();
        let px = |k: &str| prefs.get(k).and_then(|v| v.parse().ok()).filter(|v: &f32| *v > 0.0);
        // `readHistory`: what is not an entry with its text is left out.
        let history = prefs
            .get(HISTORY)
            .and_then(|h| serde_json::from_str::<Vec<serde_json::Value>>(h).ok())
            .map(|l| l.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
            .unwrap_or_default();
        // The draft back with the caret after it, as a text area given a value.
        let mut field = CodeField::new(prefs.get(DRAFT).cloned().unwrap_or_default(), false);
        let end = field.text.len();
        field.reveal(end..end);
        Console {
            open: false,
            since: f64::NEG_INFINITY,
            info: None,
            reading: None,
            table: None,
            field,
            assist: Assist::default(),
            run: Run::beside(prefs.get(LAYOUT).is_some_and(|v| v == "side")),
            pinned: Default::default(),
            ran_at: 0.0,
            history,
            hist_open: false,
            hist_scroll: 0.0,
            conn_menu: false,
            note: (String::new(), false),
            height: px(HEIGHT),
            run_h: px(RUN_H),
            run_w: px(RUN_W),
            draft_due: None,
            right: (10.0, 10.0, f64::NEG_INFINITY),
        }
    }

    pub fn toggle(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if self.open {
            self.close(server, ctx.input(|i| i.time));
        } else {
            self.raise(server, ctx, instance, project, None);
        }
    }

    /// `openConsole`: up, its field focused, and what it can do read again
    /// when it was down or a connection is asked for.
    fn raise(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, connection: Option<String>) {
        let was_down = !self.open;
        if was_down {
            self.open = true;
            self.since = ctx.input(|i| i.time);
            self.assist.linted = None;
        }
        self.field.focus = true;
        if was_down || connection.is_some() {
            let want = connection.or_else(|| self.info.as_ref().map(|i| i.connection.clone())).unwrap_or_default();
            let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
            self.reading = Some(Task::spawn(ctx, async move { s.console(&i, &p, &want).await }));
        }
    }

    /// `closeConsole`: it leaves the way it came, the draft kept.
    pub fn close(&mut self, server: &Server, now: f64) {
        if self.open {
            self.open = false;
            self.since = now;
            self.hist_open = false;
            self.conn_menu = false;
            self.assist.completion = None;
            self.flush_draft(server);
        }
    }

    /// `queryTable`: the console on a dataset's table, or open all the same
    /// with the reason it cannot name one.
    pub fn query_table(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, name: &str) {
        let (s, i, p, n) = (server.clone(), instance.to_string(), project.to_string(), name.to_string());
        self.table = Some((name.into(), Task::spawn(ctx, async move { s.console_table(&i, &p, &n).await.map_err(|(_, e)| e.said()) })));
    }

    /// Escape, when nothing is typed in: the history, then the result, then
    /// the panel. True when it took the key.
    pub fn escape(&mut self, server: &Server, now: f64) -> bool {
        if !self.open {
            return false;
        }
        if std::mem::take(&mut self.hist_open) || self.run.escape(now) {
            self.field.focus = true;
        } else {
            self.close(server, now);
        }
        true
    }

    /// `consoleInset`: how much of the canvas's bottom it covers, for
    /// framing.
    pub fn inset(&self, full: Rect) -> f32 {
        if self.open { 50.0 + self.panel_h(full) + 6.0 } else { 0.0 }
    }

    /// `.console`'s height: as pulled, else min(56vh, 560), at least 200 and
    /// leaving the top bar and 70 px.
    fn panel_h(&self, full: Rect) -> f32 {
        self.height.unwrap_or((0.56 * full.height()).min(560.0)).min(full.height() - kit::TOPBAR_H - 70.0).max(200.0)
    }

    fn ready(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.ready)
    }

    /// Nothing to run or to format for: said by the server, not while it is
    /// asked.
    fn off(&self) -> bool {
        self.info.as_ref().is_some_and(|i| !i.ready)
    }

    fn connection(&self) -> String {
        self.info.as_ref().map(|i| i.connection.clone()).unwrap_or_default()
    }

    /// The panel, `covered` short of the right edge (the slot on the right).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, full: Rect, covered: f32, instance: &str, project: &str) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        self.answers(server, ui.ctx(), instance, project);
        if self.draft_due.is_some_and(|t| now >= t) {
            self.flush_draft(server);
        } else if let Some(t) = self.draft_due {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(t - now));
        }
        // `console-up` and `console-down`: 14 px and transparent to in place,
        // and back, over --dur-morph, through 8 px of blur.
        let t = kit::ease_morph(((now - self.since) as f32 / kit::DUR_MORPH).clamp(0.0, 1.0));
        if t < 1.0 {
            ui.ctx().request_repaint();
        } else if !self.open {
            return None;
        }
        let shown = if self.open { t } else { 1.0 - t };
        // `transition: right var(--dur)`.
        let to = covered.max(10.0);
        let (from, was, at) = self.right;
        let moved = kit::ease(((now - at) as f32 / kit::dur()).clamp(0.0, 1.0));
        if to != was {
            self.right = (kit::mix_f(from, was, moved), to, now);
        }
        let (from, to, at) = self.right;
        let moved = kit::progress(ui, now, at, 0.0, kit::dur(), kit::ease);
        let right = kit::mix_f(from, to, moved);
        let h = self.panel_h(full);
        let panel = Rect::from_min_max(pos2(full.left() + 10.0, full.bottom() - 50.0 - h), pos2(full.right() - right, full.bottom() - 50.0));
        let mut asked = None;
        ui.push_id("console", |ui| {
            let pic = motion::begin(ui, Look { opacity: shown, shift: vec2(0.0, 14.0 * (1.0 - shown)), blur: motion::into(shown), ..STILL });
            asked = self.panel(ui, server, p, full, panel, instance, project);
            motion::end(ui, pic);
        });
        asked
    }

    /// What the reads came back with.
    fn answers(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if let Some(got) = self.reading.as_mut().and_then(|t| t.ready()) {
            let info = match std::mem::replace(got, Err(String::new())) {
                Ok(i) => i,
                Err(why) => ConsoleResponse { why, ..Default::default() },
            };
            self.reading = None;
            // What could not be read is said where the person is looking.
            if info.ready && !info.notes.is_empty() && self.run.answer.is_none() {
                self.note = (info.notes.join(" "), true);
            }
            self.assist.inputs = info.inputs.clone();
            self.assist.vars = info.known.clone();
            self.assist.linted = None;
            self.info = Some(info);
        }
        if let Some((name, task)) = &mut self.table
            && let Some(got) = task.ready()
        {
            let (name, got) = (name.clone(), std::mem::replace(got, Err(String::new())));
            self.table = None;
            match got {
                Ok(t) => {
                    self.set_text(server, t.sql, true);
                    self.raise(server, ctx, instance, project, Some(t.connection));
                    self.note = (tr(format!("The table of {name}."), format!("Table de {name}.")), false);
                }
                Err(e) => {
                    self.raise(server, ctx, instance, project, None);
                    self.note = (e, true);
                }
            }
        }
        let (s, i, pr, c, sql) = (server.clone(), instance.to_string(), project.to_string(), self.connection(), self.pinned.0.clone());
        let send = move |_, unbounded, writes| async move { s.run_console(&i, &pr, &c, &sql, unbounded, writes).await.map_err(|(_, e)| run::refused(e)) };
        let Some(note) = self.run.tick(ctx, false, false, &self.pinned.0, send) else { return };
        self.note = note;
        // It ran — rows or a failure — so it is worth finding again. A
        // question asked instead of running is not: nothing was sent.
        let sent = match &self.run.answer {
            Some((Answer::Ran(r), of)) if r.result.is_some() => Some(of.clone()),
            Some((Answer::Failed { .. }, of)) => Some(of.clone()),
            _ => None,
        };
        if let Some(of) = sent {
            let c = self.connection();
            self.remember(server, &of, &c, true);
        }
        // `placeError`: the marks of a refused run, about the text sent,
        // which started `from` into the field as it was then.
        if let Some((Answer::Failed { error, place: Some(place) }, of)) = &self.run.answer {
            let (value, from) = (&self.pinned.1, self.pinned.2);
            let marks = place
                .marks
                .iter()
                .map(|m| code::Mark { from: from + code::byte_of_utf16(of, m.from), to: from + code::byte_of_utf16(of, m.to), level: 2, blank: false, rule: tr("refused by the database", "refusé par la base").into(), message: error.clone() })
                .collect();
            self.assist.run_marks = Some((value.clone(), marks));
            self.assist.linted = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn panel(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, full: Rect, panel: Rect, instance: &str, project: &str) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        let mut asked = None;
        if !self.open {
            ui.memory_mut(|m| m.surrender_focus(ui.make_persistent_id("code-field")));
        }
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.scope_id().with("panel"), Sense::click_and_drag());

        // `.console-grip`: its top edge pulls it, 200 at least.
        let max_h = full.height() - kit::TOPBAR_H - 70.0;
        let grip = run::grip(ui, p, panel, false, ui.scope_id().with("grip"));
        if grip.double_clicked() {
            self.height = None;
            let _ = server.prefs.set(HEIGHT, None);
        } else if grip.dragged()
            && let Some(at) = grip.interact_pointer_pos()
        {
            self.height = Some((panel.bottom() - at.y).clamp(200.0, max_h.max(200.0)));
        }
        if grip.drag_stopped() {
            let _ = server.prefs.set(HEIGHT, Some(format!("{}", panel.height().round())));
        }

        // `.editor-head.console-head`: the badge, "Console", the connection
        // when there is a choice, who the text runs as, the cross.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(panel.width() - 2.0, 44.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let row = head.top() + 10.0 + 12.0;
        let badge = kit::Badge { text: "SQL".into(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let mut x = head.left() + 12.0;
        let name_at = pos2(x + badge.width(&painter) + 9.0, row);
        let named = kit::Head { badge: Some((pos2(x, row), badge)), name: (name_at, vec!["Console".into()], 13.0, p.text, 0.0) };
        named.paint(&painter);
        x = name_at.x + named.name_width(&painter) + 9.0;
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if icon_button(ui, &painter, p, close, "console-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            self.close(server, now);
        }
        // One connection is not a choice: it is named beside instead.
        let choice = self.info.as_ref().filter(|i| i.ready && i.connections.len() > 1).map(|i| (i.connections.clone(), i.connection.clone()));
        if let Some((conns, current)) = choice {
            let names: Vec<&str> = conns.iter().map(String::as_str).collect();
            let w = kit::select_width(&painter, p, &names, 9.0);
            let r = Rect::from_min_size(pos2(x, row - 13.5), vec2(w, 27.0));
            if kit::select(ui, &painter, p, r, ui.scope_id().with("conn"), &current, 9.0).clicked() {
                self.conn_menu = !self.conn_menu;
            }
            x = r.right() + 9.0;
            if self.conn_menu {
                let entries: Vec<kit::Entry> = conns.iter().map(kit::Entry::item).collect();
                match kit::menu(ui, p, ui.scope_id().with("conn-menu"), pos2(r.left(), r.bottom() + 4.0), &entries) {
                    Some(Some(k)) => {
                        self.conn_menu = false;
                        self.raise(server, ui.ctx(), instance, project, Some(conns[k].clone()));
                    }
                    Some(None) => self.conn_menu = false,
                    None => {}
                }
            }
        }
        if let Some(info) = self.info.as_ref().filter(|i| i.ready) {
            let bits: Vec<&str> = [if info.connections.len() < 2 { info.connection.as_str() } else { "" }, &info.role, &info.warehouse].into_iter().filter(|b| !b.is_empty()).collect();
            let who = if bits.is_empty() { info.account.clone() } else { bits.join(" · ") };
            let font = sans(12.0, 400);
            let room = close.left() - 9.0 - x;
            let who = super::canvas::truncate(&who, room, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text_faint).size().x);
            let g = painter.layout_no_wrap(who, font, p.text_faint);
            let r = Rect::from_min_size(pos2(close.left() - 9.0 - g.size().x, row - g.size().y / 2.0), g.size());
            painter.galley(r.min, g, p.text_faint);
            let db = tr("database", "base");
            let base = if info.database.is_empty() { String::new() } else if info.schema.is_empty() { format!(" · {db} {}", info.database) } else { format!(" · {db} {}.{}", info.database, info.schema) };
            let (account, role, warehouse) = (
                &info.account,
                if info.role.is_empty() { tr("the token's default", "par défaut du jeton") } else { &info.role },
                if info.warehouse.is_empty() { tr("default", "par défaut") } else { &info.warehouse },
            );
            let tip = tr(
                format!("Account {account} · role {role} · warehouse {warehouse}{base}\nRows are read with the token's rights, not the DSS connection's.\nEach run opens its own session: a USE does not survive to the next."),
                format!("Compte {account} · rôle {role} · entrepôt {warehouse}{base}\nLes lignes sont lues avec les droits du jeton, pas ceux de la connexion DSS.\nChaque exécution ouvre sa propre session : un USE ne survit pas à la suivante."),
            );
            ui.interact(r, ui.scope_id().with("who"), Sense::hover()).on_hover_text(tip);
        }

        // `.editor-foot`: the note, then History, Format, Result and
        // Run — the two that need a Snowflake not there without one. Each
        // action: what it does, and its words.
        let mut actions: Vec<(&str, &str)> = vec![("history", tr("History", "Historique"))];
        if !self.off() {
            actions.push(("format", tr("Format", "Formater")));
        }
        if self.run.answer.is_some() && !self.run.shown {
            actions.push(("result", tr("Result", "Résultat")));
        }
        if !self.off() {
            actions.push(("run", self.run.label()));
        }
        let widths: Vec<f32> = actions.iter().map(|(_, l)| painter.layout_no_wrap(l.to_string(), sans(13.0, 450), p.text).size().x + 20.0).collect();
        let acts_w = widths.iter().sum::<f32>() + 6.0 * (widths.len() as f32 - 1.0);
        let inner = panel.width() - 2.0 - 20.0;
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&self.note.0), egui::TextFormat { font_id: sans(12.0, 400), color: note_color, line_height: Some(12.0 * 1.4), extra_letter_spacing: kit::TRACK, ..Default::default() });
        job.wrap.max_width = inner - acts_w - 10.0;
        let note = painter.layout_job(job);
        let content = note.size().y.max(27.0);
        let foot = Rect::from_min_max(pos2(panel.left() + 1.0, panel.bottom() - 1.0 - 9.0 - content - 9.0), panel.max - vec2(1.0, 1.0));
        painter.hline(panel.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
        painter.galley(pos2(foot.left() + 10.0, foot.center().y - note.size().y / 2.0), note, note_color);
        let mut ax = foot.right() - 10.0;
        let mut hist_at = Rect::NOTHING;
        for ((key, label), w) in actions.iter().zip(&widths).rev() {
            let r = Rect::from_min_size(pos2(ax - w, foot.center().y - 13.5), vec2(*w, 27.0));
            ax = r.left() - 6.0;
            let armed = *key == "run" && self.run.armed();
            if *key == "history" {
                hist_at = r;
            }
            if foot_button(ui, &painter, p, r, ui.scope_id().with(("act", *key)), label, false, armed, false) {
                match *key {
                    "history" => {
                        self.hist_open = !self.hist_open;
                        self.hist_scroll = 0.0;
                    }
                    "format" => self.format(server),
                    "result" => {
                        self.run.show(now);
                        if let Some(n) = self.run.note() {
                            self.note = n;
                        }
                    }
                    _ => self.press(now),
                }
            }
        }

        let work = Rect::from_min_max(pos2(panel.left() + 1.0, head.bottom() + 1.0), pos2(panel.right() - 1.0, foot.top() - 1.0));
        if let Some(info) = self.info.as_ref().filter(|i| !i.ready) {
            // `.console-off`: what it cannot do, said in the middle and never
            // folded, with the way to the settings.
            let why = info.why.clone();
            let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&why), egui::TextFormat { font_id: sans(13.0, 400), color: p.warn, line_height: Some(13.0 * 1.5), extra_letter_spacing: kit::TRACK, ..Default::default() });
            job.wrap.max_width = 520.0f32.min(work.width() - 32.0);
            job.halign = egui::Align::Center;
            let g = painter.layout_job(job);
            let label = tr("Open the settings", "Ouvrir les réglages");
            let bw = painter.layout_no_wrap(label.into(), sans(13.0, 450), p.text).size().x + 20.0;
            let top = work.center().y - (g.size().y + 10.0 + 27.0) / 2.0;
            let gh = g.size().y;
            painter.galley(pos2(work.center().x, top), g, p.warn);
            let r = Rect::from_min_size(pos2(work.center().x - bw / 2.0, top + gh + 10.0), vec2(bw, 27.0));
            if foot_button(ui, &painter, p, r, ui.scope_id().with("settings"), label, false, false, false) {
                asked = Some(Ask::Settings);
            }
        } else {
            self.body(ui, server, p, work, now);
        }
        if self.hist_open {
            self.history_pop(ui, server, p, panel, hist_at);
        }
        asked
    }

    /// `.console-body.sheet-work`: the code, and the result under it (66 %
    /// unless pulled, the code keeping 90) or beside it (half, 240 either
    /// side at least), moving between the two as the editor's does.
    fn body(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, work: Rect, now: f64) {
        let (side, open) = self.run.layout(now);
        let (ww, wh) = (work.width(), work.height());
        let sheet_h = self.run_h.unwrap_or(0.66 * wh).min(wh - 90.0).max(0.0);
        let sheet_w = self.run_w.unwrap_or(0.5 * ww).min(ww - 240.0).max(240.0);
        if (side > 0.0 && side < 1.0) || (open > 0.0 && open < 1.0) {
            ui.ctx().request_repaint();
        }
        let sheet = (open > 0.0 && self.run.answer.is_some()).then(|| {
            let (w, h) = ((1.0 - side) * ww + side * open * sheet_w, (1.0 - side) * open * sheet_h + side * wh);
            Rect::from_min_max(work.max - vec2(w, h), work.max)
        });
        let area = match sheet {
            Some(_) => Rect::from_min_max(work.min, work.max - vec2(side * open * sheet_w, (1.0 - side) * open * sheet_h)),
            None => work,
        };

        let before = self.field.text.len();
        let edits = self.field.edits();
        let (out, run_key) = self.assist.ui(ui, server, p, &mut self.field, area, "sql_query", Some(LintContext::Console), true);
        if out.changed || before != self.field.text.len() || edits != self.field.edits() {
            // New text is a new question: what an armed press was about no
            // longer is.
            self.run.disarm();
            self.draft_due = Some(now + 0.6);
        }
        let digits = (self.field.text.matches('\n').count() + 1).to_string().len() as f32;
        let cw = ui.painter().layout_no_wrap("0".into(), mono(13.0, 400), p.text).size().x;
        let clip = ui.painter_at(area);
        if self.field.text.is_empty() {
            clip.text(pos2(area.left() + digits * cw + 26.0, area.top() + 12.0 + code::LINE / 2.0), Align2::LEFT_CENTER, placeholder(), mono(13.0, 400), p.text_faint);
        }
        // `.console-mark`: the statement Ctrl+Enter would send, as a bar
        // between the numbers and the code — not for a selection, which is
        // its own cue, nor for a text of one statement.
        if out.focused && self.field.collapsed() {
            let (text, caret) = (&self.field.text, self.field.caret());
            let (from, to, alone) = statement_span(text, caret);
            let s = &text[from..to];
            if !alone && !s.trim().is_empty() {
                let a = from + (s.len() - s.trim_start().len());
                let b = to - (s.len() - s.trim_end().len());
                let (top, bottom) = (self.field.screen_pos(a).y - code::LINE, self.field.screen_pos(b).y);
                let x = area.left() + digits * cw + 20.0;
                clip.rect_filled(Rect::from_min_max(pos2(x, top), pos2(x + 2.0, bottom)), 1.0, p.accent);
            }
        }
        if out.focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F)) {
            self.format(server);
        }
        if run_key {
            self.press(now);
        }
        // Escape in the field is for the console: the history, the result,
        // then the panel; the completion and the find bar took theirs first.
        if out.focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if std::mem::take(&mut self.hist_open) || self.run.escape(now) {
            } else {
                self.close(server, now);
                ui.memory_mut(|m| m.surrender_focus(ui.scope_id().with("code-field")));
            }
        }
        if let Some(sheet) = sheet {
            self.sheet(ui, server, p, work, sheet, now);
        }
    }

    /// The result's sheet, and its grips.
    fn sheet(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, work: Rect, sheet: Rect, now: f64) {
        let case = server.config().sql_names;
        let loading = matches!(self.run.answer, Some((Answer::Loading, _)));
        let s = (now - self.ran_at).round() as i64;
        if loading {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        let running = format!("{} {}…{}", tr("Running on", "Exécution sur"), self.connection(), if s >= 2 { format!(" {s} s") } else { String::new() });
        // A band over the rows rather than a line among them: the text
        // changes with every keystroke, and the table is not redrawn for it.
        let stale = self.run.answer.as_ref().is_some_and(|(_, of)| !self.field.text.contains(of.as_str())).then_some(tr("Result of the text as it was when run: it has changed since.", "Résultat du texte tel qu'il était à l'exécution : il a changé depuis."));
        match self.run.sheet_ui(ui, p, work, sheet, &running, stale, true, &case) {
            Some(run::Act::Close) => {
                self.run.hide(now);
                self.field.focus = true;
            }
            Some(run::Act::Note(said)) => self.note = (said, false),
            Some(run::Act::Layout) => {
                self.run.side = !self.run.side;
                self.run.side_since = now;
                let _ = server.prefs.set(LAYOUT, self.run.side.then(|| "side".into()));
            }
            Some(run::Act::Place) => {
                if let Some(m) = self.assist.run_marks.as_ref().and_then(|(_, m)| m.first()) {
                    self.field.reveal(m.from..m.from);
                    self.field.focus = true;
                }
            }
            Some(run::Act::Statement(_)) | None => {}
        }
        let side = self.run.side;
        let resp = run::grip(ui, p, sheet, side, ui.make_persistent_id(("console-grip", side)));
        let (size, key) = if side { (&mut self.run_w, RUN_W) } else { (&mut self.run_h, RUN_H) };
        if resp.double_clicked() {
            *size = None;
            let _ = server.prefs.set(key, None);
        } else if resp.dragged()
            && let Some(at) = resp.interact_pointer_pos()
        {
            *size = Some(if side { (work.right() - at.x).clamp(240.0, (work.width() - 240.0).max(240.0)) } else { (work.bottom() - at.y).clamp(120.0, (work.height() - 90.0).max(120.0)) });
        }
        if resp.drag_stopped()
            && let Some(v) = *size
        {
            let _ = server.prefs.set(key, Some(format!("{}", v.round())));
        }
    }

    /// `press`: the selection, else the statement under the caret; an armed
    /// press sends again the text its question was about.
    fn press(&mut self, now: f64) {
        if matches!(self.run.answer, Some((Answer::Loading, _))) || self.off() {
            return;
        }
        if !self.ready() {
            self.note = (tr("The console is getting ready: a moment.", "La console se prépare : un instant.").into(), false);
            return;
        }
        if !self.run.armed() {
            let (text, from) = text_to_run(&self.field.text, self.field.selected());
            self.pinned = (text.to_string(), self.field.text.clone(), from);
        }
        if self.pinned.0.trim().is_empty() {
            self.note = (tr("Nothing to run: the text is empty.", "Rien à exécuter : le texte est vide.").into(), true);
            return;
        }
        // A new run is a new answer: the last refusal's marks go now.
        self.assist.run_marks = None;
        self.assist.linted = None;
        self.ran_at = now;
        self.run.press(0, now);
    }

    /// `formatCode`, as the settings say, one step for Ctrl+Z.
    fn format(&mut self, server: &Server) {
        if self.field.text.trim().is_empty() || self.off() {
            return;
        }
        let (code, changes) = crate::dss::sqlformat::format_sql(&self.field.text, &server.format_options());
        if changes == 0 {
            self.note = (tr("Already formatted: nothing to change.", "Déjà formaté : rien à changer.").into(), false);
            return;
        }
        self.field.replace_all(code);
        self.run.disarm();
        self.draft_due = Some(0.0);
        self.note = ({ let s = if changes > 1 { "s" } else { "" }; tr(format!("{changes} change{s} of form. Ctrl+Z to go back."), format!("{changes} changement{s} de forme. Ctrl+Z pour revenir.")) }, false);
    }

    /// `setText`: replaced as one step undo takes back; with `keep`, what was
    /// there goes to the history first, a gesture from the flow not costing
    /// what was being typed.
    fn set_text(&mut self, server: &Server, text: String, keep: bool) {
        if keep && !self.field.text.trim().is_empty() && self.field.text != text {
            let before = self.field.text.clone();
            self.remember(server, &before, "", false);
        }
        let end = text.len();
        self.field.replace_all(text);
        self.field.reveal(end..end);
        self.field.focus = true;
        self.run.disarm();
        self.draft_due = Some(0.0);
    }

    fn flush_draft(&mut self, server: &Server) {
        self.draft_due = None;
        let text = &self.field.text;
        let kept = if text.trim().is_empty() {
            None
        } else if text.encode_utf16().count() <= MAX_DRAFT {
            Some(text.clone())
        } else {
            self.note = (tr(format!("This text is too long to be kept between two openings ({MAX_DRAFT} characters at most)."), format!("Ce texte est trop long pour être gardé entre deux ouvertures ({MAX_DRAFT} caractères au plus).")), true);
            return;
        };
        let _ = server.prefs.set(DRAFT, kept);
    }

    /// `remember`: a text put first, once; `ran` says it was sent, else it
    /// is a draft kept because it was about to be replaced.
    fn remember(&mut self, server: &Server, sql: &str, connection: &str, ran: bool) {
        if sql.trim().is_empty() || (!ran && self.history.iter().any(|h| h.sql == sql)) {
            return;
        }
        if sql.encode_utf16().count() > MAX_ENTRY {
            self.note = (tr(format!("This query is too long for the history ({MAX_ENTRY} characters at most): it is not kept there."), format!("Cette requête est trop longue pour l'historique ({MAX_ENTRY} caractères au plus) : elle n'y est pas gardée.")), true);
            return;
        }
        self.history.retain(|h| h.sql != sql);
        self.history.insert(0, Entry { sql: sql.into(), connection: connection.into(), at: chrono::Utc::now().timestamp_millis(), ran });
        self.history.truncate(MAX_ENTRIES);
        let _ = server.prefs.set(HISTORY, serde_json::to_string(&self.history).ok());
    }

    /// `.console-hist-pop`: 440 wide, 8 px over its button and right-aligned
    /// with it, no taller than the panel leaves; the entries, newest first.
    fn history_pop(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, panel: Rect, button: Rect) {
        let screen = ui.ctx().content_rect();
        let w = 440.0f32.min(screen.width() - 40.0);
        let max_h = (panel.height() - 70.0).max(120.0);
        // `.ch-item`: 6 px, the first line in 12 px mono, 2 px, the when.
        let item_h = 6.0 + 12.0 * 1.45 + 2.0 + 11.0 * 1.45 + 6.0;
        let head_h = 2.0 + 20.0 + 7.0;
        let content = if self.history.is_empty() { 8.0 + 12.0 * 1.45 + 8.0 } else { head_h + self.history.len() as f32 * item_h };
        let h = (1.0 + 8.0 + content + 8.0 + 1.0).min(max_h);
        let r = Rect::from_min_size(pos2(button.right() - w, button.top() - 8.0 - h), vec2(w, h));
        let id = ui.scope_id().with("hist");
        let mut picked = None;
        let mut clear = false;
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            let _ = ui.allocate_rect(r, Sense::click());
            let painter = ui.painter_at(r);
            kit::lift_md(&painter, p, r, kit::RADIUS_LG);
            painter.rect(r, kit::RADIUS_LG, p.bg_panel, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
            let inner = r.shrink(9.0);
            if ui.rect_contains_pointer(r) {
                self.hist_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            self.hist_scroll = self.hist_scroll.clamp(0.0, (content - inner.height()).max(0.0));
            let clip = ui.painter_at(r.shrink(1.0));
            let mut y = inner.top() - self.hist_scroll;
            if self.history.is_empty() {
                clip.text(pos2(inner.left() + 6.0, y + 8.0 + 12.0 * 1.45 / 2.0), Align2::LEFT_CENTER, tr("Nothing run yet.", "Rien d'exécuté pour l'instant."), sans(12.0, 400), p.text_dim);
                return;
            }
            // `.jobs-head`: the word, and "Clear".
            let mid = y + 2.0 + 10.0;
            clip.text(pos2(inner.left() + 4.0, mid), Align2::LEFT_CENTER, tr("History", "Historique"), sans(12.0, 500), p.text_dim);
            let vw = kit::tiny_width(&clip, p, tr("Clear", "Vider"));
            if kit::tiny(ui, &clip, p, Rect::from_min_size(pos2(inner.right() - 4.0 - vw, mid - 10.0), vec2(vw, 20.0)), id.with("clear"), tr("Clear", "Vider"), false) {
                clear = true;
            }
            y += head_h;
            for (k, e) in self.history.iter().enumerate() {
                let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), item_h));
                y += item_h;
                let resp = ui.interact(row.intersect(inner), id.with(("item", k)), Sense::click());
                let hover = kit::fade(ui, id.with(("item", k)), resp.hovered());
                clip.rect_filled(row, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let first = e.sql.trim().split('\n').find(|l| !l.trim().is_empty()).unwrap_or("");
                let font = mono(12.0, 400);
                let first = super::canvas::truncate(first, row.width() - 14.0, |t| clip.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
                clip.text(pos2(row.left() + 7.0, row.top() + 6.0 + 12.0 * 1.45 / 2.0), Align2::LEFT_CENTER, first, font, p.text);
                let mut meta = when(e.at);
                if !e.connection.is_empty() {
                    meta += &format!(" · {}", e.connection);
                }
                if !e.ran {
                    meta += tr(" · not run", " · pas exécutée");
                }
                let y_meta = row.top() + 6.0 + 12.0 * 1.45 + 2.0 + 11.0 * 1.45 / 2.0;
                clip.text(pos2(row.left() + 7.0, y_meta), Align2::LEFT_CENTER, meta, sans(11.0, 400), if e.ran { p.text_faint } else { p.warn });
                if resp.clicked() {
                    picked = Some(k);
                }
            }
        });
        // `closeOnOutside`: a press elsewhere than the popup and its button.
        let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|o| !r.contains(o) && !button.contains(o)));
        if clear {
            self.history.clear();
            let _ = server.prefs.set(HISTORY, None);
        } else if let Some(k) = picked {
            self.hist_open = false;
            let sql = self.history[k].sql.clone();
            self.set_text(server, sql, true);
            self.note = (tr("Query put back in the field; the text before is in the history.", "Requête remise dans le champ ; le texte d'avant est dans l'historique.").into(), false);
        } else if outside {
            self.hist_open = false;
        }
    }
}

/// `toLocaleString(lang, { day, month: "short", hour, minute })`.
fn when(ms: i64) -> String {
    use chrono::{Datelike, TimeZone, Timelike};
    const MONTHS: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    match chrono::Local.timestamp_millis_opt(ms).single() {
        Some(t) if crate::i18n::french() => format!("{} {}, {:02}:{:02}", t.day(), MONTHS[t.month0() as usize], t.hour(), t.minute()),
        Some(t) => t.format("%b %-d, %H:%M").to_string(),
        None => String::new(),
    }
}

/// `statementSpan`: the statement the caret is in, the way Snowflake's
/// worksheet has it — the text between the ";" before it and the one after,
/// a ";" in a string, a quoted name or a comment ending nothing. A caret in
/// the blanks after the last ";" means the last statement, and a text
/// without one is one statement whole. The third says there was no choice.
fn statement_span(value: &str, caret: usize) -> (usize, usize, bool) {
    let b = value.as_bytes();
    let mut spans = vec![];
    let (mut from, mut i) = (0, 0);
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if (c == b'-' && next == Some(b'-')) || (c == b'/' && next == Some(b'/')) {
            i = value[i..].find('\n').map_or(b.len(), |n| i + n);
        } else if c == b'/' && next == Some(b'*') {
            i = value[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 1);
        } else if c == b'\'' || c == b'"' || c == b'`' {
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' && c == b'\'' {
                    i += 1;
                } else if b[i] == c {
                    if b.get(i + 1) == Some(&c) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                i += 1;
            }
        } else if c == b';' {
            spans.push((from, i + 1));
            from = i + 1;
        }
        i += 1;
    }
    spans.push((from, b.len()));
    let whole = (0, b.len(), true);
    if spans.len() == 1 {
        return whole;
    }
    let real: Vec<(usize, usize)> = spans.into_iter().filter(|&(a, z)| !value[a..z].replace(';', "").trim().is_empty()).collect();
    let Some(&first) = real.first() else { return whole };
    let (lo, hi) = real.iter().copied().find(|&(a, z)| caret >= a && caret <= z).or_else(|| real.iter().copied().filter(|&(_, z)| z <= caret).last()).unwrap_or(first);
    (lo, hi, real.len() < 2)
}

/// `textToRun`: the selection when there is one, else the statement under
/// the caret; with where it starts.
fn text_to_run(value: &str, sel: std::ops::Range<usize>) -> (&str, usize) {
    if sel.start != sel.end && !value[sel.clone()].trim().is_empty() {
        return (&value[sel.clone()], sel.start);
    }
    let (from, to, _) = statement_span(value, sel.start);
    (&value[from..to], from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_statement_is_the_one_under_the_caret() {
        let t = "SELECT 1;\nSELECT ';' -- ;\n;\nSELECT 3";
        assert_eq!(text_to_run(t, 3..3), ("SELECT 1;", 0));
        // A ";" in a string or a comment ends nothing; an empty one is skipped.
        assert_eq!(text_to_run(t, 12..12).0, "\nSELECT ';' -- ;\n;");
        assert_eq!(text_to_run(t, t.len()..t.len()).0, "\nSELECT 3");
        // One statement is no choice; a selection is what it says.
        assert_eq!(statement_span("SELECT 1", 2), (0, 8, true));
        assert_eq!(statement_span("SELECT 1;\n", 10), (0, 9, true));
        assert_eq!(text_to_run(t, 0..6), ("SELECT", 0));
    }

    #[test]
    fn dates_read_as_the_page_writes_them() {
        assert!(when(0).contains("janv.") || when(0).contains("déc."));
    }
}
