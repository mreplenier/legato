//! The recipe editor, as editor.js and app.css's `.editor` have it: the
//! recipe's type and name, its save state, the code, and the footer's
//! actions. Ctrl+S saves, against the code read, so that someone else's save
//! meanwhile is said rather than overwritten. "Settings" puts the recipe's
//! name, description and tags in the code's place (recipe_settings.rs),
//! "History" the saves that touched it (history.rs), "Compare" the same
//! recipe on another instance (compare.rs). Run raises the query's
//! result under the code (run.rs).

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::code::CodeField;
use super::compare::{self, Compare};
use super::history::History;
use super::kit;
use super::motion::{self, Look, STILL};
use super::recipe_settings::Settings;
use super::run::{self, Answer, Run};
use super::theme::{Palette, sans};
use crate::dss::sqllint::LintContext;
use crate::ui::Server;
use crate::ui::history::{RestoreResponse, restore_version};
use crate::ui::recipes::{RecipeResponse, Saved};

/// `unsaved()`, `conflict()`.
fn unsaved() -> &'static str {
    tr("Not saved", "Non enregistré")
}

fn conflict() -> &'static str {
    tr("Changed elsewhere — Ctrl+S overwrites", "Modifiée ailleurs — Ctrl+S écrase")
}

fn hint() -> &'static str {
    tr("Ctrl+S saves. : columns · :: tables.", "Ctrl+S enregistre. : colonnes · :: tables.")
}

/// `.save-state`'s classes.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    Saved,
    Dirty,
    Saving,
    Error,
}

pub(crate) struct Editor {
    pub name: String,
    read: Task<Result<RecipeResponse, String>>,
    field: Option<CodeField>,
    recipe_type: String,
    /// The code as DSS last gave it: what a save says it started from.
    base: String,
    /// The code DSS holds after someone else's save, once a save found it.
    conflict: Option<String>,
    saving: Option<(String, Task<Result<Saved, String>>)>,
    status: (State, String),
    note: (String, bool),
    assist: Assist,
    leave: Leave,
    /// When the question went up, for its entrance.
    leave_since: f64,
    /// The badge and the name are travelling from or to another panel
    /// (motion.rs): drawn by the morph, not here.
    pub hide_head: bool,
    /// Whether the code may be edited, and why not.
    editable: bool,
    reason: String,
    /// The view on screen, and the one before it with when it changed: the
    /// two crossfade, as a morph in place does.
    view: View,
    view_was: (View, f64),
    settings: Option<Settings>,
    /// The title turned into its field (`titleRename`).
    title_edit: Option<(String, bool)>,
    /// The view to show once the recipe is read (`settings: true`).
    pub open_on: Option<usize>,
    settings_saving: Option<Task<Result<RecipeResponse, String>>>,
    /// A rename asked for while code was unsaved: it waits on the save.
    rename_to: Option<String>,
    renaming: Option<(String, Task<Result<(), String>>)>,
    /// Read once per recipe, and again after a save or a rename.
    history: Option<History>,
    /// A version being read back, and how the note names it.
    restoring: Option<(String, Task<Result<RestoreResponse, String>>)>,
    /// The other instances with a key, and the comparison asked of one.
    targets: Vec<String>,
    compare: Option<Compare>,
    /// "Compare this code with", open under the button.
    compare_menu: Option<Rect>,
    run: Run,
    /// The sheet's height as pulled, remembered under `RUN_H`.
    run_h: Option<f32>,
    /// Its width beside the code, under `RUN_W`.
    run_w: Option<f32>,
}

/// What the code field gets from around it: the lint once typing settles,
/// with a refused run's marks, the completion, the find bar. The recipe
/// editor's and the console's, as lint.js and complete.js serve both.
#[derive(Default)]
pub(crate) struct Assist {
    /// The tables the query reads, for the lint's column checks and the
    /// completion.
    pub inputs: Vec<crate::dss::completion::InputSchema>,
    /// The variables a `${` completes with.
    pub vars: Vec<crate::dss::variables::VarRow>,
    pub completion: Option<super::complete::Completion>,
    pub find: super::find::Find,
    /// The text the lint last read; it reads again once typing settles.
    pub linted: Option<String>,
    changed_at: f64,
    /// A refused run's marks, and the text they are about.
    pub run_marks: Option<(String, Vec<super::code::Mark>)>,
}

const RUN_H: &str = "legato.runDockH";
const RUN_W: &str = "legato.runDockW";
const RUN_LAYOUT: &str = "legato.runLayout";

/// `#editor-compare`'s views.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Code,
    Settings,
    History,
    Compare,
}

/// `promptLeave` and `askLeave`: the question before unsaved code goes.
#[derive(Clone, Copy, PartialEq)]
enum Leave {
    No,
    /// The sheet is up; "stay" is offered when the leaving can be called off.
    Asking { cancellable: bool },
    /// "Save" was chosen: the panel goes once DSS holds the code.
    /// `again` when a save was already in flight: what was typed since goes
    /// in a second one.
    Saving { again: bool },
}

/// `SETTLE_MS`: how long typing pauses before the lint reads again.
const SETTLE_S: f64 = 0.35;

/// What the editor asks of the flow.
pub(crate) enum Ask {
    Close,
    OpenInDss,
    /// The unsaved code is settled, saved or given up on: the panel can go.
    Left,
    /// "Keep editing", or a save that failed: the panel stays.
    Stayed,
    /// DSS now knows the recipe by another name.
    Renamed { was: String, now: String },
    /// "Keep beside": this recipe, read-only, beside the next one.
    KeepBeside,
    /// "Columns": the lineage of what it writes, or back to the flow.
    Columns,
}

