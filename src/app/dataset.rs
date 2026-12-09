//! A dataset's settings, as dataset.js has them in the seat: which
//! connection it lives on, which table it writes, what it is called. It
//! saves on demand — half a connection name is a dataset pointing at
//! nothing — and renaming is its own button, since DSS rewrites every recipe
//! that reads or writes the dataset when its name changes.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::form::{self, LINE};
use super::history::History;
use super::schemadiff::SchemaDiff;
use super::kit;
use super::motion::{self, Look, STILL};
use super::theme::{Palette, mono, sans};
use crate::dss::datasets::{DatasetField, DatasetSettings};
use crate::dss::schema::SchemaRefresh;
use crate::ui::Server;
use crate::ui::datasets::DatasetResponse;

/// `.save-state`'s classes.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    Saved,
    Dirty,
    Saving,
    Error,
}

type Read = Task<Result<DatasetResponse, String>>;

/// A schema read from the table, and what it is on its way to.
enum Schema {
    /// The first press on a declared schema: compared, nothing written;
    /// for the dataset named.
    Preview(String, Task<Result<SchemaRefresh, String>>),
    /// Declared where there were no columns (no summary), or replaced by
    /// the comparison's token (its summary).
    Write(Option<String>, Read),
}

/// `#ds-compare`'s views.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Settings,
    Data,
    History,
    Diff,
}

pub(crate) struct Dataset {
    /// The name the panel was opened on, and DSS's once read.
    pub name: String,
    project: String,
    kind: String,
    read: Option<Read>,
    /// The settings as the server last confirmed them.
    held: Option<DatasetResponse>,
    field_name: String,
    storage: Vec<String>,
    desc: String,
    tags: String,
    desc_h: f32,
    status: (State, String),
    note: (String, bool),
    saving: Option<Read>,
    renaming: Option<(String, Read)>,
    scroll: f32,
    cols_scroll: f32,
    /// The badge and the name are travelling from or to another panel.
    pub hide_head: bool,
    /// The case column names are read in (`sqlNames`).
    case: String,
    /// The view on screen, and the one before it with when it changed: the
    /// two crossfade, as a swap in the seat does.
    view: View,
    view_was: (View, f64),
    /// Read once per dataset name.
    history: Option<History>,
    /// The rows, read only when asked for and kept while the panel stays
    /// on this dataset.
    rows: Option<super::datarows::Rows>,
    /// The instances the schema can be compared with, the comparison on
    /// hand, and the list of them under « Compare » while it is open.
    targets: Vec<String>,
    compare: Option<SchemaDiff>,
    compare_menu: Option<egui::Pos2>,
    /// `refresh`: the declared schema read against the table, waiting for
    /// the press that writes it; the read or the write under way; and the
    /// second press to bring into view once the comparison is in.
    refresh: Option<SchemaRefresh>,
    schema: Option<Schema>,
    reveal: bool,
    /// The title turned into its field (`wireInlineRename`), with what is
    /// typed in it; true the first frame, to focus and select it.
    title_edit: Option<(String, bool)>,
    /// The view to show once the settings are read (`data: true`).
    pub open_on: Option<usize>,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
    /// Saved: the flow draws a dataset's card from its connection.
    Saved,
    Renamed { was: String, now: String },
}

