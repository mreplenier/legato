//! A press of Run and what it answers, as runner.js and runresult.js
//! have them: the rows, or the question asked before any were read — a text
//! of several statements, one that would write, a query the database cannot
//! limit — each of the last two arming the button for a second press. The
//! answer keeps the text it is about, and says so once that has changed.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::kit;
use super::sample::Sample;
use super::theme::{Palette, mono, sans};
use crate::dss::data::{PreparedQuery, Statement};
use crate::dss::sqlerror::ErrorPlace;
use crate::dss::variables::VarRef;
use crate::ui::run::RunResponse;

const ARM_S: f64 = 6.0;
const LINE: f32 = 12.0 * 1.45;

pub enum Answer {
    Loading,
    Failed { error: String, place: Option<ErrorPlace> },
    Ran(Box<RunResponse>),
}

/// What the second press stands for.
#[derive(Clone, Copy, PartialEq)]
enum Armed {
    Whole,
    Writes,
}

/// What the sheet asks of the editor.
pub enum Act {
    Close,
    Statement(usize),
    /// "See in the code": the caret on the first mark.
    Place,
    /// What the table says of its own gestures: a copy.
    Note(String),
    /// The result beside the code, or back under it.
    Layout,
}

#[derive(Default)]
pub struct Run {
    task: Option<Task<Result<RunResponse, (String, Option<ErrorPlace>)>>>,
    /// The answer, and the text it is about.
    pub answer: Option<(Answer, String)>,
    armed: Option<(Armed, f64)>,
    writes_ok: bool,
    /// A press waiting on the save before it: the statement, and the two
    /// answers it carries.
    pending: Option<(usize, bool, bool)>,
    /// The sheet is up, and since when it is up or going.
    pub shown: bool,
    pub since: f64,
    /// Beside the code rather than under it, and since when.
    pub side: bool,
    pub side_since: f64,
    sample: Sample,
    sent_open: bool,
    scroll: f32,
}

impl Run {
    /// Laid beside the code from the start, as the pref remembers.
    pub fn beside(side: bool) -> Run {
        Run { side, side_since: f64::NEG_INFINITY, ..Run::default() }
    }