impl Editor {
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str, name: &str) -> Editor {
        let (s, i, p, n) = (server.clone(), instance.to_string(), project.to_string(), name.to_string());
        let read = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.recipe(&client, &p, &n).await.map_err(|e| format!("{e:#}"))
        });
        Editor {
            name: name.into(),
            read,
            field: None,
            recipe_type: String::new(),
            base: String::new(),
            conflict: None,
            saving: None,
            status: (State::Plain, tr("Loading…", "Chargement…").into()),
            note: (hint().into(), false),
            assist: Assist::default(),
            leave: Leave::No,
            leave_since: 0.0,
            hide_head: false,
            editable: false,
            title_edit: None,
            open_on: None,
            reason: String::new(),
            view: View::Code,
            view_was: (View::Code, 0.0),
            settings: None,
            settings_saving: None,
            rename_to: None,
            renaming: None,
            history: None,
            restoring: None,
            targets: server.comparable(instance),
            compare: None,
            compare_menu: None,
            run: Run::beside(server.prefs.snapshot().get(RUN_LAYOUT).is_some_and(|v| v == "side")),
            run_h: server.prefs.snapshot().get(RUN_H).and_then(|v| v.parse().ok()),
            run_w: server.prefs.snapshot().get(RUN_W).and_then(|v| v.parse().ok()),
        }
    }

    /// `.editor`: as wide as 52 % of the window, 660 at most, and never
    /// leaving the flow less than 360; with its result beside the code
    /// (`wide` 1), 86 % and 1180 at most, the same way. A width pulled by
    /// hand (`slot`) is the same at both ends, and then nothing widens.
    pub fn width(full: Rect, wide: f32) -> f32 {
        let narrow = super::slot::width((full.width() * 0.52).min(660.0));
        let w = narrow + wide * (super::slot::width((full.width() * 0.86).min(1180.0)) - narrow);
        w.min(full.width() - 360.0)
    }

    /// How far the panel has opened out for its result beside the code.
    pub fn wide(&self, now: f64) -> f32 {
        let (side, open) = self.run.layout(now);
        side * open
    }

    pub fn rect(full: Rect, wide: f32) -> Rect {
        let w = Self::width(full, wide);
        Rect::from_min_max(pos2(full.right() - 10.0 - w, full.top() + 57.0), pos2(full.right() - 10.0, full.bottom() - 10.0))
    }

    /// `.editor-head`'s badge and name: the recipe's type, then its name in
    /// 13 px 550, cut short of the save state, which sits left of the two
    /// buttons.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = Self::rect(full, self.wide(painter.ctx().input(|i| i.time)));
        let row = panel.top() + 1.0 + 10.0 + 12.0;
        let mut x = panel.left() + 1.0 + 12.0;
        let badge = (!self.recipe_type.is_empty()).then(|| {
            let b = kit::Badge { text: self.recipe_type.clone(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
            let at = pos2(x, row);
            x += b.width(painter) + 9.0;
            (at, b)
        });
        let state_w = painter.layout_no_wrap(self.status.1.clone(), sans(12.0, 400), p.text).size().x;
        let sx = panel.right() - 1.0 - 10.0 - 24.0 - 9.0 - 24.0 - 9.0 - state_w;
        let font = sans(13.0, 550);
        let name = super::canvas::truncate(&self.name, sx - 5.0 - 5.0 - 9.0 - x, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
        kit::Head { badge, name: (pos2(x, row), vec![name], 13.0, p.text, 0.0) }
    }

    pub fn recipe_type(&self) -> &str {
        &self.recipe_type
    }

    pub fn dirty(&self) -> bool {
        self.field.as_ref().is_some_and(|f| f.text != self.base)
    }

    /// `settleUnsaved`: puts the question up, once.
    pub fn ask_leave(&mut self, ctx: &egui::Context, cancellable: bool) {
        if self.leave == Leave::No {
            self.leave = Leave::Asking { cancellable };
            self.leave_since = ctx.input(|i| i.time);
            self.assist.completion = None;
            ctx.request_repaint();
        }
    }

    /// Escape: a menu, then the result's sheet, go before the panel; true
    /// when one did.
    pub fn escape(&mut self, now: f64) -> bool {
        self.title_edit.take().is_some() || self.compare_menu.take().is_some() || self.run.escape(now)
    }

    /// `allowed`: the recipe's settings may be written, and no rename is
    /// already under way.
    fn renamable(&self) -> bool {
        self.settings.as_ref().is_some_and(|st| st.editable) && self.renaming.is_none() && self.rename_to.is_none()
    }

    /// F2, `renameInEditor`.
    pub fn start_rename(&mut self) {
        if self.renamable() && self.title_edit.is_none() {
            self.title_edit = Some((self.name.clone(), true));
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, project: &str, full: Rect) -> Option<Ask> {
        let mut asked = None;
        // The keys behind the sheet do nothing while it is up: Escape is
        // "stay", Enter the focused "Save".
        if let Leave::Asking { cancellable } = self.leave {
            let (esc, enter) = ui.input_mut(|i| {
                let keys = (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter));
                i.events.clear();
                keys
            });
            if esc && cancellable {
                self.leave = Leave::No;
                asked = Some(Ask::Stayed);
            } else if enter {
                asked = self.leave_with(true, server, ui.ctx(), instance, project);
            }
        }
        if self.field.is_none()
            && let Some(got) = self.read.ready()
        {
            match got {
                Ok(r) => {
                    self.recipe_type = r.r#type.clone();
                    self.base = r.payload.clone();
                    self.field = Some(CodeField::new(r.payload.clone(), !r.editable));
                    self.assist.inputs = r.inputs.clone();
                    self.assist.vars = r.known.clone();
                    self.editable = r.editable;
                    self.reason = r.reason.clone();
                    self.settings = Some(Settings::new(r));
                    self.status = if r.editable { (State::Saved, tr("Up to date", "À jour").into()) } else { (State::Plain, tr("Read-only", "Lecture seule").into()) };
                    if !r.editable {
                        self.note = (r.reason.clone(), true);
                    }
                }
                Err(e) => {
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e.clone(), true);
                }
            }
        }
        let saved = self.saved();
        self.restored(ui.input(|i| i.time));
        self.compared(saved, server, ui.ctx(), instance, project);
        self.ran(server, ui.ctx(), instance, project);
        if let Some(a) = self.settled(server, ui.ctx(), instance, project) {
            asked = Some(a);
        }
        if let Leave::Saving { again } = self.leave
            && self.saving.is_none()
        {
            if again && self.dirty() {
                self.save(server, ui.ctx(), instance, project);
                self.leave = Leave::Saving { again: false };
            } else {
                // A save that fails leaves the panel open with the error on
                // its pill.
                self.leave = Leave::No;
                asked = Some(if self.dirty() { Ask::Stayed } else { Ask::Left });
            }
        }

        let panel = Self::rect(full, self.wide(ui.input(|i| i.time)));
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.scope_id().with("editor"), Sense::click_and_drag());

        // `.editor-head`: the type, the name, the state, the buttons; the
        // views under them.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(panel.width() - 2.0, 80.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let row = head.top() + 10.0 + 12.0;
        let mut named = self.head(&painter, p, full);
        if !self.hide_head {
            if self.renamable() {
                // The name's cell, short of the state and its dot.
                let state_w = painter.layout_no_wrap(self.status.1.clone(), sans(12.0, 400), p.text).size().x;
                let right = head.right() - 10.0 - 24.0 - 9.0 - 24.0 - 9.0 - state_w - 5.0 - 5.0 - 9.0;
                let (x, y) = (named.name.0.x, named.name.0.y);
                let title = Rect::from_min_max(pos2(x, y - 13.0 * 1.35 / 2.0), pos2(right, y + 13.0 * 1.35 / 2.0));
                let field = Rect::from_min_max(pos2(x, y - 12.0), pos2(right, y + 12.0));
                if let Some(to) = kit::inline_rename(ui, &painter, p, ui.make_persistent_id("editor-title"), title, field, &self.name.clone(), &mut self.title_edit) {
                    self.rename(to, server, ui.ctx(), instance, project);
                }
                if self.title_edit.is_some() {
                    named.name.1.clear();
                }
            } else {
                self.title_edit = None;
            }
            named.paint(&painter);
        }
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if icon_button(ui, &painter, p, close, "editor-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            asked = Some(Ask::Close);
        }
        let aside = close.translate(vec2(-24.0 - 9.0, 0.0));
        if icon_button(ui, &painter, p, aside, "editor-aside", |pt, c, k| {
            let s = Stroke::new(1.3, c);
            pt.rect_stroke(Rect::from_min_size(k + vec2(-4.9, -4.3), vec2(4.2, 8.6)), 1.0, s, egui::StrokeKind::Middle);
            pt.rect_stroke(Rect::from_min_size(k + vec2(0.7, -4.3), vec2(4.2, 8.6)), 1.0, s, egui::StrokeKind::Middle);
        }) {
            asked = Some(Ask::KeepBeside);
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
        let sx = aside.left() - 9.0 - sg.size().x;
        painter.galley(pos2(sx, row - sg.size().y / 2.0), sg, color);
        if !text.is_empty() {
            painter.circle_filled(pos2(sx - 5.0 - 2.5, row), 2.5, color);
        }
        // `#editor-compare`: the views of the recipe; the code is the one here.
        // The comparison's, only where there is another instance, names it
        // once chosen.
        let mut views = vec!["Code", tr("Settings", "Réglages"), tr("History", "Historique")];
        if !self.targets.is_empty() {
            views.push(self.compare.as_ref().map_or(tr("Compare", "Comparer"), |c| c.instance.as_str()));
        }
        // The result has its own sheet; the button brings it back once closed.
        let result_at = (self.run.answer.is_some() && !self.run.shown).then(|| {
            views.push(tr("Result", "Résultat"));
            views.len() - 1
        });
        let pressed = match self.view {
            View::Code => 0,
            View::Settings => 1,
            View::History => 2,
            View::Compare => 3,
        };
        let loaded = self.settings.is_some();
        let (seg, view) = kit::seg(ui, &painter, p, pos2(head.left() + 12.0, head.top() + 10.0 + 24.0 + 8.0), ui.scope_id().with("editor-view"), &views, Some(pressed));
        let compare_k = if result_at.is_some() { views.len() - 2 } else { views.len() - 1 };
        let right = if result_at.is_some() { seg.right() - 3.0 - 18.0 - painter.layout_no_wrap(tr("Result", "Résultat").into(), sans(12.0, 500), p.text).size().x - 2.0 + 3.0 } else { seg.right() };
        let last = Rect::from_min_max(pos2(right - 3.0 - 18.0 - painter.layout_no_wrap(views[compare_k].into(), sans(12.0, 500), p.text).size().x, seg.top()), pos2(right, seg.bottom()));
        let view = view.or_else(|| if loaded { self.open_on.take() } else { None });
        if let Some(k) = view.filter(|_| loaded) {
            let now = ui.input(|i| i.time);
            match k {
                _ if Some(k) == result_at => {
                    self.run.show(now);
                    if let Some(note) = self.run.note() {
                        self.note = note;
                    }
                }
                0 => self.show_code(now),
                1 => self.show_settings(now, instance),
                2 => self.show_history(now, server, ui.ctx(), instance, project),
                _ => self.ask_comparison(now, last, server, ui.ctx(), instance, project),
            }
        }
        if let Some(under) = self.compare_menu
            && let Some(picked) = compare::menu(ui, p, under, &self.targets)
        {
            self.compare_menu = None;
            if let Some(t) = picked {
                self.compare_against(&t, ui.input(|i| i.time), server, ui.ctx(), instance, project);
            }
        }

        // `.editor-foot`: the note, and the actions.
        // As editor.js shows them: Format for code it can tidy, Run
        // for a query, Columns for any recipe; the settings have their own
        // "Save" in place of the code's two.
        let settings_on = self.view == View::Settings;
        let tidy = ["sql", "hive", "impala"].iter().any(|k| self.recipe_type.to_lowercase().contains(k));
        // Each action: what it does, its words, its look.
        let mut actions: Vec<(&str, &str, Look2)> = vec![];
        if self.editable && tidy && !settings_on {
            actions.push(("format", tr("Format", "Formater"), Look2::Quiet));
        }
        if loaded {
            actions.push(("columns", tr("Columns", "Colonnes"), Look2::Quiet));
        }
        if self.recipe_type == "sql_query" && !settings_on {
            actions.push(("run", self.run.label(), Look2::Quiet));
        }
        actions.push(("open", tr("Open in DSS", "Ouvrir dans DSS"), Look2::Quiet));
        if settings_on {
            actions.push(("save", tr("Save", "Enregistrer"), Look2::Primary));
        }
        let widths: Vec<f32> = actions.iter().map(|(_, label, look)| painter.layout_no_wrap(label.to_string(), sans(13.0, if *look == Look2::Primary { 500 } else { 450 }), p.text).size().x + 20.0).collect();
        let acts_w = widths.iter().sum::<f32>() + 6.0 * (widths.len() as f32 - 1.0);
        // The note wraps beside the buttons, which drop under it when that
        // would leave it less than its 14em.
        let inner = panel.width() - 2.0 - 20.0;
        let under = inner - acts_w - 10.0 < 14.0 * 12.0;
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&self.note.0), egui::TextFormat { font_id: sans(12.0, 400), color: note_color, line_height: Some(12.0 * 1.4), extra_letter_spacing: kit::TRACK, ..Default::default() });
        job.wrap.max_width = if under { inner } else { inner - acts_w - 10.0 };
        let note = painter.layout_job(job);
        let note_h = note.size().y;
        let content = if under { note_h + 10.0 + 27.0 } else { note_h.max(27.0) };
        let foot = Rect::from_min_max(pos2(panel.left() + 1.0, panel.bottom() - 1.0 - 9.0 - content - 9.0), panel.max - vec2(1.0, 1.0));
        painter.hline(panel.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
        let (note_y, acts_y) = if under { (foot.top() + 9.0, foot.bottom() - 9.0 - 27.0) } else { (foot.center().y - note_h / 2.0, foot.center().y - 13.5) };
        painter.galley(pos2(foot.left() + 10.0, note_y), note, note_color);
        let mut ax = foot.right() - 10.0;
        let mut rects = vec![];
        for ((key, label, look), w) in actions.iter().zip(&widths).rev() {
            let r = Rect::from_min_size(pos2(ax - w, acts_y), vec2(*w, 27.0));
            rects.push((*key, *label, *look, r));
            ax = r.left() - 6.0;
        }
        for (key, label, look, r) in rects {
            let id = ui.scope_id().with(("editor-act", key));
            // "Open in DSS" is an `<a>`: underlined, as the page leaves it.
            if foot_button(ui, &painter, p, r, id, label, look == Look2::Primary, key == "run" && self.run.armed(), key == "open") {
                asked = match key {
                    "open" => Some(Ask::OpenInDss),
                    "format" => {
                        self.format(server);
                        None
                    }
                    "save" => {
                        self.save_settings(server, ui.ctx(), instance, project);
                        None
                    }
                    "columns" => Some(Ask::Columns),
                    "run" => {
                        self.run_query(0, server, ui.ctx(), instance, project);
                        None
                    }
                    _ => None,
                };
            }
        }

        // The view, between the two; the one left fades out under it for
        // the 170 ms of a morph in place.
        let work = Rect::from_min_max(pos2(panel.left() + 1.0, head.bottom() + 1.0), pos2(panel.right() - 1.0, foot.top() - 1.0));
        let now = ui.input(|i| i.time);
        // `.sheet-work`: the result in the corner, under the code (what was
        // pulled, else 42 %, never leaving the code less than 160) or
        // beside it (half, 240 either side at least). Both shapes are one
        // formula of how far it is beside and how far open, each moving
        // over --dur-morph: going from one to the other is the layout moving.
        let (side, open) = self.run.layout(now);
        let (ww, wh) = (work.width(), work.height());
        let sheet_h = self.run_h.unwrap_or(0.42 * wh).min(wh - 160.0).max(0.0);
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
        let t = ((now - self.view_was.1) / 0.17).clamp(0.0, 1.0) as f32;
        if t < 1.0 && self.view_was.0 != self.view {
            ui.ctx().request_repaint();
            let was = self.view_was.0;
            ui.push_id("view-was", |ui| {
                let pic = motion::begin(ui, Look { opacity: 1.0 - t, ..STILL });
                self.body(ui, server, p, area, was, instance, project);
                motion::end(ui, pic);
            });
        }
        let pic = motion::begin(ui, Look { opacity: if self.view_was.0 != self.view { t } else { 1.0 }, ..STILL });
        self.body(ui, server, p, area, self.view, instance, project);
        motion::end(ui, pic);
        if let Some(sheet) = sheet {
            self.sheet(ui, server, p, work, sheet, instance, project);
        }
        super::slot::grip(ui, p, server, panel, full);
        if let Leave::Asking { cancellable } = self.leave {
            match self.leave_sheet(ui, p, full, cancellable) {
                Some(None) => {
                    self.leave = Leave::No;
                    asked = Some(Ask::Stayed);
                }
                Some(Some(save)) => asked = self.leave_with(save, server, ui.ctx(), instance, project),
                None => {}
            }
        }
        asked
    }

    /// One view's body in `area`.
    #[allow(clippy::too_many_arguments)]
    fn body(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, area: Rect, view: View, instance: &str, project: &str) {
        if view == View::Compare {
            if let Some(c) = &mut self.compare {
                c.ui(ui, p, area, instance, &self.name, &self.recipe_type);
            }
            return;
        }
        if view == View::History {
            let dirty = self.editable.then(|| self.dirty());
            if let Some(h) = &mut self.history
                && let Some((version, label)) = h.ui(ui, server, p, area, dirty)
            {
                let (s, i, pr, n, t) = (server.clone(), instance.to_string(), project.to_string(), self.name.clone(), self.recipe_type.clone());
                self.restoring = Some((
                    label,
                    Task::spawn(ui.ctx(), async move {
                        let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                        restore_version(&client, &pr, &n, &t, &version).await.map_err(|(_, e)| e.said())
                    }),
                ));
            }
            return;
        }
        if view == View::Settings {
            if let Some(st) = &mut self.settings {
                let before = (st.name.clone(), st.desc.clone(), st.tags.clone());
                let rename = st.ui(ui, p, area, &self.name);
                if before != (st.name.clone(), st.desc.clone(), st.tags.clone()) {
                    self.refresh_settings();
                }
                if let Some(to) = rename {
                    self.rename(to, server, ui.ctx(), instance, project);
                }
            }
            return;
        }
        if let Some(field) = &mut self.field {
            let sql = crate::ui::editor::is_sql_type(&self.recipe_type);
            let (out, run_key) = self.assist.ui(ui, server, p, field, area, &self.recipe_type, sql.then_some(LintContext::Recipe), self.recipe_type == "sql_query");
            if out.changed {
                self.status = if self.conflict.is_some() { (State::Error, conflict().into()) } else if field.text != self.base { (State::Dirty, unsaved().into()) } else { (State::Saved, tr("Up to date", "À jour").into()) };
            }
            if out.focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
                self.save(server, ui.ctx(), instance, project);
            }
            if run_key {
                self.run_query(0, server, ui.ctx(), instance, project);
            }
            if out.focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::F)) {
                self.format(server);
            }
        }
    }

    /// `unsavedStatus`.
    fn unsaved_status(&mut self) {
        self.status = if self.dirty() && self.conflict.is_some() {
            (State::Error, conflict().into())
        } else if self.dirty() {
            (State::Dirty, unsaved().into())
        } else {
            (State::Saved, tr("Up to date", "À jour").into())
        };
    }

    /// `refreshSettings`: the pill speaks for the code first, a buffer not in
    /// DSS being the bigger news.
    fn refresh_settings(&mut self) {
        let Some(st) = &self.settings else { return };
        if self.view != View::Settings {
            return;
        }
        let (changed, editable) = (st.changed() || st.can_rename(&self.name), st.editable);
        if self.dirty() {
            self.unsaved_status();
        } else if editable && changed {
            self.status = (State::Dirty, tr("Changed", "Modifié").into());
        } else if editable {
            self.status = (State::Saved, tr("Up to date", "À jour").into());
        } else {
            self.status = (State::Plain, tr("Read-only", "Lecture seule").into());
        }
    }

    /// `showSettings`.
    fn show_settings(&mut self, now: f64, instance: &str) {
        let Some(st) = &self.settings else { return };
        if self.view != View::Settings {
            self.view_was = (self.view, now);
            self.view = View::Settings;
        }
        self.note = if st.editable { (tr("The name changes with Rename, the rest with Save.", "Le nom se change par Renommer, le reste par Enregistrer.").into(), false) } else { (tr(format!("Instance {instance} is read-only."), format!("L'instance {instance} est en lecture seule.")), true) };
        self.refresh_settings();
    }

    /// `showCode`: the hint back, unless a refusal is still to be answered.
    fn show_code(&mut self, now: f64) {
        if self.view != View::Code {
            self.view_was = (self.view, now);
            self.view = View::Code;
        }
        if self.editable {
            if !(self.dirty() && self.conflict.is_some()) {
                self.note = (hint().into(), false);
            }
            self.unsaved_status();
            if let Some(f) = &mut self.field {
                f.focus = true;
            }
        } else {
            self.note = (if self.reason.is_empty() { tr("Read-only.", "Lecture seule.").into() } else { self.reason.clone() }, true);
            self.status = (State::Plain, tr("Read-only", "Lecture seule").into());
        }
    }

    /// `showHistoryView`: read once per recipe; the code goes back into the
    /// field from there and nowhere else.
    fn show_history(&mut self, now: f64, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if self.view != View::History {
            self.view_was = (self.view, now);
            self.view = View::History;
        }
        self.status = (State::Plain, String::new());
        self.note = (tr("Read from the project's Git history · read-only.", "Lu dans l'historique Git du projet · lecture seule.").into(), false);
        if self.history.as_ref().is_none_or(|h| h.name != self.name) {
            self.history = Some(History::open(server, ctx, instance, project, "recipe", &self.name, &self.recipe_type));
        }
    }

    /// The comparison's button: shown again when the answer is about the code
    /// still there, else read, against the one other instance or the one
    /// the menu under `button` picks.
    fn ask_comparison(&mut self, now: f64, button: Rect, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let text = self.field.as_ref().map(|f| f.text.as_str());
        if self.targets.len() == 1 && self.compare.as_ref().is_some_and(|c| !c.loading() && Some(c.of.as_str()) == text) {
            self.show_compare(now, instance);
        } else if let [one] = &self.targets[..] {
            let one = one.clone();
            self.compare_against(&one, now, server, ctx, instance, project);
        } else {
            self.compare_menu = Some(button);
        }
    }

    /// `compareAgainst`: against what DSS holds, so unsaved code is saved
    /// first and read once it is in (`compared`).
    fn compare_against(&mut self, other: &str, now: f64, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if self.dirty() {
            self.save(server, ctx, instance, project);
        }
        self.compare = Some(Compare::new(other));
        self.show_compare(now, instance);
    }

    /// `showDiff`, and `renderDiff`'s note when there is an answer.
    fn show_compare(&mut self, now: f64, instance: &str) {
        if self.view != View::Compare {
            self.view_was = (self.view, now);
            self.view = View::Compare;
        }
        self.status = (State::Plain, tr("Comparison", "Comparaison").into());
        if let Some(note) = self.compare.as_ref().and_then(|c| c.note(instance)) {
            self.note = note;
        }
    }

    /// The comparison's reads: the first once no save is in flight, another,
    /// quiet, after each save (`refreshComparison`), and what they answer.
    fn compared(&mut self, saved: bool, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let Some(c) = &mut self.compare else { return };
        let text = self.field.as_ref().map_or("", |f| f.text.as_str());
        if c.loading() && !c.reading() && self.saving.is_none() {
            c.read(server, ctx, instance, project, &self.name, text, false);
            if self.view == View::Compare {
                self.status = (State::Plain, tr("Comparison", "Comparaison").into());
            }
        } else if saved && !c.loading() {
            c.read(server, ctx, instance, project, &self.name, text, true);
        }
        if c.poll()
            && self.view == View::Compare
            && let Some(note) = c.note(instance)
        {
            self.note = note;
        }
    }

    /// `runQuery`: what DSS holds is what runs, so a pending keystroke is
    /// saved first.
    fn run_query(&mut self, statement: usize, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if self.recipe_type != "sql_query" {
            return;
        }
        if self.dirty() {
            self.save(server, ctx, instance, project);
        }
        self.run.press(statement, ctx.input(|i| i.time));
    }

    /// The run's answer in: the footer says it, and a refusal that points
    /// into the code marks it there.
    fn ran(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let text = self.field.as_ref().map_or("", |f| f.text.as_str());
        let (s, i, p, n) = (server.clone(), instance.to_string(), project.to_string(), self.name.clone());
        let send = move |statement, unbounded, writes| async move {
            let client = s.client(&i).map_err(|e| (format!("{e:#}"), None))?;
            s.run_recipe(&client, &p, &n, unbounded, writes, statement).await.map_err(|(_, e)| run::refused(e))
        };
        let Some(note) = self.run.tick(ctx, self.saving.is_some(), self.dirty(), text, send) else { return };
        self.note = note;
        self.assist.run_marks = None;
        if let Some((Answer::Failed { error, place: Some(place) }, of)) = &self.run.answer {
            let marks = place.marks.iter().map(|m| super::code::Mark { from: super::code::byte_of_utf16(of, m.from), to: super::code::byte_of_utf16(of, m.to), level: 2, blank: false, rule: tr("refused by the database", "refusé par la base").into(), message: error.clone() }).collect();
            self.assist.run_marks = Some((of.clone(), marks));
        }
        // Read again with them, or without the last ones.
        self.assist.linted = None;
    }

    /// The sheet in `sheet`, its grip pulling it within `work`.
    #[allow(clippy::too_many_arguments)]
    fn sheet(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, work: Rect, sheet: Rect, instance: &str, project: &str) {
        let text = self.field.as_ref().map_or(String::new(), |f| f.text.clone());
        let case = server.config().sql_names;
        let now = ui.input(|i| i.time);
        let stale = self.run.answer.as_ref().is_some_and(|(_, of)| *of != text).then_some(tr("Result of the code as it was when run: it has changed since.", "Résultat du code tel qu'il était à l'exécution : il a changé depuis."));
        match self.run.sheet_ui(ui, p, work, sheet, &tr(format!("Running {}…", self.name), format!("Exécution de {}…", self.name)), stale, false, &case) {
            Some(run::Act::Close) => self.run.hide(now),
            Some(run::Act::Note(said)) => self.note = (said, false),
            Some(run::Act::Layout) => {
                self.run.side = !self.run.side;
                self.run.side_since = now;
                let _ = server.prefs.set(RUN_LAYOUT, self.run.side.then(|| "side".into()));
            }
            Some(run::Act::Statement(n)) => self.run_query(n, server, ui.ctx(), instance, project),
            Some(run::Act::Place) => {
                if let (Some(f), Some((_, marks))) = (&mut self.field, &self.assist.run_marks)
                    && let Some(m) = marks.first()
                {
                    f.reveal(m.from..m.from);
                    f.focus = true;
                    self.show_code(now);
                }
            }
            None => {}
        }
        // `.run-grip`: the edge pulls, a double click puts the default back;
        // beside the code, its left edge.
        let side = self.run.side;
        let resp = run::grip(ui, p, sheet, side, ui.make_persistent_id(("run-grip", side)));
        let (size, key) = if side { (&mut self.run_w, RUN_W) } else { (&mut self.run_h, RUN_H) };
        if resp.double_clicked() {
            *size = None;
            let _ = server.prefs.set(key, None);
        } else if resp.dragged()
            && let Some(at) = resp.interact_pointer_pos()
        {
            *size = Some(if side { (work.right() - at.x).clamp(240.0, (work.width() - 240.0).max(240.0)) } else { (work.bottom() - at.y).clamp(120.0, (work.height() - 160.0).max(120.0)) });
        }
        if resp.drag_stopped()
            && let Some(v) = *size
        {
            let _ = server.prefs.set(key, Some(format!("{}", v.round())));
        }
    }

    /// `restoreVersion`, once DSS answered: the code goes into the field,
    /// unsaved, and the note says what Ctrl+S and Ctrl+Z do with it, and
    /// that the settings, if they changed since, are not part of it.
    fn restored(&mut self, now: f64) {
        let Some((label, task)) = &mut self.restoring else { return };
        let Some(got) = task.ready() else { return };
        let (label, got) = (label.clone(), std::mem::replace(got, Err(String::new())));
        self.restoring = None;
        if let Some(h) = &mut self.history {
            h.restoring = false;
        }
        let r = match got {
            Ok(r) => r,
            Err(e) => {
                self.note = (e, true);
                return;
            }
        };
        // Unchanged is about what DSS holds: the field may have been edited
        // since, and then the version is still worth putting back.
        if r.unchanged && self.field.as_ref().is_some_and(|f| f.text == r.code) {
            self.note = (tr("This recipe's code is already this version's: nothing to restore.", "Le code de cette recipe est déjà celui de cette version : rien à restaurer.").into(), false);
            return;
        }
        self.show_code(now);
        if let Some(f) = &mut self.field {
            f.replace_all(r.code);
            f.reveal(0..0);
        }
        self.unsaved_status();
        let then = if self.dirty() { tr("not saved yet: Ctrl+S saves it, Ctrl+Z goes back.", "pas encore enregistrée : Ctrl+S l'enregistre, Ctrl+Z revient.") } else { tr("it is the code saved in DSS.", "c'est le code enregistré dans DSS.") };
        let settings = if r.settings_changed { tr(" The recipe's settings (inputs, outputs, parameters) have also changed since: they are not restored.", " Les réglages de la recipe (entrées, sorties, paramètres) ont aussi changé depuis : ils ne sont pas restaurés.") } else { "" };
        self.note = (tr(format!("Version of {label} put back in the editor, {then}{settings}"), format!("Version du {label} remise dans l'éditeur, {then}{settings}")), r.settings_changed);
    }

    /// `rsSave`: the description and the tags, together.
    fn save_settings(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let Some(st) = &self.settings else { return };
        if !st.editable || !st.changed() || self.settings_saving.is_some() {
            return;
        }
        let (s, i, p, n, desc, tags) = (server.clone(), instance.to_string(), project.to_string(), self.name.clone(), st.desc.clone(), st.tags());
        self.status = (State::Saving, tr("Saving…", "Enregistrement…").into());
        self.settings_saving = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.recipe_settings(&client, &p, &n, &desc, &tags).await.map_err(|e| format!("{e:#}"))
        }));
    }

    /// `renameRecipe`: a buffer not yet saved is saved first, so that what
    /// DSS renames is what the panel shows.
    fn rename(&mut self, to: String, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if to.is_empty() || to == self.name || self.renaming.is_some() {
            return;
        }
        if self.dirty() {
            self.save(server, ctx, instance, project);
        }
        self.rename_to = Some(to);
    }

    /// What the settings' save and the rename came back with; a rename
    /// waiting on a save starts once it is in.
    fn settled(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Option<Ask> {
        if let Some(got) = self.settings_saving.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.settings_saving = None;
            match got {
                Ok(r) => {
                    if let Some(st) = &mut self.settings {
                        st.saved(&r);
                    }
                    let changed = self.settings.as_ref().is_some_and(|st| st.changed());
                    if !self.dirty() && !changed {
                        let at = chrono::DateTime::parse_from_rfc3339(&r.saved_at).ok().map(|t| t.with_timezone(&chrono::Local).format("%H:%M:%S").to_string());
                        self.status = (State::Saved, at.map_or(tr("Up to date", "À jour").into(), |t| tr(format!("Saved at {t}"), format!("Enregistré à {t}"))));
                    }
                }
                Err(e) => {
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e, true);
                }
            }
        }
        if self.saving.is_none()
            && let Some(to) = self.rename_to.take()
        {
            if self.dirty() {
                self.note = (tr("Rename cancelled: the code could not be saved first.", "Renommage annulé : le code n'a pas pu être enregistré avant.").into(), true);
            } else {
                let (s, i, p, n, t) = (server.clone(), instance.to_string(), project.to_string(), self.name.clone(), to.clone());
                self.status = (State::Saving, tr("Renaming…", "Renommage…").into());
                self.renaming = Some((
                    to,
                    Task::spawn(ctx, async move {
                        let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                        s.rename_recipe(&client, &p, &n, &t).await.map_err(|e| format!("{e:#}"))
                    }),
                ));
            }
        }
        let (to, task) = self.renaming.as_mut()?;
        let got = std::mem::replace(task.ready()?, Err(String::new()));
        let to = to.clone();
        self.renaming = None;
        match got {
            Ok(()) => {
                let was = std::mem::replace(&mut self.name, to.clone());
                // Compared by name, and the other instance has the old one.
                if self.compare.take().is_some() && self.view == View::Compare {
                    self.show_code(ctx.input(|i| i.time));
                }
                if let Some(st) = &mut self.settings {
                    st.name = to.clone();
                }
                self.refresh_settings();
                if self.view == View::Code {
                    self.unsaved_status();
                }
                if !self.dirty() && !self.settings.as_ref().is_some_and(|st| st.changed()) {
                    self.status = (State::Saved, tr("Renamed", "Renommée").into());
                }
                self.note = (tr(format!("{was} is now {to}."), format!("{was} est désormais {to}.")), false);
                Some(Ask::Renamed { was, now: to })
            }
            Err(e) => {
                self.status = (State::Error, tr("Failed", "Échec").into());
                self.note = (e, true);
                None
            }
        }
    }

    /// `askLeave`, once answered: given up on, or saved first.
    fn leave_with(&mut self, save: bool, server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Option<Ask> {
        if !save {
            self.leave = Leave::No;
            return Some(Ask::Left);
        }
        let again = self.saving.is_some();
        self.save(server, ctx, instance, project);
        self.leave = Leave::Saving { again };
        None
    }

    /// `#editor-leave`: answers `Some(None)` to stay, `Some(Some(save))` to
    /// go, saving first or not.
    fn leave_sheet(&self, ui: &egui::Ui, p: &Palette, full: Rect, cancellable: bool) -> Option<Option<bool>> {
        let mut answer = None;
        egui::Area::new(ui.scope_id().with("leave")).order(egui::Order::Foreground).fixed_pos(full.min).show(ui.ctx(), |ui| {
            // Sized to the window, so the area takes every click.
            let _ = ui.allocate_rect(full, Sense::click());
            // Painted on layers of their own: the area's painter shows
            // nothing on the frames it fades in. `.sheet` fades in over
            // --dur; `.sheet-card` rises over --dur-morph, from 10 px up and
            // 98 %, out of 8 px of blur.
            let now = ui.input(|i| i.time);
            let mut scrim = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("leave-scrim")));
            scrim.multiply_opacity(kit::progress(ui, now, self.leave_since, 0.0, kit::DUR, kit::ease));
            let tint = kit::scrim(p);
            scrim.rect_filled(full, 0.0, tint);
            let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("leave-paint"));
            let rise = kit::progress(ui, now, self.leave_since, 0.0, kit::DUR_MORPH, kit::ease_morph);
            let scale = 0.98 + 0.02 * rise;
            let c = full.center().to_vec2();
            ui.ctx().set_transform_layer(layer, egui::emath::TSTransform::new(c * (1.0 - scale) + vec2(0.0, -10.0 * (1.0 - rise)), scale));
            let mut painter = ui.ctx().layer_painter(layer);
            let pic = motion::painted(ui.ctx(), layer, Look { opacity: rise, blur: motion::into(rise), ..STILL }, full);
            painter.multiply_opacity(pic.fade());
            // `.leave-card`: 480 wide, a head, the note, the buttons.
            let w = 480.0f32.min(full.width() - 48.0);
            let note = tr(format!("The code of {} is not saved in DSS. Saving creates a version in the project's history.", self.name), format!("Le code de {} n'est pas enregistré dans DSS. Enregistrer crée une version dans l'historique du projet.", self.name));
            let mut job = egui::text::LayoutJob::single_section(note, egui::TextFormat { font_id: sans(13.0, 400), color: p.text_dim, line_height: Some(13.0 * 1.55), ..Default::default() });
            job.wrap.max_width = w - 2.0 - 32.0;
            let note = painter.layout_job(job);
            let head_h = 13.0 + 14.0 * 1.45 + 13.0;
            let body_h = 16.0 + note.rows.len() as f32 * 13.0 * 1.55 + 16.0;
            let foot_h = 11.0 + 29.0 + 11.0;
            let h = 1.0 + head_h + 1.0 + body_h + 1.0 + foot_h + 1.0;
            let card = Rect::from_center_size(full.center(), vec2(w, h));
            let lift: &[(i8, u8, f32)] = if p.dark { &[(1, 3, 0.30), (12, 32, 0.38)] } else { &[(1, 3, 0.05), (12, 32, 0.08)] };
            let shade = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
            for &(y, blur, a) in lift {
                painter.add(egui::epaint::Shadow { offset: [0, y], blur, spread: 0, color: shade.gamma_multiply(a) }.as_shape(card, kit::RADIUS_LG));
            }
            painter.rect_filled(card, kit::RADIUS_LG, p.bg_elevated);
            let head_b = card.top() + 1.0 + head_h;
            painter.text(pos2(card.left() + 1.0 + 16.0, card.top() + 1.0 + head_h / 2.0), Align2::LEFT_CENTER, tr("Code not saved", "Code non enregistré"), sans(14.0, 550), p.text);
            painter.hline(card.x_range(), head_b + 0.5, Stroke::new(1.0, p.border));
            painter.galley(pos2(card.left() + 1.0 + 16.0, head_b + 1.0 + 16.0), note, p.text_dim);
            // `.sheet-foot`, on the panel's ground.
            let foot = Rect::from_min_max(pos2(card.left() + 1.0, card.bottom() - 1.0 - foot_h), card.max - vec2(1.0, 1.0));
            painter.rect_filled(foot, egui::CornerRadius { nw: 0, ne: 0, sw: kit::RADIUS_LG as u8 - 1, se: kit::RADIUS_LG as u8 - 1 }, p.bg_panel);
            painter.hline(card.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
            painter.rect_stroke(card, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
            let button = |x: f32, right: bool, label: &str, primary: bool| {
                let font = sans(13.0, if primary { 500 } else { 450 });
                let tw = painter.layout_no_wrap(label.into(), font.clone(), p.text).size().x;
                let bw = 1.0 + 13.0 + tw + 13.0 + 1.0;
                let r = Rect::from_min_size(pos2(if right { x - bw } else { x }, foot.center().y - 14.5), vec2(bw, 29.0));
                let resp = ui.interact(r, ui.scope_id().with(label), Sense::click());
                let h = kit::fade(ui, ui.scope_id().with((label, "hover")), resp.hovered());
                let (bg, fg) = if primary {
                    (kit::mix(p.accent, kit::accent_hover(p), h), Color32::WHITE)
                } else {
                    (p.bg_hover.gamma_multiply(h), kit::mix(p.text_dim, p.text, h))
                };
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                painter.rect_filled(r, kit::RADIUS_SM, bg);
                painter.text(r.center(), Align2::CENTER_CENTER, label, font, fg);
                (r, resp.clicked())
            };
            let (save_r, save) = button(foot.right() - 13.0, true, tr("Save", "Enregistrer"), true);
            let (_, discard) = button(save_r.left() - 8.0, true, tr("Don't save", "Ne pas enregistrer"), false);
            let stay = cancellable && button(foot.left() + 13.0, false, tr("Keep editing", "Continuer à éditer"), false).1;
            pic.end(ui.ctx());
            answer = if stay {
                Some(None)
            } else if discard {
                Some(Some(false))
            } else if save {
                Some(Some(true))
            } else {
                None
            };
        });
        answer
    }

    /// `save`: the code as it is, against what was read.
    pub fn save(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let Some(field) = &self.field else { return };
        if field.read_only || self.saving.is_some() || !self.dirty() {
            return;
        }
        let sent = field.text.clone();
        let base = self.conflict.clone().unwrap_or_else(|| self.base.clone());
        let (s, i, p, n, payload) = (server.clone(), instance.to_string(), project.to_string(), self.name.clone(), sent.clone());
        self.status = (State::Saving, tr("Saving…", "Enregistrement…").into());
        self.saving = Some((
            sent,
            Task::spawn(ctx, async move {
                let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                s.save_code(&client, &p, &n, &payload, Some(&base)).await.map_err(|e| format!("{e:#}"))
            }),
        ));
    }

    /// What a save came back with; true when DSS took it.
    fn saved(&mut self) -> bool {
        let Some((sent, task)) = &mut self.saving else { return false };
        let Some(got) = task.ready() else { return false };
        let got = std::mem::replace(got, Err(String::new()));
        let sent = sent.clone();
        self.saving = None;
        let done = matches!(got, Ok(Saved::Done(_)));
        match got {
            Ok(Saved::Done(r)) => {
                self.base = sent;
                self.conflict = None;
                // A new commit: the history read before it is one short.
                self.history = None;
                if self.dirty() {
                    self.status = (State::Dirty, unsaved().into());
                } else {
                    let at = chrono::DateTime::parse_from_rfc3339(&r.saved_at).ok().map(|t| t.with_timezone(&chrono::Local).format("%H:%M:%S").to_string());
                    self.status = (State::Saved, at.map_or(tr("Up to date", "À jour").into(), |t| tr(format!("Saved at {t}"), format!("Enregistré à {t}"))));
                }
                if self.note.0.contains(tr("changed in DSS", "a changé dans DSS")) {
                    self.note = (hint().into(), false);
                }
            }
            Ok(Saved::Conflict(c)) => {
                self.conflict = Some(c.payload.clone());
                self.status = (State::Error, conflict().into());
                self.note = (tr(format!("{} History: what they changed. Ctrl+S again overwrites their version.", c.error), format!("{} Historique : ce qu'ils ont changé. Ctrl+S de nouveau écrase leur version.", c.error)), true);
            }
            Ok(Saved::Refused(reason)) => {
                self.status = (State::Error, tr("Failed — Ctrl+S to retry", "Échec — Ctrl+S pour réessayer").into());
                self.note = (reason, true);
            }
            Err(e) => {
                self.status = (State::Error, tr("Failed — Ctrl+S to retry", "Échec — Ctrl+S pour réessayer").into());
                self.note = (e, true);
            }
        }
        done
    }

    /// Formater: the SQL tidied as the settings say, as typing would change it.
    fn format(&mut self, server: &Server) {
        let Some(field) = &mut self.field else { return };
        if field.read_only || !crate::ui::editor::is_sql_type(&self.recipe_type) {
            return;
        }
        let (code, _) = crate::dss::sqlformat::format_sql(&field.text, &server.format_options());
        if code != field.text {
            field.replace_all(code);
            self.status = (State::Dirty, unsaved().into());
        }
    }
}