impl Dataset {
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str, name: &str, kind: &str) -> Dataset {
        let (s, i, p, n) = (server.clone(), instance.to_string(), project.to_string(), name.to_string());
        let read = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.dataset(&client, &p, &n).await.map_err(|e| format!("{e:#}"))
        });
        Dataset {
            name: name.into(),
            project: project.into(),
            kind: if kind.is_empty() { "dataset".into() } else { kind.into() },
            read: Some(read),
            held: None,
            field_name: name.into(),
            storage: vec![],
            desc: String::new(),
            tags: String::new(),
            desc_h: 46.0,
            status: (State::Plain, tr("Loading…", "Chargement…").into()),
            note: (String::new(), false),
            saving: None,
            renaming: None,
            scroll: 0.0,
            cols_scroll: 0.0,
            hide_head: false,
            case: server.config().sql_names,
            view: View::Settings,
            view_was: (View::Settings, 0.0),
            history: None,
            rows: None,
            targets: server.comparable(instance),
            compare: None,
            compare_menu: None,
            refresh: None,
            schema: None,
            reveal: false,
            title_edit: None,
            open_on: None,
        }
    }

    /// Escape, for what is open in the view on screen; true when
    /// something went and the panel stays.
    pub fn escape(&mut self) -> bool {
        // The title's field keeps its Escape (`stopPropagation`): egui has
        // already taken the focus from it by the time the flow asks.
        if self.title_edit.take().is_some() || self.compare_menu.take().is_some() {
            return true;
        }
        self.view == View::Data && self.rows.as_mut().is_some_and(|r| r.escape())
    }

    /// `.dsettings`: 42 % of the window, 470 at most, or the width pulled
    /// by hand (`slot`), never leaving the flow less than 360.
    pub fn rect(full: Rect) -> Rect {
        let w = super::slot::width((full.width() * 0.42).min(470.0)).min(full.width() - 360.0);
        Rect::from_min_max(pos2(full.right() - 10.0 - w, full.top() + 57.0), pos2(full.right() - 10.0, full.bottom() - 10.0))
    }

    /// The badge and the name, cut short of the state and the cross.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = Self::rect(full);
        let row = panel.top() + 1.0 + 10.0 + 12.0;
        let x = panel.left() + 1.0 + 12.0;
        let b = kit::Badge { text: self.kind.clone(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let nx = x + b.width(painter) + 9.0;
        let state_w = painter.layout_no_wrap(self.status.1.clone(), sans(12.0, 400), p.text).size().x;
        let sx = panel.right() - 1.0 - 10.0 - 24.0 - 9.0 - state_w;
        let font = sans(13.0, 550);
        let name = super::canvas::truncate(&self.name, sx - 5.0 - 5.0 - 9.0 - nx, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
        kit::Head { badge: Some((pos2(x, row), b)), name: (pos2(nx, row), vec![name], 13.0, p.text, 0.0) }
    }

    /// `renamable`: a name DSS will take now.
    fn renamable(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.editable) && self.saving.is_none() && self.renaming.is_none() && self.view == View::Settings
    }

    /// F2: the title turned into its field.
    pub fn start_rename(&mut self) {
        if self.renamable() && self.title_edit.is_none() {
            self.title_edit = Some((self.name.clone(), true));
        }
    }

    /// The title as rename.js has it: `.renamable` under the pointer, a
    /// click for its field (`.input.mono.inline-rename`, 24 px) in the
    /// name's cell, Enter to rename, Escape or a click away to give up.
    /// Answers a rename asked; the name is not painted while it is typed.
    fn title_box(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, full: Rect, h: &mut kit::Head) -> Option<String> {
        if !self.renamable() {
            self.title_edit = None;
            return None;
        }
        let panel = Self::rect(full);
        let (x, row) = (h.name.0.x, h.name.0.y);
        let state_w = painter.layout_no_wrap(self.status.1.clone(), sans(12.0, 400), p.text).size().x;
        let right = panel.right() - 1.0 - 10.0 - 24.0 - 9.0 - state_w - 5.0 - 5.0 - 9.0;
        let title = Rect::from_min_max(pos2(x, row - 13.0 * 1.35 / 2.0), pos2(right, row + 13.0 * 1.35 / 2.0));
        let field = Rect::from_min_max(pos2(x, row - 12.0), pos2(right, row + 12.0));
        let asked = kit::inline_rename(ui, painter, p, ui.make_persistent_id("ds-title"), title, field, &self.name, &mut self.title_edit);
        if self.title_edit.is_some() {
            h.name.1.clear();
        }
        asked
    }

    /// `fill`: the form as the server answered.
    fn fill(&mut self, r: DatasetResponse) {
        let s = &r.settings;
        self.name = s.name.clone();
        self.kind = if s.r#type.is_empty() { "dataset".into() } else { s.r#type.clone() };
        self.field_name = s.name.clone();
        self.storage = s.storage.iter().map(|f| f.value.clone()).collect();
        self.desc = s.short_desc.clone();
        self.tags = s.tags.join(", ");
        if r.editable {
            self.status = (State::Saved, tr("Up to date", "À jour").into());
            self.note = (String::new(), false);
        } else {
            self.status = (State::Plain, tr("Read-only", "Lecture seule").into());
            self.note = (if r.reason.is_empty() { tr("Read-only.", "Lecture seule.").into() } else { r.reason.clone() }, true);
        }
        // The comparison on hand was about the dataset as it was.
        if let Some(c) = &mut self.compare {
            c.stale = true;
        }
        self.refresh = None;
        self.held = Some(r);
    }

    /// `refreshButtons`: the name is the rename's, everything else the save's.
    fn changes(&self) -> (bool, bool) {
        let Some(h) = &self.held else { return (false, false) };
        let s = &h.settings;
        let renamed = !self.field_name.trim().is_empty() && self.field_name.trim() != s.name;
        let storage = s.storage.iter().zip(&self.storage).any(|(f, v)| v.trim() != f.value);
        let saved = storage || self.desc != s.short_desc || form::split_tags(&self.tags) != s.tags;
        (h.editable && renamed, h.editable && saved)
    }

    fn refresh_status(&mut self) {
        if self.saving.is_some() || self.renaming.is_some() || self.schema.is_some() || !self.held.as_ref().is_some_and(|h| h.editable) {
            return;
        }
        // What a save or a rename said stays until something is typed.
        let (r, s) = self.changes();
        if r || s {
            self.status = (State::Dirty, tr("Changed", "Modifié").into());
        } else if self.status.0 == State::Dirty && self.refresh.is_none() {
            self.status = (State::Saved, tr("Up to date", "À jour").into());
        }
    }

    /// The answers in: a read, a save, a rename.
    fn settle(&mut self) -> Option<Ask> {
        if let Some(got) = self.read.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.read = None;
            match got {
                Ok(r) => self.fill(r),
                Err(e) => {
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e, true);
                }
            }
        }
        if let Some(got) = self.saving.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.saving = None;
            match got {
                Ok(r) => {
                    self.fill(r);
                    self.status = (State::Saved, tr("Saved", "Enregistré").into());
                    return Some(Ask::Saved);
                }
                Err(e) => {
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e, true);
                }
            }
        }
        if let Some(ask) = self.settle_schema() {
            return Some(ask);
        }
        let (was, task) = self.renaming.as_mut()?;
        let got = std::mem::replace(task.ready()?, Err(String::new()));
        let was = was.clone();
        self.renaming = None;
        match got {
            Ok(r) => {
                self.fill(r);
                self.status = (State::Saved, tr("Renamed", "Renommé").into());
                self.note = (tr(format!("{was} is now {}. The scripts that read it followed.", self.name), format!("{was} est désormais {}. Les scripts qui le lisent ont suivi.", self.name)), false);
                Some(Ask::Renamed { was, now: self.name.clone() })
            }
            Err(e) => {
                self.status = (State::Error, tr("Failed", "Échec").into());
                self.note = (e, true);
                None
            }
        }
    }

    /// The schema's answers: a comparison to show, or the columns written.
    fn settle_schema(&mut self) -> Option<Ask> {
        match self.schema.as_mut()? {
            Schema::Preview(name, task) => {
                let got = std::mem::replace(task.ready()?, Err(String::new()));
                let same = *name == self.name;
                self.schema = None;
                match got {
                    // The panel has since moved to another name: an answer
                    // about the one it left.
                    _ if !same => {}
                    Ok(r) if r.identical => {
                        self.status = (State::Saved, tr("Up to date", "À jour").into());
                        self.note = (tr(format!("The declared schema is table {}'s.", r.table), format!("Le schéma déclaré est celui de la table {}.", r.table)), false);
                    }
                    Ok(r) => {
                        self.status = (State::Dirty, tr("To replace", "À remplacer").into());
                        self.note = (format!("{} : {}.", r.table, r.summary), true);
                        self.refresh = Some(r);
                        self.reveal = true;
                    }
                    Err(e) => self.schema_failed(e),
                }
                None
            }
            Schema::Write(summary, task) => {
                let got = std::mem::replace(task.ready()?, Err(String::new()));
                let summary = summary.take();
                self.schema = None;
                match got {
                    // `takeColumns`: the columns, and nothing else of the
                    // answer — refilling the form would drop what is typed.
                    Ok(r) => {
                        let h = self.held.as_mut()?;
                        h.settings.columns = r.settings.columns;
                        self.refresh = None;
                        if let Some(c) = &mut self.compare {
                            c.stale = true;
                        }
                        self.note = match summary {
                            Some(s) => {
                                self.status = (State::Saved, tr("Schema replaced", "Schéma remplacé").into());
                                (tr(format!("Schema read again from the table: {s}."), format!("Schéma relu depuis la table : {s}.")), false)
                            }
                            None => {
                                self.status = (State::Saved, tr("Schema declared", "Schéma déclaré").into());
                                (tr(format!("{} columns read from the table.", h.settings.columns.len()), format!("{} colonnes lues dans la table.", h.settings.columns.len())), false)
                            }
                        };
                        Some(Ask::Saved)
                    }
                    Err(e) => {
                        self.schema_failed(e);
                        None
                    }
                }
            }
        }
    }

    fn schema_failed(&mut self, e: String) {
        self.status = (State::Error, tr("Failed", "Échec").into());
        self.note = (e, true);
        self.refresh = None;
    }

    /// `#ds-infer`'s press: replace what is compared, compare a declared
    /// schema, or declare one where there is none.
    fn read_schema(&mut self, server: &Server, ctx: &egui::Context, instance: &str) {
        let Some(h) = &self.held else { return };
        let (s, i, p, n) = (server.clone(), instance.to_string(), self.project.clone(), h.settings.name.clone());
        if let Some(r) = self.refresh.as_ref() {
            let (token, summary) = (r.token.clone(), r.summary.clone());
            self.status = (State::Saving, tr("Replacing…", "Remplacement…").into());
            self.schema = Some(Schema::Write(Some(summary), Task::spawn(ctx, async move {
                let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                s.write_dataset_schema(&client, &p, &n, &token).await.map_err(|(_, e)| e.said())
            })));
            return;
        }
        self.status = (State::Saving, tr("Reading the table…", "Lecture de la table…").into());
        if h.settings.columns.is_empty() {
            self.schema = Some(Schema::Write(None, Task::spawn(ctx, async move {
                let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                s.write_dataset_schema(&client, &p, &n, "").await.map_err(|(_, e)| e.said())
            })));
        } else {
            let name = n.clone();
            self.schema = Some(Schema::Preview(name, Task::spawn(ctx, async move {
                let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                s.preview_dataset_schema(&client, &p, &n).await.map_err(|(_, e)| e.said())
            })));
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, full: Rect) -> Option<Ask> {
        let mut asked = self.settle();
        let panel = Self::rect(full);
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.make_persistent_id("dsettings"), Sense::click_and_drag());

        // `.editor-head`: the type, the name, the state, the cross; the views
        // under them.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(panel.width() - 2.0, 80.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let row = head.top() + 10.0 + 12.0;
        if !self.hide_head {
            let mut h = self.head(&painter, p, full);
            if let Some(to) = self.title_box(ui, &painter, p, full, &mut h) {
                self.rename(server, ui.ctx(), instance, &to);
            }
            h.paint(&painter);
        }
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if super::editor::icon_button(ui, &painter, p, close, "ds-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            asked = Some(Ask::Close);
        }
        let (kind, text) = &self.status;
        let color = match kind {
            State::Saved => p.ok,
            State::Dirty => p.warn,
            State::Saving => p.text_dim,
            State::Error => p.danger,
            State::Plain => p.text_faint,
        };
        let sg = painter.layout_no_wrap(text.clone(), sans(12.0, 400), color);
        let sx = close.left() - 9.0 - sg.size().x;
        painter.galley(pos2(sx, row - sg.size().y / 2.0), sg, color);
        if !text.is_empty() {
            painter.circle_filled(pos2(sx - 5.0 - 2.5, row), 2.5, color);
        }
        // Compare only where there is another instance, named after the
        // one compared once there is a comparison.
        let against = self.compare.as_ref().map_or(tr("Compare", "Comparer"), |c| c.instance.as_str());
        let views = [tr("Settings", "Réglages"), tr("Data", "Données"), tr("History", "Historique"), against];
        let views = &views[..if self.targets.is_empty() { 3 } else { 4 }];
        let pressed = match self.view {
            View::Settings => 0,
            View::Data => 1,
            View::History => 2,
            View::Diff => 3,
        };
        let (seg, view) = kit::seg(ui, &painter, p, pos2(head.left() + 12.0, head.top() + 10.0 + 24.0 + 8.0), ui.make_persistent_id("ds-view"), views, Some(pressed));
        let now = ui.input(|i| i.time);
        let view = view.or_else(|| if self.held.is_some() { self.open_on.take() } else { None });
        match view.filter(|_| self.held.is_some()) {
            Some(0) => self.show(View::Settings, now),
            Some(1) => {
                self.show(View::Data, now);
                if self.rows.as_ref().is_none_or(|r| r.name != self.name) {
                    self.rows = Some(super::datarows::Rows::new(server, instance, &self.project, &self.name));
                }
                if let Some(r) = &mut self.rows {
                    r.show(server, ui.ctx());
                }
            }
            Some(2) => {
                self.show(View::History, now);
                if self.history.as_ref().is_none_or(|h| h.name != self.name) {
                    self.history = Some(History::open(server, ui.ctx(), instance, &self.project, "dataset", &self.name, ""));
                }
            }
            // Already read against the one instance, and nothing saved since:
            // shown again rather than read twice.
            Some(3) if self.targets.len() == 1 && self.compare.as_ref().is_some_and(|c| c.fresh()) => self.show(View::Diff, now),
            Some(3) if self.targets.len() == 1 => {
                let to = self.targets[0].clone();
                self.compare_against(server, ui.ctx(), instance, &to, now);
            }
            Some(3) => {
                let w = 9.0 + painter.layout_no_wrap(against.into(), sans(12.0, 500), p.text).size().x + 9.0;
                self.compare_menu = Some(pos2(seg.right() - 3.0 - w, seg.center().y + 11.0 + 6.0));
            }
            _ => {}
        }
        if let Some(at) = self.compare_menu {
            let entries: Vec<kit::Entry> = std::iter::once(kit::Entry::Head(tr("Compare this schema with", "Comparer ce schéma à").into())).chain(self.targets.iter().map(kit::Entry::item)).collect();
            if let Some(picked) = kit::menu(ui, p, ui.make_persistent_id("ds-compare-menu"), at, &entries) {
                self.compare_menu = None;
                if let Some(i) = picked {
                    let to = self.targets[i - 1].clone();
                    self.compare_against(server, ui.ctx(), instance, &to, now);
                }
            }
        }

        // `.editor-foot`: the note, and the one button, the settings' alone.
        let (renamed, changed) = self.changes();
        if self.view == View::Data
            && let Some(r) = &self.rows
        {
            self.note = r.note.clone();
        }
        if self.view == View::Diff
            && let Some(n) = self.compare.as_ref().and_then(|c| c.note())
        {
            self.note = n;
        }
        let label = tr("Save", "Enregistrer");
        let with_save = self.view == View::Settings;
        let bw = if with_save { painter.layout_no_wrap(label.into(), sans(13.0, 500), p.text).size().x + 20.0 } else { -10.0 };
        let inner = panel.width() - 2.0 - 20.0;
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&self.note.0), egui::TextFormat { font_id: sans(12.0, 400), color: note_color, line_height: Some(12.0 * 1.4), extra_letter_spacing: kit::TRACK, ..Default::default() });
        job.wrap.max_width = inner - bw - 10.0;
        let note = painter.layout_job(job);
        let content = if with_save { note.size().y.max(27.0) } else { note.size().y };
        let foot = Rect::from_min_max(pos2(panel.left() + 1.0, panel.bottom() - 1.0 - 9.0 - content - 9.0), panel.max - vec2(1.0, 1.0));
        painter.hline(panel.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
        let note_h = note.size().y;
        painter.galley(pos2(foot.left() + 10.0, foot.center().y - note_h / 2.0), note, note_color);
        if with_save {
            let save = Rect::from_min_size(pos2(foot.right() - 10.0 - bw, foot.center().y - 13.5), vec2(bw, 27.0));
            let id = ui.make_persistent_id("ds-save");
            let resp = ui.interact(save, id, Sense::click());
            let hover = kit::fade(ui, id, resp.hovered());
            painter.rect_filled(save, kit::RADIUS_SM, kit::mix(p.accent, kit::accent_hover(p), hover));
            painter.text(save.center(), Align2::CENTER_CENTER, label, sans(13.0, 500), egui::Color32::WHITE);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() && changed && self.saving.is_none() {
                self.save(server, ui.ctx(), instance);
            }
        }

        // The view, the one left fading out under it for 170 ms.
        let body = Rect::from_min_max(pos2(panel.left() + 1.0, head.bottom() + 1.0), pos2(panel.right() - 1.0, foot.top() - 1.0));
        let t = ((now - self.view_was.1) / 0.17).clamp(0.0, 1.0) as f32;
        if t < 1.0 && self.view_was.0 != self.view {
            ui.ctx().request_repaint();
            let was = self.view_was.0;
            ui.push_id("ds-view-was", |ui| {
                let pic = motion::begin(ui, Look { opacity: 1.0 - t, ..STILL });
                self.body(ui, server, p, body, was, instance, renamed);
                motion::end(ui, pic);
            });
        }
        let pic = motion::begin(ui, Look { opacity: if self.view_was.0 != self.view { t } else { 1.0 }, ..STILL });
        self.body(ui, server, p, body, self.view, instance, renamed);
        motion::end(ui, pic);
        if self.view == View::Settings {
            self.refresh_status();
        }
        super::slot::grip(ui, p, server, panel, full);
        asked
    }

    /// One view's body in `body`.
    #[allow(clippy::too_many_arguments)]
    fn body(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, body: Rect, view: View, instance: &str, renamed: bool) {
        match view {
            View::Settings => {
                let (rename, infer) = self.settings_ui(ui, p, body);
                if rename && renamed && self.renaming.is_none() {
                    let to = self.field_name.trim().to_string();
                    self.rename(server, ui.ctx(), instance, &to);
                }
                if infer {
                    self.read_schema(server, ui.ctx(), instance);
                }
            }
            View::Data => {
                if let Some(r) = &mut self.rows {
                    r.ui(ui, server, p, body, &self.case);
                }
            }
            View::History => {
                if let Some(h) = &mut self.history {
                    h.ui(ui, server, p, body, None);
                }
            }
            View::Diff => {
                if let Some(c) = &mut self.compare {
                    c.ui(ui, p, body, instance, &self.name, &self.case);
                }
            }
        }
    }

    /// `compareAgainst`: the schema here and on `against`.
    fn compare_against(&mut self, server: &Server, ctx: &egui::Context, instance: &str, against: &str, now: f64) {
        self.compare = Some(SchemaDiff::read(server, ctx, instance, against, &self.project, &self.name));
        self.show(View::Diff, now);
    }

    /// `showSettings`, `showHistoryView`: the state and the note each view
    /// says, the save only under the settings.
    fn show(&mut self, view: View, now: f64) {
        if self.view != view {
            self.view_was = (self.view, now);
            self.view = view;
        }
        let editable = self.held.as_ref().is_some_and(|h| h.editable);
        match view {
            View::Settings => {
                self.note = (String::new(), false);
                self.status = (State::Plain, if editable { String::new() } else { tr("Read-only", "Lecture seule").into() });
            }
            // The pressed segment already says which view this is; the room
            // goes to the name.
            View::Data => self.status = (State::Plain, String::new()),
            View::History => {
                self.status = (State::Plain, String::new());
                self.note = (tr("Read from the project's Git history · read-only.", "Lu dans l'historique Git du projet · lecture seule.").into(), false);
            }
            View::Diff => {
                self.status = (State::Plain, tr("Comparison", "Comparaison").into());
                self.note = (String::new(), false);
            }
        }
    }

    /// `.ds-body`, scrolling: Identity, Storage, Description, Columns.
    /// Answers whether a rename was asked, and a read of the table.
    fn settings_ui(&mut self, ui: &mut egui::Ui, p: &Palette, body: Rect) -> (bool, bool) {
        let painter = ui.painter_at(body);
        let Some(held) = self.held.take() else {
            return (false, false);
        };
        let asked = self.form(ui, &painter, p, body, &held);
        self.held = Some(held);
        asked
    }

    fn form(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, body: Rect, held: &DatasetResponse) -> (bool, bool) {
        let s = &held.settings;
        let editable = held.editable && self.saving.is_none() && self.renaming.is_none();
        let x = body.left() + 14.0;
        let w = body.width() - 28.0;
        let mut y = body.top() + 4.0 - self.scroll;
        let rule = |y: f32| painter.hline(x..=x + w, y, Stroke::new(1.0, p.border));

        // `Identity`.
        y += 13.0;
        form::legend(painter, p, x, y, tr("Identity", "Identité"), "");
        y += LINE + 9.0;
        form::label(painter, p, x, y, tr("Name", "Nom"));
        y += LINE + 5.0;
        let (bottom, rename) = form::name_row(ui, painter, p, x, y, w, &mut self.field_name, editable, "ds-name");
        y = bottom + 5.0 + 6.0;
        y += form::hint(painter, p, x, y, w, tr("Renaming also rewrites the scripts that read or write this dataset.", "Renommer réécrit aussi les scripts qui lisent ou écrivent ce dataset."), false) + 13.0;
        rule(y);
        y += 1.0;

        // `Storage`: the fields the dataset has, in the server's order, two
        // to a row unless one is wide; the grid's 11 px margin is the
        // legend's 9 collapsed into it.
        y += 13.0;
        form::legend(painter, p, x, y, tr("Storage", "Stockage"), "");
        y += LINE + 11.0;
        let half = (w - 11.0) / 2.0;
        let mut col = 0;
        for (k, f) in s.storage.iter().enumerate() {
            if f.wide && col == 1 {
                col = 0;
                y += LINE + 5.0 + 29.0 + 11.0;
            }
            let (fx, fw) = if f.wide { (x, w) } else { (x + col as f32 * (half + 11.0), half) };
            form::label(painter, p, fx, y, &f.label);
            let r = Rect::from_min_size(pos2(fx, y + LINE + 5.0), vec2(fw, 29.0));
            if let Some(v) = self.storage.get_mut(k) {
                let resp = kit::input(ui, painter, p, r, ui.make_persistent_id(("ds-p", &f.key)), v, "", mono(12.0, 400), vec2(10.0, 0.0), editable, None);
                // The connection is the only field with suggestions: the
                // connections this project's own datasets already sit on.
                if f.key == "connection" && editable {
                    kit::suggest(ui, painter, p, &resp, r, v, &held.connections);
                }
            }
            if f.wide || col == 1 {
                col = 0;
                y += LINE + 5.0 + 29.0 + 11.0;
            } else {
                col = 1;
            }
        }
        if col == 1 {
            y += LINE + 5.0 + 29.0 + 11.0;
        }
        y -= 11.0;
        if s.managed {
            y += 6.0;
            y += form::hint(painter, p, x, y, w, tr("Managed dataset: DSS owns the data as much as the definition. Changing its connection does not move what is already written.", "Dataset managé : DSS possède les données autant que la définition. Changer sa connexion ne déplace pas ce qui est déjà écrit."), false);
        }
        y += 13.0;
        rule(y);
        y += 1.0;

        // `Description`.
        y += 13.0;
        form::legend(painter, p, x, y, "Description", "");
        y += LINE + 9.0;
        y = form::describe(ui, painter, p, x, y, w, &mut self.desc, &mut self.desc_h, &mut self.tags, editable, tr("What is this dataset for?", "À quoi sert ce dataset ?"), "ds");
        y += 13.0;
        rule(y);
        y += 1.0;

        // `Columns`: the declared schema, read-only — the recipe upstream
        // writes it — at most 210 px of it, scrolling on its own; while a
        // read of the table waits to be written, the comparison in its place.
        y += 13.0;
        let count = if s.columns.is_empty() { String::new() } else { s.columns.len().to_string() };
        form::legend(painter, p, x, y, tr("Columns", "Colonnes"), &count);
        y += LINE + 9.0;
        let row_h = 3.0 + LINE + 3.0 + 1.0;
        let n = self.refresh.as_ref().map_or(s.columns.len(), |r| r.columns.len());
        let all = if n == 0 { LINE } else { n as f32 * row_h - 1.0 };
        let list = Rect::from_min_size(pos2(x, y), vec2(w, all.min(210.0)));
        if ui.rect_contains_pointer(list.intersect(body)) && all > 210.0 {
            self.cols_scroll = (self.cols_scroll - ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))).clamp(0.0, all - 210.0);
        }
        self.cols_scroll = self.cols_scroll.min((all - 210.0).max(0.0));
        let lp = painter.with_clip_rect(list.intersect(body));
        if n == 0 {
            lp.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, tr("No column declared.", "Aucune colonne déclarée."), sans(12.0, 400), p.text_faint);
        }
        for k in 0..n {
            let top = y + k as f32 * row_h - self.cols_scroll;
            let mid = top + 3.0 + LINE / 2.0;
            if let Some(r) = &self.refresh {
                refresh_row(&lp, p, Rect::from_min_size(pos2(x, top), vec2(w, row_h)), &r.columns[k], &self.case);
            } else {
                let c = &s.columns[k];
                lp.text(pos2(x, mid), Align2::LEFT_CENTER, super::sample::col_name(&c.name, &self.case), mono(12.0, 400), p.text);
                lp.text(pos2(x + w, mid + 0.5), Align2::RIGHT_CENTER, &c.r#type, mono(11.0, 400), p.text_faint);
            }
            if k + 1 < n {
                lp.hline(x..=x + w, top + row_h - 0.5, Stroke::new(1.0, p.border));
            }
        }
        y = list.bottom() + 6.0;
        // `renderSchemaActions`: a table no recipe fills declares its
        // columns from the table — once when there are none, again in two
        // presses when it has changed; a managed dataset's are its recipe's.
        let declared = !s.columns.is_empty();
        let hint = match (!s.managed && s.reads_table, self.refresh.is_some()) {
            (true, true) => tr("Replacing writes the table's columns, in its order; those the schema already declared keep their comment.", "Remplacer écrit les colonnes de la table, dans son ordre ; celles que le schéma déclarait déjà gardent leur commentaire."),
            (true, false) => tr("This dataset reads a table nothing in the flow writes: its schema is read again from the table.", "Ce dataset lit une table que rien dans le flow n'écrit : son schéma se relit depuis la table."),
            _ => tr("The schema is written by the script that produces this dataset.", "Le schéma est écrit par le script qui produit ce dataset."),
        };
        y += form::hint(painter, p, x, y, w, hint, false);
        let mut infer = false;
        if held.editable && !s.managed && (s.reads_table || !declared) {
            let label = if self.refresh.is_some() {
                tr("Replace the schema", "Remplacer le schéma")
            } else if declared {
                tr("Read again from the table", "Relire depuis la table")
            } else {
                tr("Read the schema from the table", "Lire le schéma depuis la table")
            };
            y += 8.0;
            let bw = kit::tiny_width(painter, p, label);
            let busy = self.schema.is_some();
            infer = kit::tiny(ui, painter, p, Rect::from_min_size(pos2(x, y), vec2(bw, 20.0)), ui.make_persistent_id("ds-infer"), label, self.refresh.is_some()) && !busy;
            // Hidden while the replace is under way, as the page does.
            let replacing = matches!(self.schema, Some(Schema::Write(Some(_), _)));
            if self.refresh.is_some() && !replacing {
                let cw = kit::tiny_width(painter, p, tr("Cancel", "Annuler"));
                if kit::tiny(ui, painter, p, Rect::from_min_size(pos2(x + bw + 6.0, y), vec2(cw, 20.0)), ui.make_persistent_id("ds-infer-cancel"), tr("Cancel", "Annuler"), false) {
                    self.refresh = None;
                    self.note = (String::new(), false);
                    self.status = (State::Saved, tr("Up to date", "À jour").into());
                }
            }
            y += 20.0;
            // `scrollIntoView({ block: "nearest" })`: the second press is
            // under the list it is about, often below the fold.
            // Painted where it was this frame: the next one shows it moved.
            if std::mem::take(&mut self.reveal) && y > body.bottom() {
                self.scroll += y - body.bottom();
                ui.ctx().request_repaint();
            }
        }
        y += 13.0 + 14.0;

        // The body scrolls as one, what is under the pointer first.
        let content = y + self.scroll - body.top();
        if ui.rect_contains_pointer(body) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
        (rename, infer)
    }

    /// The save: the storage, the description and the tags, together.
    fn save(&mut self, server: &Server, ctx: &egui::Context, instance: &str) {
        let Some(h) = &self.held else { return };
        let settings = DatasetSettings {
            name: h.settings.name.clone(),
            storage: h.settings.storage.iter().zip(&self.storage).map(|(f, v)| DatasetField { key: f.key.clone(), label: String::new(), value: v.trim().to_string(), ..Default::default() }).collect(),
            short_desc: self.desc.clone(),
            tags: form::split_tags(&self.tags),
            ..Default::default()
        };
        let (s, i, p, n) = (server.clone(), instance.to_string(), self.project.clone(), h.settings.name.clone());
        self.status = (State::Saving, tr("Saving…", "Enregistrement…").into());
        self.saving = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.save_dataset(&client, &p, &n, &settings).await.map_err(|(_, e)| e.said())
        }));
    }

    /// `renameDataset`: every recipe around it rewritten by DSS.
    fn rename(&mut self, server: &Server, ctx: &egui::Context, instance: &str, to: &str) {
        let Some(h) = &self.held else { return };
        let (was, to) = (h.settings.name.clone(), to.to_string());
        let (s, i, p, n, t) = (server.clone(), instance.to_string(), self.project.clone(), was.clone(), to.clone());
        self.status = (State::Saving, tr("Renaming…", "Renommage…").into());
        self.renaming = Some((
            was,
            Task::spawn(ctx, async move {
                let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                s.rename_dataset(&client, &p, &n, &t).await.map_err(|(_, e)| e.said())
            }),
        ));
    }
}

