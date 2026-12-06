//! Changing where several datasets live, as storage.js has it in the seat:
//! a field per address part the set carries, with the values it takes now;
//! every pause in the typing asks the server what the edits would do,
//! dataset by dataset, and the button writes what the plan named.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::form::{self, LINE};
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::dss::storage::{StorageEdit, StorageFieldSummary, StorageResult, StorageWrite};
use crate::ui::Server;
use crate::ui::storage::{StoragePlanResponse, StorageResultResponse};

/// `.storage`: `min(48vw, 560px)`, its height its contents'.
const WIDTH: f32 = 560.0;
/// `PLAN_DELAY`: a pause in the typing, not every keystroke.
const PLAN_DELAY: f64 = 0.28;
/// The later `.storage` rule of app.css (the inspector's storage block)
/// lands on this panel too: 11 px of padding, a 7 px gap between head,
/// body and foot.
const PAD: f32 = 1.0 + 11.0;
const GAP: f32 = 7.0;
/// A line holding a mono run: Chrome's line box grows a pixel.
const MONO_LINE: f32 = LINE + 1.0;

/// `.save-state`'s classes.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    Saving,
    Saved,
    Error,
}

pub(crate) struct StoragePanel {
    refs: Vec<String>,
    /// The plan last read, the one being read, and when the next is due.
    held: Option<StoragePlanResponse>,
    reading: Option<Task<Result<StoragePlanResponse, String>>>,
    due: Option<f64>,
    /// The last plan failed: its section goes, the fields stay.
    failed_plan: bool,
    /// What is typed, by field key: the part replaced (wide fields), and the
    /// value.
    typed: Vec<(String, String, String)>,
    /// The fields' keys as last built, and whether the first has had focus.
    keys: String,
    focused: bool,
    /// What a write left behind, said under its reason until edited.
    failed: Vec<StorageResult>,
    writing: Option<Task<Result<StorageResultResponse, String>>>,
    /// The note after a partial write, put once the plan is read again.
    after: Option<String>,
    status: (State, String),
    note: (String, bool),
    scroll: f32,
    /// How tall it was last drawn, and its title: the seat's morph needs
    /// both before it is drawn again.
    pub height: f32,
    title: String,
    /// Drawn by the seat's morph while it changes shape.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
    /// Some or all went through: the flow is read again; `complete`, the
    /// panel has nothing left to say.
    Applied { done: usize, complete: bool },
}