    /// The button's word: what the next press does.
    pub fn label(&self) -> &'static str {
        match self.armed {
            None => tr("Run", "Exécuter"),
            Some((Armed::Whole, _)) => tr("Run whole", "Exécuter en entier"),
            Some((Armed::Writes, _)) => tr("Run and write", "Exécuter et écrire"),
        }
    }

    pub fn armed(&self) -> bool {
        self.armed.is_some()
    }

    /// New text is a new question: what an armed press was about no longer is.
    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// `run`: the arming read, then disarmed; the text goes once no save
    /// is in flight (`tick`).
    pub fn press(&mut self, statement: usize, now: f64) {
        let kind = self.armed.map(|(k, _)| k);
        let live = self.armed.is_some_and(|(_, t)| now - t < ARM_S);
        self.writes_ok = kind == Some(Armed::Writes) || (self.writes_ok && live);
        self.pending = Some((statement, kind == Some(Armed::Whole), self.writes_ok));
        self.armed = None;
    }

    /// Sends a press once the save before it is in, through `send` (the
    /// statement, then the two answers), and takes the answer in; answers
    /// the footer's note when there is a new one.
    pub fn tick<F>(&mut self, ctx: &egui::Context, saving: bool, dirty: bool, text: &str, send: impl FnOnce(usize, bool, bool) -> F) -> Option<(String, bool)>
    where
        F: std::future::Future<Output = Result<RunResponse, (String, Option<ErrorPlace>)>> + Send + 'static,
    {
        let now = ctx.input(|i| i.time);
        if self.armed.is_some_and(|(_, t)| now - t >= ARM_S) {
            self.armed = None;
        }
        if let Some((_, t)) = self.armed {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(ARM_S - (now - t)));
        }
        if let Some((statement, unbounded, writes)) = self.pending
            && !saving
        {
            self.pending = None;
            // A save refused: what would run is not the code on screen.
            if dirty {
                return None;
            }
            self.task = Some(Task::spawn(ctx, send(statement, unbounded, writes)));
            self.answer = Some((Answer::Loading, text.into()));
            self.show(now);
        }
        let got = std::mem::replace(self.task.as_mut()?.ready()?, Err((String::new(), None)));
        self.task = None;
        let answer = match got {
            Ok(r) => {
                if !r.will_write.is_empty() {
                    self.armed = Some((Armed::Writes, now));
                } else if r.needs_confirm {
                    self.armed = Some((Armed::Whole, now));
                }
                Answer::Ran(Box::new(r))
            }
            Err((error, place)) => Answer::Failed { error, place },
        };
        self.answer = Some((answer, text.into()));
        self.sample = Sample::default();
        self.scroll = 0.0;
        self.note()
    }

    /// Escape: the table's menu or card first, then the sheet.
    pub fn escape(&mut self, now: f64) -> bool {
        if self.sample.escape() {
            return true;
        }
        let shown = self.shown;
        self.hide(now);
        shown
    }

    /// `--sheet-side` and `--sheet-open` as they move: how far beside, how
    /// far open.
    pub fn layout(&self, now: f64) -> (f32, f32) {
        let t = |since: f64| kit::ease_morph(((now - since) as f32 / kit::DUR_MORPH).clamp(0.0, 1.0));
        let (side, open) = (t(self.side_since), t(self.since));
        let open = if self.answer.is_none() { 0.0 } else if self.shown { open } else { 1.0 - open };
        (if self.side { side } else { 1.0 - side }, open)
    }

    pub fn show(&mut self, now: f64) {
        if !self.shown {
            self.shown = true;
            self.since = now;
        }
    }

    pub fn hide(&mut self, now: f64) {
        if self.shown {
            self.shown = false;
            self.since = now;
        }
    }

    /// `renderRun`'s line for the footer.
    pub fn note(&self) -> Option<(String, bool)> {
        let warn = |t: &str| Some((t.to_string(), true));
        match &self.answer.as_ref()?.0 {
            Answer::Loading => None,
            Answer::Failed { .. } => warn(tr("Run impossible.", "Exécution impossible.")),
            Answer::Ran(r) if !r.statements.is_empty() || !r.will_write.is_empty() || r.needs_confirm => warn(tr("Nothing was run.", "Rien n'a été exécuté.")),
            Answer::Ran(r) => {
                let res = r.result.as_ref()?;
                let conn = &res.target.connection;
                Some((
                    if r.wrote {
                        tr(format!("Run as is: this text could change data in {conn}."), format!("Exécuté tel quel : ce texte pouvait modifier des données dans {conn}."))
                    } else if r.steps.len() > 1 {
                        tr(format!("Nothing was written durably in {conn}: the session left only temporary tables."), format!("Rien n'a été écrit durablement dans {conn} : la session n'a laissé que des tables temporaires."))
                    } else {
                        tr(format!("Read-only: nothing was written in {conn}."), format!("Lecture seule : rien n'a été écrit dans {conn}."))
                    },
                    false,
                ))
            }
        }
    }

    /// `.run-sheet` in `sheet`: its head, then the answer. `running` is
    /// what is said while it runs, `stale` what is said once the text has
    /// changed since; `band` puts that above the rows rather than among
    /// them, as the console's `.console-stale` does.
    /// `work` is the surface it shares with the code, which clips its edge.
    #[allow(clippy::too_many_arguments)]
    pub fn sheet_ui(&mut self, ui: &mut egui::Ui, p: &Palette, work: Rect, sheet: Rect, running: &str, stale: Option<&str>, band: bool, case: &str) -> Option<Act> {
        // Its edge with the code, top or left or, on the way, both: drawn
        // outside it, so that the side against the panel's border is cut.
        let edge = ui.painter_at(work);
        edge.hline(sheet.x_range(), sheet.top() - 0.5, Stroke::new(1.0, p.border_strong));
        edge.vline(sheet.left() - 0.5, (sheet.top() - 1.0)..=sheet.bottom(), Stroke::new(1.0, p.border_strong));
        let painter = ui.painter_at(sheet);
        painter.rect_filled(sheet, 0.0, p.bg_elevated);
        let mut act = None;

        // `.run-head`: 12 px, the label and the two buttons, 4 px.
        let row = sheet.top() + 12.0 + 12.0;
        let label = egui::text::LayoutJob::single_section(
            tr("RESULT", "RÉSULTAT").into(),
            egui::TextFormat { font_id: sans(12.0, 550), color: p.text_dim, extra_letter_spacing: 0.24, ..Default::default() },
        );
        let g = painter.layout_job(label);
        painter.galley(pos2(sheet.left() + 14.0, row - g.size().y / 2.0), g, p.text_dim);
        let close = Rect::from_center_size(pos2(sheet.right() - 10.0 - 12.0, row), vec2(24.0, 24.0));
        if super::editor::icon_button(ui, &painter, p, close, "run-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            act = Some(Act::Close);
        }
        // `#editor-layout`: "Code on the left, result on the right", in accent
        // while it is so.
        let layout = close.translate(vec2(-26.0, 0.0));
        let side = self.side;
        if super::editor::icon_button(ui, &painter, p, layout, "run-layout", |pt, c, k| {
            let s = Stroke::new(1.3, if side { p.accent } else { c });
            pt.rect_stroke(Rect::from_center_size(k, vec2(11.0, 9.0)), 1.5, s, egui::StrokeKind::Middle);
            pt.vline(k.x, (k.y - 4.5)..=(k.y + 4.5), s);
        }) {
            act = Some(Act::Layout);
        }

        let mut body = Rect::from_min_max(pos2(sheet.left(), sheet.top() + 40.0), sheet.max);
        let Some((answer, _)) = &self.answer else { return act };
        let stale = stale.filter(|_| !matches!(answer, Answer::Loading));
        // `.console-stale`: 14 px in, 10 short of the right, 6 above the rows.
        if band && let Some(said) = stale {
            body.min.y = kit::note(&painter, p, body.left() + 14.0, body.top(), body.width() - 24.0, said, true) + 6.0;
        }
        let bp = painter.with_clip_rect(body.intersect(painter.clip_rect()));
        let (left, w) = (body.left(), body.width());
        let mut y = body.top() - self.scroll;
        if !band && let Some(said) = stale {
            y = kit::note(&bp, p, left, y, w, said, true);
        }
        let mut content_end = y;
        match answer {
            Answer::Loading => {
                kit::note(&bp, p, left, y, w, running, false);
            }
            Answer::Failed { error, place } => {
                y = kit::note(&bp, p, left, y, w, error, true);
                if let Some(place) = place {
                    // `.ed-where`: under the message, without its top padding,
                    // the words beside the button.
                    if place.marks.is_empty() {
                        y = kit::note(&bp, p, left, y - 12.0, w, &place.note, false);
                    } else {
                        let label = tr("See in the code", "Voir dans le code");
                        let r = Rect::from_min_size(pos2(left + 14.0, y), vec2(kit::tiny_width(&bp, p, label), 20.0));
                        if kit::tiny(ui, &bp, p, r, ui.make_persistent_id("run-place"), label, false) {
                            act = Some(Act::Place);
                        }
                        let x = r.right() + 6.0 + bp.layout_no_wrap(" ".into(), sans(12.0, 400), p.text).size().x;
                        let g = super::sample::wrapped(&bp, place.note.clone(), sans(12.0, 400), p.text_faint, left + w - 14.0 - x, 18.0);
                        let gh = g.size().y;
                        bp.galley(pos2(x, r.center().y - 9.0), g, p.text_faint);
                        y = r.top() + gh.max(20.0) + 12.0;
                    }
                }
                content_end = y;
            }
            Answer::Ran(r) if !r.statements.is_empty() => {
                let n = r.statements.len();
                let why = &r.why;
                let said = tr(
                    format!("This text holds {n} statements. {why} Only one runs here, and the others are not started: if one depends on a statement that creates or sets something, its result will not be the script's. Pick which one to read."),
                    format!("Ce texte contient {n} instructions. {why} Une seule s'exécute ici, et les autres ne sont pas lancées : si l'une dépend d'une instruction qui crée ou règle quelque chose, son résultat ne sera pas celui du script. Choisissez laquelle lire."),
                );
                y = kit::note(&bp, p, left, y, w, &said, true);
                // `.ed-stmts`: one button a statement, those that are not a
                // read disabled.
                for st in &r.statements {
                    let r = Rect::from_min_size(pos2(left + 14.0, y), vec2(w - 28.0, 27.0));
                    if statement_button(ui, &bp, p, r, st, n) {
                        act = Some(Act::Statement(st.index));
                    }
                    y += 27.0 + 6.0;
                }
                content_end = y - 6.0 + 12.0;
            }
            Answer::Ran(r) if !r.will_write.is_empty() => {
                let (these, these_en) = if r.will_write.len() > 1 { ("ces instructions peuvent", "these statements can") } else { ("cette instruction peut", "this statement can") };
                y = kit::note(&bp, p, left, y, w, &tr(format!("This text changes more than its session: {these_en} change data that outlives it. Press « Run and write » again to start it as is."), format!("Ce texte change plus que sa session : {these} modifier des données qui lui survivent. Appuyez de nouveau sur « Exécuter et écrire » pour le lancer tel quel.")), true);
                // `.smp-steps.ed-writes`: 6 px of padding under, then 8 of margin.
                y = steps(&bp, p, left + 14.0, y, w - 28.0, &r.will_write, None) + 6.0 + 8.0;
                content_end = sent(ui, &bp, p, &mut self.sent_open, left, y, w, &r.pending, &r.variables, &[]);
            }
            Answer::Ran(r) if r.needs_confirm => {
                y = kit::note(&bp, p, left, y, w, &tr(format!("This query cannot be limited on the database side ({}): it would run whole, to read only its first rows. Press « Run whole » again to start it anyway.", r.why), format!("Cette requête ne peut pas être limitée côté base ({}) : elle s'exécuterait en entier, pour n'en lire que les premières lignes. Appuyez de nouveau sur « Exécuter en entier » pour la lancer quand même.", r.why)), true);
                content_end = sent(ui, &bp, p, &mut self.sent_open, left, y, w, &r.pending, &r.variables, &[]);
            }
            Answer::Ran(r) => {
                let Some(res) = &r.result else { return act };
                // Said when DSS was bypassed: the rows came with the token's
                // rights, not with the connection's.
                let t = &res.target;
                let mut head = if t.direct.is_empty() { format!("{} ({})", t.connection, t.r#type) } else { format!("{}, {} {}", t.direct, tr("for", "pour"), t.connection) };
                head += &format!(" · {}", human_ms(res.elapsed_ms));
                if r.steps.len() > 1 {
                    head += &tr(format!(" · {} statements, one session", r.steps.len()), format!(" · {} instructions, une session", r.steps.len()));
                }
                let mut shown = res.sample.clone();
                if !res.sent.bounded {
                    shown.notes.insert(0, tr(format!("Query run whole: {}.", res.sent.why), format!("Requête exécutée en entier : {}.", res.sent.why)));
                }
                let sent_h = sent_height(self.sent_open, &res.sent, &r.steps);
                let rows = Rect::from_min_max(pos2(left, y), pos2(body.right(), (body.bottom() - sent_h).max(y)));
                if let Some(super::sample::Said::Note(said)) = self.sample.ui(ui, &bp, p, rows, &shown, &head, "", 0.0, case) {
                    act = Some(Act::Note(said));
                }
                sent(ui, &bp, p, &mut self.sent_open, left, rows.bottom(), w, &res.sent, &r.variables, &r.steps);
                return act;
            }
        }
        // Anything but rows scrolls as one, the way the body does.
        let content = content_end + self.scroll - body.top();
        if ui.rect_contains_pointer(body) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
        act
    }
}

/// `.run-grip` along the top of `sheet`, or `.run-grip-v` along its left
/// when `side`: a 32 × 3 pill 3 px in, in the accent under the pointer over
/// --dur. Answers the edge's response, for the owner to pull.
pub(crate) fn grip(ui: &mut egui::Ui, p: &Palette, sheet: Rect, side: bool, id: egui::Id) -> egui::Response {
    let hit = if side { Rect::from_min_size(sheet.min, vec2(10.0, sheet.height())) } else { Rect::from_min_size(sheet.min, vec2(sheet.width(), 10.0)) };
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let hot = kit::fade(ui, id, resp.hovered() || resp.dragged());
    let pill = if side { Rect::from_min_size(pos2(sheet.left() + 3.0, sheet.center().y - 16.0), vec2(3.0, 32.0)) } else { Rect::from_center_size(pos2(sheet.center().x, sheet.top() + 4.5), vec2(32.0, 3.0)) };
    ui.painter().rect_filled(pill, 2.0, kit::mix(p.border_strong, p.accent, hot));
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(if side { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
    }
    resp
}

/// A refusal as the sheet says it: the message then the hint, and where in
/// the text it points.
pub(crate) fn refused(e: crate::ui::run::RunError) -> (String, Option<ErrorPlace>) {
    (if e.hint.is_empty() { e.error } else { format!("{} — {}", e.error, e.hint) }, e.place)
}

fn sent_height(open: bool, sent: &PreparedQuery, steps: &[Statement]) -> f32 {
    details_height(open, &sent.sql, steps)
}

/// `.smp-sent`'s height, folded or open.
pub(crate) fn details_height(open: bool, pre: &str, steps: &[Statement]) -> f32 {
    if pre.is_empty() {
        return 0.0;
    }
    let mut h = 6.0 + LINE + 6.0 + 10.0;
    if open {
        if steps.len() > 1 {
            h += steps.len() as f32 * (LINE + 3.0) - 3.0 + 8.0;
        }
        h += pre_height(pre);
    }
    h
}

/// `sentHTML`: the query as it went to the database, folded; answers
/// where it ends.
#[allow(clippy::too_many_arguments)]
fn sent(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, open: &mut bool, left: f32, top: f32, w: f32, sent: &PreparedQuery, vars: &[VarRef], steps: &[Statement]) -> f32 {
    if sent.sql.is_empty() {
        return top;
    }
    let known: Vec<String> = vars.iter().filter(|v| !v.unknown).map(|v| format!("${{{}}} = {}", v.name, v.value)).collect();
    let mut summary = if steps.len() > 1 { tr(format!("Session of {} statements, run in order", steps.len()), format!("Session de {} instructions, exécutées dans l'ordre", steps.len())) } else { tr("Query sent", "Requête envoyée").into() };
    if !known.is_empty() {
        summary += &format!(" · {}", known.join(" · "));
    }
    details(ui, painter, p, open, left, top, w, &summary, &sent.sql, steps)
}

/// A `<details>` folded under the rows: its summary, and once open the
/// steps and the text in its box; answers where it ends.
#[allow(clippy::too_many_arguments)]
pub(crate) fn details(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, open: &mut bool, left: f32, top: f32, w: f32, summary: &str, pre: &str, steps: &[Statement]) -> f32 {
    if pre.is_empty() {
        return top;
    }
    let script = steps.len() > 1;
    let x = left + 14.0;
    let row = Rect::from_min_size(pos2(x, top), vec2(w - 28.0, 6.0 + LINE + 6.0));
    let resp = ui.interact(row, ui.make_persistent_id("run-sent"), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *open = !*open;
    }
    // The disclosure triangle, then the words.
    let c = pos2(x + 4.0, row.center().y);
    let tri = if *open { vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 3.5)] } else { vec![c + vec2(-2.5, -4.0), c + vec2(3.5, 0.0), c + vec2(-2.5, 4.0)] };
    painter.add(egui::Shape::convex_polygon(tri, p.text_faint, Stroke::NONE));
    let font = sans(12.0, 400);
    let text = super::canvas::truncate(summary, w - 28.0 - 13.0, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text_faint).size().x);
    painter.text(pos2(x + 13.0, row.center().y), Align2::LEFT_CENTER, text, font, p.text_faint);
    let mut y = row.bottom();
    if *open {
        if script {
            y = steps_list(painter, p, x, y, w - 28.0, steps) + 8.0;
        }
        let h = pre_height(pre);
        let frame = Rect::from_min_size(pos2(x, y), vec2(w - 28.0, h));
        painter.rect_stroke(frame, kit::RADIUS, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let inner = painter.with_clip_rect(frame.shrink(1.0).intersect(painter.clip_rect()));
        for (k, line) in pre.split('\n').enumerate() {
            inner.text(pos2(frame.left() + 11.0, frame.top() + 9.0 + k as f32 * LINE + LINE / 2.0), Align2::LEFT_CENTER, line, mono(12.0, 400), p.text_dim);
        }
        y = frame.bottom();
    }
    y + 10.0
}