/// `refreshRow`: one column of the table read against the declared schema,
/// with the marks and tints of the instance comparison — here the table,
/// there the schema, so a changed type reads from there to here.
fn refresh_row(lp: &egui::Painter, p: &Palette, row: Rect, c: &crate::dss::schema::ColumnDiff, case: &str) {
    let (tint, mark) = match c.kind.as_str() {
        "+" => (Some(p.ok.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.ok),
        "-" => (Some(p.danger.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.danger),
        "~" => (Some(p.warn.gamma_multiply(0.14)), p.warn),
        _ => (None, p.text_faint),
    };
    if let Some(t) = tint {
        lp.rect_filled(row, 0.0, t);
    }
    let mid = row.top() + 3.0 + LINE / 2.0;
    // `padding: 3px 6px`, the mark 1ch wide, the li's 10 px gap.
    let x = row.left() + 6.0;
    let font = mono(12.0, 400);
    let ch = lp.layout_no_wrap("0".into(), font.clone(), p.text).size().x;
    lp.text(pos2(x, mid), Align2::LEFT_CENTER, c.kind.trim(), font.clone(), mark);
    let or_q = |t: &str| if t.is_empty() { "?".to_string() } else { t.to_string() };
    let ty = if c.kind == "~" { format!("{} → {}", or_q(&c.there_type), or_q(&c.here_type)) } else if c.here_type.is_empty() { c.there_type.clone() } else { c.here_type.clone() };
    let tg = lp.layout_no_wrap(ty, mono(11.0, 400), p.text_faint);
    let end = row.right() - 6.0;
    let tw = tg.size().x;
    lp.galley(pos2(end - tw, mid + 0.5 - tg.size().y / 2.0), tg, p.text_faint);
    let moved = c.moved.then(|| lp.layout_no_wrap(tr("moved", "déplacée").into(), sans(11.0, 400), p.warn));
    let name_x = x + ch + 10.0;
    let room = end - tw - 10.0 - name_x - moved.as_ref().map_or(0.0, |g| 10.0 + g.size().x);
    let gone = c.kind == "-";
    let color = if gone { p.text_dim } else { p.text };
    let shown = super::canvas::truncate(&super::sample::col_name(&c.name, case), room, |t| lp.layout_no_wrap(t.into(), font.clone(), color).size().x);
    let ng = lp.layout_no_wrap(shown, font, color);
    let nw = ng.size().x;
    lp.galley(pos2(name_x, mid - ng.size().y / 2.0), ng, color);
    if gone {
        lp.hline(name_x..=name_x + nw, mid + 0.5, Stroke::new(1.0, color));
    }
    if let Some(g) = moved {
        lp.galley(pos2(name_x + nw + 10.0, mid + 0.5 - g.size().y / 2.0), g, p.warn);
    }
}