impl StoragePanel {
    /// `openStorageFor`: the panel on the datasets of a selection.
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str, refs: Vec<String>) -> StoragePanel {
        let title = format!("{} {}", refs.len(), tr("objects", "objets"));
        let mut s = StoragePanel {
            refs,
            held: None,
            reading: None,
            due: None,
            failed_plan: false,
            typed: vec![],
            keys: String::new(),
            focused: false,
            failed: vec![],
            writing: None,
            after: None,
            status: (State::Plain, String::new()),
            note: (String::new(), false),
            scroll: 0.0,
            height: PAD + 45.0 + GAP + 4.0 + 13.0 + LINE + 9.0 + 6.0 + 2.0 * LINE + 13.0 + 1.0 + 14.0 + GAP + 46.0 + PAD,
            title,
            hide_head: false,
        };
        s.replan(server, ctx, instance, project);
        s
    }

    /// `toggleStorageTarget`, Maj+clic while the panel is open. Answers
    /// whether anything is left.
    pub fn toggle(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, id: &str) -> bool {
        match self.refs.iter().position(|r| r == id) {
            Some(i) => drop(self.refs.remove(i)),
            None => self.refs.push(id.to_string()),
        }
        if !self.refs.is_empty() {
            self.replan(server, ctx, instance, project);
        }
        !self.refs.is_empty()
    }

    /// `addStorageTargets`, Maj+glisser.
    pub fn add(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, ids: &[String]) {
        let before = self.refs.len();
        for id in ids {
            if !self.refs.contains(id) {
                self.refs.push(id.clone());
            }
        }
        if self.refs.len() > before {
            self.replan(server, ctx, instance, project);
        }
    }

    /// `edits`: what the fields ask for; an empty field asks nothing.
    fn edits(&self) -> Vec<StorageEdit> {
        let wide = |k: &str| self.held.as_ref().is_some_and(|h| h.plan.survey.fields.iter().any(|f| f.key == k && f.wide)) && k != "connection";
        let mut out = vec![];
        for (key, find, value) in &self.typed {
            if wide(key) {
                if !find.is_empty() {
                    out.push(StorageEdit { key: key.clone(), find: find.clone(), value: value.clone() });
                }
            } else if !value.trim().is_empty() {
                out.push(StorageEdit { key: key.clone(), value: value.trim().to_string(), find: String::new() });
            }
        }
        out
    }

    fn replan(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        self.due = None;
        self.status = (State::Plain, "Analyse…".into());
        let (s, i, p, refs, edits) = (server.clone(), instance.to_string(), project.to_string(), self.refs.clone(), self.edits());
        self.reading = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.storage_plan(&client, &p, &refs, &edits).await.map_err(|(_, e)| e.said())
        }));
    }

    /// `schedule`: the plan asked again once the typing pauses.
    fn schedule(&mut self, now: f64) {
        self.reading = None;
        self.due = Some(now + PLAN_DELAY);
        self.status = (State::Plain, "…".into());
    }

    /// `apply`: exactly what the plan named.
    fn apply(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let Some(h) = &self.held else { return };
        if self.writing.is_some() || h.plan.changing.is_empty() || !h.editable {
            return;
        }
        let writes: Vec<StorageWrite> = h.plan.changing.iter().map(|c| StorageWrite { name: c.name.clone(), fields: c.fields.clone() }).collect();
        self.status = (State::Saving, tr("Writing…", "Écriture…").into());
        let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
        self.writing = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.apply_storage(&client, &p, &writes).await.map_err(|(_, e)| e.said())
        }));
    }

    /// What a plan or a write answered.
    fn settle(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Option<Ask> {
        if let Some(got) = self.reading.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.reading = None;
            match got {
                Ok(plan) => {
                    self.failed_plan = false;
                    self.status = (State::Plain, String::new());
                    self.title = if plan.plan.survey.datasets == 1 { "1 dataset".into() } else { format!("{} datasets", plan.plan.survey.datasets) };
                    self.note = if !plan.editable {
                        (if plan.reason.is_empty() { tr("Read-only.", "Lecture seule.").into() } else { plan.reason.clone() }, true)
                    } else if plan.plan.edits.is_empty() {
                        (tr("Give a new value to see what will change.", "Indiquez une nouvelle valeur pour voir ce qui changera.").into(), false)
                    } else {
                        (String::new(), false)
                    };
                    if let Some(n) = self.after.take() {
                        self.note = (n, true);
                    }
                    self.held = Some(plan);
                }
                Err(e) => {
                    self.failed_plan = true;
                    self.status = (State::Error, tr("Error", "Erreur").into());
                    self.note = (e, true);
                }
            }
        }
        if let Some(got) = self.writing.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.writing = None;
            match got {
                Ok(r) => {
                    self.failed = r.results.into_iter().filter(|r| !r.error.is_empty()).collect();
                    let complete = self.failed.is_empty();
                    self.status = if complete { (State::Saved, tr("Saved", "Enregistré").into()) } else { (State::Error, tr("Incomplete", "Incomplet").into()) };
                    // The fields stay as typed: asked again, the plan shows
                    // what went through as done, the rest under its reason.
                    if !complete {
                        let (d, f) = (r.done, self.failed.len());
                        self.after = Some(tr(format!("{d} written, {f} refused."), format!("{d} écrit{}, {f} refusé{}.", if d > 1 { "s" } else { "" }, if f > 1 { "s" } else { "" })));
                        self.replan(server, ctx, instance, project);
                    }
                    return Some(Ask::Applied { done: r.done, complete });
                }
                Err(e) => {
                    self.replan(server, ctx, instance, project);
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e, true);
                }
            }
        }
        None
    }

    /// The panel's rect: under the top bar, at the seat's right edge.
    pub fn rect(full: Rect, height: f32) -> Rect {
        let w = (full.width() * 0.48).min(WIDTH);
        let h = height.min(full.height() - 57.0 - 10.0);
        Rect::from_min_size(pos2(full.right() - 10.0 - w, full.top() + 57.0), vec2(w, h))
    }

    /// The badge and the title, for the seat's morph.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = Self::rect(full, self.height);
        let row = panel.top() + PAD + 22.0;
        let x = panel.left() + PAD + 12.0;
        let badge = kit::Badge { text: tr("storage", "stockage").into(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let name_x = x + badge.width(painter) + 9.0;
        kit::Head { badge: Some((pos2(x, row), badge)), name: (pos2(name_x, row), vec![self.title.clone()], 13.0, p.text, 0.0) }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, project: &str, full: Rect) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        let mut asked = self.settle(server, ui.ctx(), instance, project);
        if let Some(due) = self.due {
            if now >= due {
                self.replan(server, ui.ctx(), instance, project);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            }
        }
        // On the seat's layer, so that its morph moves and fades it.
        let painter = ui.painter().clone();
        let panel = Self::rect(full, self.height);
        kit::surface(&painter, panel, kit::RADIUS, p);
        let _ = ui.interact(panel, ui.scope_id().with("storage-panel"), Sense::click_and_drag());
        let inner = panel.shrink(PAD);

        // `.editor-head`: the badge, the title, the state, the cross.
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), 44.0));
        painter.hline(inner.x_range(), head.bottom() + 0.5, Stroke::new(1.0, p.border));
        let row = head.top() + 22.0;
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if super::editor::icon_button(ui, &painter, p, close, "st-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            asked = Some(Ask::Close);
        }
        let (kind, text) = &self.status;
        let color = match kind {
            State::Saved => p.ok,
            State::Saving => p.text_dim,
            State::Error => p.danger,
            State::Plain => p.text_faint,
        };
        let mut right = close.left() - 9.0;
        if !text.is_empty() {
            let sg = painter.layout_no_wrap(text.clone(), sans(12.0, 400), color);
            let sx = right - sg.size().x;
            painter.galley(pos2(sx, row - sg.size().y / 2.0), sg, color);
            painter.circle_filled(pos2(sx - 5.0 - 2.5, row), 2.5, color);
            right = sx - 5.0 - 5.0 - 9.0;
        }
        let h = self.head(&painter, p, full);
        let tfont = sans(13.0, 550);
        self.title = super::canvas::truncate(&self.title, right - h.name.0.x, |s| painter.layout_no_wrap(s.into(), tfont.clone(), p.text).size().x);
        if !self.hide_head {
            self.head(&painter, p, full).paint(&painter);
        }

        // `.editor-foot`: the note, and the button.
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 46.0), inner.max);
        painter.hline(inner.x_range(), foot.top() + 0.5, Stroke::new(1.0, p.border));
        let changing = self.held.as_ref().map_or(0, |h| h.plan.changing.len());
        let label = match changing {
            0 => tr("Apply", "Appliquer").to_string(),
            1 => tr("Change the dataset", "Modifier le dataset").to_string(),
            n => tr(format!("Change the {n} datasets"), format!("Modifier les {n} datasets")),
        };
        let label = if self.held.as_ref().is_some_and(|h| !h.editable) { tr("Apply", "Appliquer").to_string() } else { label };
        let bw = painter.layout_no_wrap(label.clone(), sans(13.0, 500), Color32::WHITE).size().x + 20.0;
        let go = Rect::from_min_size(pos2(foot.right() - 10.0 - bw, foot.top() + 1.0 + 9.0), vec2(bw, 27.0));
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&self.note.0), egui::TextFormat { font_id: sans(12.0, 400), color: note_color, line_height: Some(12.0 * 1.4), extra_letter_spacing: kit::TRACK, ..Default::default() });
        job.wrap.max_width = go.left() - 10.0 - (foot.left() + 10.0);
        let note = painter.layout_job(job);
        painter.galley(pos2(foot.left() + 10.0, go.center().y - note.size().y / 2.0), note, note_color);
        let enabled = changing > 0 && self.held.as_ref().is_some_and(|h| h.editable) && self.writing.is_none() && self.reading.is_none() && self.due.is_none() && !self.failed_plan;
        let id = ui.scope_id().with("st-go");
        let g = ui.interact(go, id, Sense::click());
        let hover = kit::fade(ui, id, g.hovered() && enabled);
        let fill = kit::mix(p.accent, kit::accent_hover(p), hover);
        // `.btn-primary` has no disabled look of its own: it only stops answering.
        painter.rect_filled(go, kit::RADIUS_SM, fill);
        painter.text(go.center(), Align2::CENTER_CENTER, &label, sans(13.0, 500), Color32::WHITE);
        if g.hovered() && enabled {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        // `.ds-body`, scrolling.
        let body = Rect::from_min_max(pos2(inner.left(), head.bottom() + 1.0 + GAP), pos2(inner.right(), foot.top() - GAP));
        let (content, typed, ctrl_enter, esc) = ui.scope(|ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            self.body(ui, p, body)
        }).inner;
        if typed {
            self.failed.clear();
            self.schedule(now);
        }
        if (g.clicked() || ctrl_enter) && enabled {
            self.apply(server, ui.ctx(), instance, project);
        }
        if esc {
            asked = asked.or(Some(Ask::Close));
        }
        let height = (PAD + 45.0 + GAP + content + GAP + 46.0 + PAD).round();
        if height != self.height {
            self.height = height;
            ui.ctx().request_repaint();
        }
        if ui.rect_contains_pointer(body) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
        asked
    }

    /// The body: the fields, then what changes, what does not, and what to
    /// know. Answers its height, whether anything was typed, a Ctrl+Enter
    /// and an Esc in a field.
    fn body(&mut self, ui: &mut egui::Ui, p: &Palette, body: Rect) -> (f32, bool, bool, bool) {
        let painter = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
        let x = body.left() + 14.0;
        let w = body.width() - 28.0;
        let top = body.top() + 4.0 - self.scroll;
        let mut y = top;
        let rule = |y: f32| painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
        let (mut typed, mut ctrl_enter, mut esc) = (false, false, false);
        let held = self.held.take();
        let editable = held.as_ref().is_some_and(|h| h.editable) && self.writing.is_none();

        // `New address`.
        y += 13.0;
        form::legend(&painter, p, x, y, tr("New address", "Nouvelle adresse"), "");
        y += LINE + 9.0;
        if let Some(h) = &held {
            let others = h.plan.survey.others;
            if others > 0 {
                let s = others > 1;
                let text = tr(
                    format!("{others} object{} of the selection {} no storage and {} aside.", if s { "s" } else { "" }, if s { "have" } else { "has" }, if s { "are left" } else { "is left" }),
                    format!(
                        "{others} objet{} de la sélection n'{} pas de stockage et {} de côté.",
                        if s { "s" } else { "" },
                        if s { "ont" } else { "a" },
                        if s { "sont laissés" } else { "est laissé" }
                    ),
                );
                y += form::hint(&painter, p, x, y, w, &text, false) + 8.0;
            }
            let fields = &h.plan.survey.fields;
            // `renderFields`: rebuilt when the list changes, what was typed
            // kept by key.
            let keys = fields.iter().map(|f| f.key.as_str()).collect::<Vec<_>>().join(",");
            if keys != self.keys {
                self.keys = keys;
                let before = std::mem::take(&mut self.typed);
                self.typed = fields.iter().map(|f| before.iter().find(|t| t.0 == f.key).cloned().unwrap_or_else(|| (f.key.clone(), String::new(), String::new()))).collect();
            }
            if fields.is_empty() {
                painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, tr("No address field to change on these datasets.", "Aucun champ d'adresse à modifier sur ces datasets."), sans(12.0, 400), p.text_faint);
                y += LINE;
            }
            let names: Vec<String> = h.plan.survey.connections.iter().map(|c| c.name.clone()).collect();
            let half = (w - 11.0) / 2.0;
            let mut col = 0;
            let mut row_h: f32 = 0.0;
            for (k, f) in fields.iter().enumerate() {
                if f.wide && col == 1 {
                    col = 0;
                    y += row_h + 11.0;
                    row_h = 0.0;
                }
                let (fx, fw) = if f.wide { (x, w) } else { (x + col as f32 * (half + 11.0), half) };
                form::label(&painter, p, fx, y, &f.label);
                let now = summarize(&painter, p, f, h.plan.survey.datasets, fw);
                let nh = (now.rows.len() as f32 * MONO_LINE).max(MONO_LINE);
                painter.galley(pos2(fx, y + LINE + 5.0 + 1.0), now, p.text_dim);
                let iy = y + LINE + 5.0 + nh + 5.0;
                let slot = &mut self.typed[k];
                let mut field = |ui: &mut egui::Ui, r: Rect, id: &str, text: &mut String, hint: &str| {
                    let resp = kit::input(ui, &painter, p, r, ui.make_persistent_id(("st-p", &f.key, id)), text, hint, mono(12.0, 400), vec2(10.0, 0.0), editable, None);
                    typed |= resp.changed();
                    if k == 0 && id != "value-wide" && !self.focused && editable {
                        self.focused = true;
                        resp.request_focus();
                    }
                    let keys = ui.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                    if resp.has_focus() || resp.lost_focus() {
                        ctrl_enter |= keys.0;
                        esc |= keys.1 && !kit::suggesting(ui.ctx());
                    }
                    resp
                };
                if f.wide && f.key != "connection" {
                    // `.st-replace`: a part of each one's own, replaced.
                    let by = painter.layout_no_wrap(tr("with", "par").into(), sans(12.0, 400), p.text_faint);
                    let iw = (w - by.size().x - 12.0) / 2.0;
                    let a = Rect::from_min_size(pos2(x, iy), vec2(iw, 29.0));
                    let b = Rect::from_min_size(pos2(a.right() + 6.0 + by.size().x + 6.0, iy), vec2(iw, 29.0));
                    painter.galley(pos2(a.right() + 6.0, a.center().y - by.size().y / 2.0), by, p.text_faint);
                    field(ui, a, "find", &mut slot.1, tr("replace…", "remplacer…"));
                    field(ui, b, "value-wide", &mut slot.2, "…");
                } else {
                    let r = Rect::from_min_size(pos2(fx, iy), vec2(fw, 29.0));
                    let resp = field(ui, r, "value", &mut slot.2, tr("unchanged", "inchangé"));
                    if f.key == "connection" && editable {
                        kit::suggest(ui, &painter, p, &resp, r, &mut slot.2, &names);
                    }
                }
                row_h = row_h.max(iy + 29.0 - y);
                if f.wide || col == 1 {
                    col = 0;
                    y += row_h + 11.0;
                    row_h = 0.0;
                } else {
                    col = 1;
                }
            }
            if col == 1 {
                y += row_h + 11.0;
            }
            if !fields.is_empty() {
                y -= 11.0;
            }
        }
        y += 6.0;
        y += form::hint(&painter, p, x, y, w, tr("A field left empty does not change. A table or a path is each dataset's own: a piece of it is replaced.", "Un champ laissé vide ne change pas. Une table ou un chemin est propre à chaque dataset : on en remplace un morceau."), false);
        y += 13.0;
        rule(y);
        y += 1.0;

        if let Some(h) = &held {
            let asked = !h.plan.edits.is_empty();
            // `What changes`: a dataset per item, its changes under its name.
            if asked && !self.failed_plan {
                let changing = &h.plan.changing;
                y += 13.0;
                form::legend(&painter, p, x, y, tr("What changes", "Ce qui change"), &if changing.is_empty() { String::new() } else { changing.len().to_string() });
                y += LINE + 9.0;
                if changing.is_empty() {
                    painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, tr("Nothing changes with these values.", "Rien ne change avec ces valeurs."), sans(12.0, 400), p.text_faint);
                    y += LINE;
                }
                for (k, c) in changing.iter().enumerate() {
                    y += 5.0;
                    y += name(&painter, p, x, y, w, &c.name);
                    for f in &c.fields {
                        y += 2.0;
                        let g = change(&painter, p, &f.label.to_lowercase(), &f.from, &f.to, w - 10.0);
                        let lines = g.rows.len() as f32;
                        painter.galley(pos2(x + 10.0, y + 1.0), g, p.text_dim);
                        y += lines * MONO_LINE;
                    }
                    for s in &c.skipped {
                        y += 2.0;
                        y += form::hint(&painter, p, x + 10.0, y, w - 10.0, s, false);
                    }
                    y += 5.0;
                    if k + 1 < changing.len() {
                        rule(y);
                        y += 1.0;
                    }
                }
                y += 13.0;
                rule(y);
                y += 1.0;
            }

            // `What does not change`: those already there in one line, the
            // others grouped by reason, a refusal in the warning colour.
            let already = h.plan.unchanged.iter().filter(|u| u.already).count();
            let mut groups: Vec<(String, bool, Vec<String>)> = vec![];
            let mut group = |reason: String, warn: bool, name: &str| match groups.iter_mut().find(|g| g.0 == reason && g.1 == warn) {
                Some(g) => g.2.push(name.to_string()),
                None => groups.push((reason, warn, vec![name.to_string()])),
            };
            for r in &h.plan.refused {
                group(r.reason.clone(), true, &r.name);
            }
            for u in h.plan.unchanged.iter().filter(|u| !u.already) {
                group(u.reason.clone(), false, &u.name);
            }
            for f in &self.failed {
                group(format!("{} {}", tr("not written:", "non écrit :"), f.error), true, &f.name);
            }
            let rows = groups.len() + usize::from(already > 0);
            if asked && rows > 0 {
                let count = h.plan.refused.len() + h.plan.unchanged.len() + self.failed.len();
                y += 13.0;
                form::legend(&painter, p, x, y, tr("What does not change", "Ce qui ne change pas"), &count.to_string());
                y += LINE + 9.0;
                let mut k = 0;
                if already > 0 {
                    y += 5.0;
                    painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, format!("{already} {}", if already > 1 { tr("are already there", "y sont déjà") } else { tr("is already there", "y est déjà") }), sans(12.0, 400), p.text_faint);
                    y += LINE + 5.0;
                    k += 1;
                    if k < rows {
                        rule(y);
                        y += 1.0;
                    }
                }
                for (reason, warn, names) in &groups {
                    y += 5.0;
                    y += name(&painter, p, x, y, w, &names.join(", "));
                    y += 2.0;
                    y += form::hint(&painter, p, x + 10.0, y, w - 10.0, reason, *warn);
                    y += 5.0;
                    k += 1;
                    if k < rows {
                        rule(y);
                        y += 1.0;
                    }
                }
                y += 13.0;
                rule(y);
                y += 1.0;
            }

            // `Worth knowing`: a bullet per note, in the warning colour.
            if !h.plan.notes.is_empty() {
                y += 13.0;
                form::legend(&painter, p, x, y, tr("Worth knowing", "À savoir"), "");
                y += LINE + 9.0;
                for (k, t) in h.plan.notes.iter().enumerate() {
                    if k > 0 {
                        y += 5.0;
                    }
                    painter.circle_filled(pos2(x + 3.5, y + LINE / 2.0 + 0.5), 2.2, p.warn);
                    y += form::hint(&painter, p, x + 14.0, y, w - 14.0, t, true);
                }
                y += 13.0;
            }
        }
        self.held = held;
        (y - top + 14.0 + 4.0, typed, ctrl_enter, esc)
    }
}