/// The sent query's box: its lines, at most 160 px of them.
fn pre_height(sql: &str) -> f32 {
    (sql.split('\n').count() as f32 * LINE).min(160.0) + 18.0 + 2.0
}

/// `.smp-steps`: each statement's number then its first words, 3 px apart.
fn steps(painter: &egui::Painter, p: &Palette, x: f32, top: f32, w: f32, list: &[Statement], last: Option<usize>) -> f32 {
    let mut y = top;
    for st in list {
        let mid = y + LINE / 2.0;
        let b = painter.text(pos2(x, mid), Align2::LEFT_CENTER, st.index.to_string(), sans(12.0, 550), p.text_dim);
        let mut tail = String::new();
        if last == Some(st.index) {
            tail = tr(" (the result)", " (le résultat)").into();
        }
        let tail_w = if tail.is_empty() { 0.0 } else { painter.layout_no_wrap(tail.clone(), sans(12.0, 400), p.text_faint).size().x };
        let cx = b.right() + 8.0;
        let font = mono(12.0, 400);
        let code = super::canvas::truncate(&st.preview, x + w - cx - tail_w - 8.0, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text_dim).size().x);
        let c = painter.text(pos2(cx, mid), Align2::LEFT_CENTER, code, font, p.text_dim);
        if !tail.is_empty() {
            let mut job = egui::text::LayoutJob::single_section(tail, egui::TextFormat { font_id: sans(12.0, 400), color: p.text_faint, italics: true, ..Default::default() });
            job.wrap.max_width = f32::INFINITY;
            let g = painter.layout_job(job);
            painter.galley(pos2(c.right() + 8.0, mid - g.size().y / 2.0), g, p.text_faint);
        }
        y += LINE + 3.0;
    }
    y - 3.0
}