impl Assist {
    /// The field in `area`, linted in `lint`'s context when it is SQL;
    /// answers what it did, and whether Ctrl+Enter was pressed in it
    /// (taken only when `run`).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, field: &mut CodeField, area: Rect, kind: &str, lint: Option<LintContext>, run: bool) -> (super::code::Outcome, bool) {
        let now = ui.input(|i| i.time);
        // A refused run's marks follow the typing, as the lint's do.
        if let Some((of, marks)) = &mut self.run_marks
            && *of != field.text
        {
            *marks = super::code::shift(marks, of, &field.text);
            *of = field.text.clone();
        }
        // `wireLint`: SQL only, once typing settles.
        if let Some(context) = lint && self.linted.as_deref() != Some(field.text.as_str()) {
            if now - self.changed_at >= SETTLE_S {
                let notes = crate::dss::sqllint::lint_sql(&field.text, context, &self.inputs, &server.lint_options());
                field.marks = notes
                    .iter()
                    .map(|n| super::code::Mark {
                        from: super::code::byte_of_utf16(&field.text, n.from),
                        to: super::code::byte_of_utf16(&field.text, n.to),
                        level: match n.level.as_str() {
                            "error" => 2,
                            "warn" => 1,
                            _ => 0,
                        },
                        blank: n.rule == "whitespace",
                        rule: n.rule.clone(),
                        message: n.message.clone(),
                    })
                    .collect();
                // A refused run's marks stay while the text is the one
                // they are about.
                if let Some((of, marks)) = &self.run_marks
                    && *of == field.text
                {
                    field.marks.extend(marks.iter().cloned());
                }
                self.linted = Some(field.text.clone());
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(SETTLE_S));
            }
        }
        // The list's keys before the field's: the arrows move in it,
        // Enter and Tab insert, Escape closes it.
        let mut accept = None;
        // Nothing to pick from — only the notes saying why: the key does what
        // it would have done without the list, which goes. Escape is the
        // list's all the same, taken below.
        let other_key = |e: &egui::Event| matches!(e, egui::Event::Key { pressed: true, key, .. } if *key != egui::Key::Escape);
        if self.completion.as_ref().is_some_and(|c| c.items.is_empty()) && ui.input(|i| i.events.iter().any(other_key)) {
            self.completion = None;
        }
        if let Some(c) = &mut self.completion {
            let n = c.items.len().max(1);
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    c.cursor = (c.cursor + 1) % n;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    c.cursor = (c.cursor + n - 1) % n;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                    accept = Some(c.cursor);
                }
            });
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.completion = None;
            }
        }
        let space = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Space));
        // Ctrl+Enter: Run, before the field takes it for a line.
        let run_key = run && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let mut out = field.ui(ui, p, area, kind);
        // Ctrl+F, Ctrl+H: in any recipe's code, finding is not only for SQL.
        out.changed |= self.find.ui(ui, p, field, area, out.focused);
        // Several carets pause the completion: the keys are theirs.
        if field.multi() {
            self.completion = None;
        }
        let names = server.config().sql_names;
        if let Some(i) = accept {
            if let Some((range, text)) = self.completion.as_ref().and_then(|c| c.insertion(&field.text, i)) {
                let alias = self.completion.as_ref().is_some_and(|c| c.items[i].alias);
                field.replace(range, &text);
                self.completion = None;
                out.changed = true;
                // An alias inserted with its dot asks for its columns.
                if alias {
                    self.completion = super::complete::open(&field.text, field.caret(), None, kind, &self.inputs, &self.vars, &names);
                }
            }
        } else if space && out.focused && field.collapsed() && !field.multi() {
            self.completion = super::complete::open(&field.text, field.caret(), Some("all"), kind, &self.inputs, &self.vars, &names);
        } else if out.typed.is_some() || out.erased {
            // `KEYWORD`: a space after one of these opens what it wants.
            let before = &field.text[..field.caret()];
            let hint = (out.typed.as_deref() == Some(" ")).then(|| {
                let t = before.trim_end().to_lowercase();
                let word: String = t.chars().rev().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().chars().rev().collect();
                let starts = t.len() == word.len() || t[..t.len() - word.len()].ends_with([' ', '\t', '\n', '(', ',']);
                match word.as_str() {
                    "from" | "join" if starts => Some("tables"),
                    "select" | "where" | "and" | "or" | "on" | "by" | "having" if starts => Some("columns"),
                    _ => None,
                }
            });
            self.completion = if field.read_only || !field.collapsed() {
                None
            } else {
                super::complete::open(&field.text, field.caret(), hint.flatten(), kind, &self.inputs, &self.vars, &names)
            };
        } else if out.moved || (out.changed && out.typed.is_none()) {
            self.completion = None;
        }
        if let Some(c) = &self.completion
            && let Some(clicked) = c.ui(ui, p, field.screen_pos(c.span.0), area, field.size * 1.55)
            && let Some((range, text)) = c.insertion(&field.text, clicked)
        {
            field.replace(range, &text);
            self.completion = None;
            out.changed = true;
        }
        if out.changed {
            self.changed_at = now;
        }
        // What is open now takes the next Escape, and only it: the panel
        // around would otherwise see the field let go and close too.
        if out.focused && (self.completion.is_some() || self.find.open || field.multi()) {
            field.hold_escape(ui);
        }
        let ran = out.focused && run_key;
        (out, ran)
    }
}