/// `.rm-name`: the names, wrapping, in mono; answers its height.
fn name(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, text: &str) -> f32 {
    let g = super::sample::wrapped(painter, text.into(), mono(12.0, 400), p.text, w, LINE);
    let h = g.size().y.max(LINE);
    painter.galley(pos2(x, y), g, p.text);
    h
}

/// `summarize`: the values a field takes across the set, the most frequent
/// few with their counts, and how many datasets carry it.
fn summarize(painter: &egui::Painter, p: &Palette, f: &StorageFieldSummary, total: usize, w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = w;
    let line = Some(MONO_LINE);
    let value = egui::TextFormat { font_id: mono(12.0, 400), color: p.text, line_height: line, valign: egui::Align::Center, ..Default::default() };
    let dim = egui::TextFormat { font_id: sans(12.0, 400), color: p.text_dim, line_height: line, valign: egui::Align::Center, ..Default::default() };
    let faint = egui::TextFormat { color: p.text_faint, ..dim.clone() };
    for (k, v) in f.values.iter().take(3).enumerate() {
        if k > 0 {
            job.append(" · ", 0.0, dim.clone());
        }
        job.append(if v.value.is_empty() { "(vide)" } else { &v.value }, 0.0, value.clone());
        if f.values.len() > 1 {
            job.append(&format!(" ×{}", v.count), 0.0, faint.clone());
        }
    }
    let more = f.values.len().saturating_sub(3);
    if more > 0 {
        job.append(" · ", 0.0, dim.clone());
        job.append(&if more > 1 { tr(format!("{more} other values"), format!("{more} autres valeurs")) } else { tr("one other value", "une autre valeur").into() }, 0.0, faint.clone());
    }
    if f.carried < total {
        job.append(&tr(format!(" — on {} of the {total} datasets", f.carried), format!(" — sur {} des {total} datasets", f.carried)), 0.0, faint);
    }
    painter.layout_job(job)
}

/// `.st-change`: the field, the value struck through, the arrow, the new
/// value in the colour of what is fine.
fn change(painter: &egui::Painter, p: &Palette, label: &str, from: &str, to: &str, w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = w;
    let line = Some(MONO_LINE);
    let base = egui::TextFormat { font_id: sans(12.0, 400), color: p.text_faint, line_height: line, valign: egui::Align::Center, ..Default::default() };
    job.append(label, 0.0, egui::TextFormat { font_id: sans(11.0, 400), ..base.clone() });
    let gone = egui::TextFormat { font_id: mono(12.0, 400), strikethrough: Stroke::new(1.0, p.text_faint.gamma_multiply(0.6)), ..base.clone() };
    job.append(if from.is_empty() { "(vide)" } else { from }, 5.0, gone);
    job.append("→", 5.0, base.clone());
    job.append(if to.is_empty() { "(vide)" } else { to }, 5.0, egui::TextFormat { font_id: mono(12.0, 400), color: p.ok, ..base });
    painter.layout_job(job)
}