fn steps_list(painter: &egui::Painter, p: &Palette, x: f32, top: f32, w: f32, list: &[Statement]) -> f32 {
    steps(painter, p, x, top, w, list, Some(list.len()))
}

/// `.ed-stmts .btn`: "n · last", the statement's first words, and why
/// one that is not a read cannot be chosen.
fn statement_button(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, r: Rect, st: &Statement, n: usize) -> bool {
    let id = ui.make_persistent_id(("run-stmt", st.index));
    let resp = ui.interact(r, id, if st.read { Sense::click() } else { Sense::hover() });
    let hover = kit::fade(ui, id, st.read && resp.hovered());
    painter.rect_filled(r, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
    if st.read && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let ink = if st.read { kit::mix(p.text_dim, p.text, hover) } else { p.text_faint };
    let head = format!("{}{}", st.index, if st.index == n { tr(" · last", " · dernière") } else { "" });
    let b = painter.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, head, sans(13.0, 550), ink);
    let why = if st.read { "" } else { tr(" (not a read)", " (n'est pas une lecture)") };
    let why_w = if why.is_empty() { 0.0 } else { painter.layout_no_wrap(why.into(), sans(13.0, 400), ink).size().x };
    let font = mono(12.0, 400);
    let code = super::canvas::truncate(&st.preview, r.right() - 10.0 - why_w - (b.right() + 8.0), |t| painter.layout_no_wrap(t.into(), font.clone(), ink).size().x);
    let c = painter.text(pos2(b.right() + 8.0, r.center().y), Align2::LEFT_CENTER, code, font, ink);
    if !why.is_empty() {
        let mut job = egui::text::LayoutJob::single_section(why.into(), egui::TextFormat { font_id: sans(13.0, 400), color: ink, italics: true, ..Default::default() });
        job.wrap.max_width = f32::INFINITY;
        let g = painter.layout_job(job);
        painter.galley(pos2(c.right(), r.center().y - g.size().y / 2.0), g, ink);
    }
    resp.clicked()
}

fn human_ms(ms: i64) -> String {
    if ms < 1000 { format!("{} ms", ms.max(0)) } else { format!("{:.1} s", ms as f64 / 1000.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_the_page_writes_them() {
        assert_eq!(human_ms(16), "16 ms");
        assert_eq!(human_ms(1530), "1.5 s");
    }

    #[test]
    fn an_armed_press_carries_its_answer_once() {
        let mut r = Run::default();
        r.armed = Some((Armed::Writes, 0.0));
        r.press(0, 1.0);
        assert_eq!(r.pending, Some((0, false, true)));
        assert_eq!(r.label(), "Exécuter");
        // Writes accepted stay accepted for a press within the arming.
        r.armed = Some((Armed::Whole, 1.0));
        r.press(0, 2.0);
        assert_eq!(r.pending, Some((0, true, true)));
    }
}