/// The footer's buttons: `.btn` (its border transparent) and `.btn-primary`.
#[derive(Clone, Copy, PartialEq)]
enum Look2 {
    Quiet,
    Primary,
}

/// A footer's button in `r`: `.btn`, its border transparent, or
/// `.btn-primary`, the hover coming in over --dur; `.btn.armed` (the second
/// press is a choice) puts its border and word in the warning's colour, and
/// `underline` draws an `<a>`'s line. Answers a click.
#[allow(clippy::too_many_arguments)]
pub(crate) fn foot_button(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, label: &str, primary: bool, armed: bool, underline: bool) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let hover = kit::fade(ui, id, resp.hovered());
    let armed = kit::fade(ui, id.with("armed"), armed);
    let ground = if primary { kit::mix(p.accent, kit::accent_hover(p), hover) } else { p.bg_hover.gamma_multiply(hover) };
    painter.rect_filled(r, kit::RADIUS_SM, ground);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if armed > 0.0 {
        painter.rect_stroke(r, kit::RADIUS_SM, Stroke::new(1.0, p.warn.gamma_multiply(armed)), egui::StrokeKind::Inside);
    }
    let c = if primary { Color32::WHITE } else { kit::mix(kit::mix(p.text_dim, p.text, hover), p.warn, armed) };
    let g = painter.layout_no_wrap(label.to_string(), sans(13.0, if primary { 500 } else { 450 }), c);
    let gw = g.size().x;
    painter.galley(r.center() - g.size() / 2.0, g, c);
    if underline {
        let y = r.center().y + 7.5;
        painter.hline((r.center().x - gw / 2.0)..=(r.center().x + gw / 2.0), y, Stroke::new(1.0, c));
    }
    resp.clicked()
}

/// `.btn-icon`: 24 px, its glyph drawn by `glyph`; answers a click.
pub(crate) fn icon_button(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: &str, glyph: impl Fn(&egui::Painter, Color32, egui::Pos2)) -> bool {
    let id = ui.scope_id().with(id);
    let resp = ui.interact(r, id, Sense::click());
    let hover = kit::fade(ui, id, resp.hovered());
    painter.rect_filled(r, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    glyph(painter, kit::mix(p.text_dim, p.text, hover), r.center());
    resp.clicked()
}
