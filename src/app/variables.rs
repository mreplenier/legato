//! A project's variables, as variables.js has them in the seat: the two
//! scopes edited as JSON, the way DSS shows them, and above them what the
//! JSON does not say — for each name, the value a recipe will see and the
//! scope it comes from. It saves on demand: a variable changes what every
//! SQL recipe of the project runs, and half a JSON object is not a state to
//! leave in DSS.

use crate::i18n::tr;
use std::collections::HashMap;

use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::code::CodeField;
use super::form::{self, LINE};
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::ui::Server;
use crate::ui::variables::VariablesResponse;

type Read = Task<Result<VariablesResponse, String>>;

/// `.save-state`'s classes.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    Saved,
    Dirty,
    Saving,
    Error,
}

pub(crate) struct Variables {
    project: String,
    read: Option<Read>,
    saving: Option<Read>,
    /// The variables as the server last read them.
    held: Option<VariablesResponse>,
    local: CodeField,
    standard: CodeField,
    status: (State, String),
    note: (String, bool),
    scroll: f32,
    /// The badge and the name are travelling from or to another panel.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
}

/// `SCOPE_WORDS`.
fn scope_word(scope: &str) -> &str {
    match scope {
        "local" => tr("local", "locale"),
        "standard" => "standard",
        "instance" => "instance",
        "declared" => tr("declared", "déclarée"),
        "builtin" => tr("built-in", "intégrée"),
        "partition" => "partition",
        _ => "",
    }
}

/// A code area of `.cp-code-wrap`, at `--fs-xs`, empty and read-only until
/// the scopes are in.
fn area() -> CodeField {
    let mut f = CodeField::new(String::new(), true);
    f.size = 12.0;
    f.focus = false;
    f
}

impl Variables {
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Variables {
        let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
        let read = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.variables(&client, &p).await.map_err(|e| crate::ui::dss_message(&e))
        });
        Variables {
            project: project.into(),
            read: Some(read),
            saving: None,
            held: None,
            local: area(),
            standard: area(),
            status: (State::Plain, tr("Loading…", "Chargement…").into()),
            note: (String::new(), false),
            scroll: 0.0,
            hide_head: false,
        }
    }

    /// The same seat as a dataset's settings.
    pub fn rect(full: Rect) -> Rect {
        super::dataset::Dataset::rect(full)
    }

    /// The badge and the project's name, cut short of the state and the cross.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = Self::rect(full);
        let row = panel.top() + 1.0 + 10.0 + 12.0;
        let x = panel.left() + 1.0 + 12.0;
        let b = kit::Badge { text: "variables".into(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let nx = x + b.width(painter) + 9.0;
        let state_w = painter.layout_no_wrap(self.status.1.clone(), sans(12.0, 400), p.text).size().x;
        let sx = panel.right() - 1.0 - 10.0 - 24.0 - 9.0 - state_w;
        let font = sans(13.0, 550);
        let name = super::canvas::truncate(&self.project, sx - 5.0 - 5.0 - 9.0 - nx, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
        kit::Head { badge: Some((pos2(x, row), b)), name: (pos2(nx, row), vec![name], 13.0, p.text, 0.0) }
    }

    /// `fill`: the rows, the two texts, what may be written.
    fn fill(&mut self, r: VariablesResponse) {
        self.local.replace_all(r.local.clone());
        self.standard.replace_all(r.standard.clone());
        self.local.read_only = !r.local_editable;
        self.standard.read_only = !r.standard_editable;
        self.note = (r.reason.clone(), !r.reason.is_empty());
        self.held = Some(r);
        self.refresh();
    }

    /// `changed`: the scopes whose text differs from what was read.
    fn changed(&self) -> HashMap<&'static str, String> {
        let mut out = HashMap::new();
        if let Some(h) = &self.held {
            if h.local_editable && self.local.text != h.local {
                out.insert("local", self.local.text.clone());
            }
            if h.standard_editable && self.standard.text != h.standard {
                out.insert("standard", self.standard.text.clone());
            }
        }
        out
    }

    /// `refresh`: Changed, Up to date or Read-only.
    fn refresh(&mut self) {
        let Some(h) = &self.held else { return };
        let editable = h.local_editable || h.standard_editable;
        self.status = if !self.changed().is_empty() {
            (State::Dirty, tr("Changed", "Modifié").into())
        } else if editable {
            (State::Saved, tr("Up to date", "À jour").into())
        } else {
            (State::Plain, tr("Read-only", "Lecture seule").into())
        };
    }

    /// `save`: the scopes changed, each with the text it was read as.
    fn save(&mut self, server: &Server, ctx: &egui::Context, instance: &str) {
        let edits = self.changed();
        let Some(h) = &self.held else { return };
        if edits.is_empty() || self.saving.is_some() {
            return;
        }
        let base: HashMap<String, String> = edits.keys().map(|k| (k.to_string(), if *k == "local" { h.local.clone() } else { h.standard.clone() })).collect();
        let (s, i, p) = (server.clone(), instance.to_string(), h.project.clone());
        let (standard, local) = (edits.get("standard").cloned(), edits.get("local").cloned());
        self.status = (State::Saving, tr("Saving…", "Enregistrement…").into());
        self.note = (String::new(), false);
        self.saving = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.save_variables(&client, &p, standard, local, &base).await.map_err(|(_, e)| e.said())
        }));
    }

    fn settle(&mut self) {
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
                    let wrote = !r.saved_at.is_empty();
                    self.fill(r);
                    self.status = (State::Saved, if wrote { tr("Saved", "Enregistré") } else { tr("Up to date", "À jour") }.into());
                    if !wrote {
                        self.note = (tr("Same values as in DSS: nothing was written.", "Mêmes valeurs que dans DSS : rien n'a été écrit.").into(), false);
                    }
                }
                Err(e) => {
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e, true);
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, full: Rect) -> Option<Ask> {
        self.settle();
        let mut asked = None;
        let panel = Self::rect(full);
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.make_persistent_id("variables"), Sense::click_and_drag());

        // `.editor-head`: one row, the badge, the name, the state, the cross.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(panel.width() - 2.0, 10.0 + 24.0 + 10.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let row = head.top() + 10.0 + 12.0;
        if !self.hide_head {
            self.head(&painter, p, full).paint(&painter);
        }
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if super::editor::icon_button(ui, &painter, p, close, "vars-close", |pt, c, k| {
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

        // `.editor-foot`: the note and Enregistrer.
        let label = tr("Save", "Enregistrer");
        let bw = painter.layout_no_wrap(label.into(), sans(13.0, 500), p.text).size().x + 20.0;
        let inner = panel.width() - 2.0 - 20.0;
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&self.note.0), egui::TextFormat { font_id: sans(12.0, 400), color: note_color, line_height: Some(12.0 * 1.4), extra_letter_spacing: kit::TRACK, ..Default::default() });
        job.wrap.max_width = inner - bw - 10.0;
        let note = painter.layout_job(job);
        let content = note.size().y.max(27.0);
        let foot = Rect::from_min_max(pos2(panel.left() + 1.0, panel.bottom() - 1.0 - 9.0 - content - 9.0), panel.max - vec2(1.0, 1.0));
        painter.hline(panel.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
        let note_h = note.size().y;
        painter.galley(pos2(foot.left() + 10.0, foot.center().y - note_h / 2.0), note, note_color);
        let save = Rect::from_min_size(pos2(foot.right() - 10.0 - bw, foot.center().y - 13.5), vec2(bw, 27.0));
        let id = ui.make_persistent_id("vars-save");
        let resp = ui.interact(save, id, Sense::click());
        let hover = kit::fade(ui, id, resp.hovered());
        painter.rect_filled(save, kit::RADIUS_SM, kit::mix(p.accent, kit::accent_hover(p), hover));
        painter.text(save.center(), Align2::CENTER_CENTER, label, sans(13.0, 500), egui::Color32::WHITE);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ctrl_s = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        if resp.clicked() || ctrl_s {
            self.save(server, ui.ctx(), instance);
        }

        let body = Rect::from_min_max(pos2(panel.left() + 1.0, head.bottom() + 1.0), pos2(panel.right() - 1.0, foot.top() - 1.0));
        ui.scope(|ui| {
            ui.set_clip_rect(body);
            self.body(ui, p, body);
        });
        super::slot::grip(ui, p, server, panel, full);
        asked
    }

    /// `.ds-body`, scrolling: what a recipe sees, then the two scopes.
    fn body(&mut self, ui: &mut egui::Ui, p: &Palette, body: Rect) {
        let painter = ui.painter_at(body);
        let x = body.left() + 14.0;
        let w = body.width() - 28.0;
        let mut y = body.top() + 4.0 - self.scroll;
        let rule = |y: f32| painter.hline(x..=x + w, y, Stroke::new(1.0, p.border));

        // `What a recipe sees`: a row per name, the value that wins, its
        // scope, and what it hides.
        y += 13.0;
        let rows = self.held.as_ref().map_or(&[][..], |h| h.rows.as_slice());
        let count = if rows.is_empty() { String::new() } else { rows.len().to_string() };
        form::legend(&painter, p, x, y, tr("What a script sees", "Ce qu'un script voit"), &count);
        y += LINE + 9.0;
        if self.held.is_some() && rows.is_empty() {
            painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, tr("No variable defined.", "Aucune variable définie."), sans(12.0, 400), p.text_faint);
            y += LINE;
        }
        for (k, v) in rows.iter().enumerate() {
            let top = y + 3.0;
            let name = painter.layout_no_wrap(format!("${{{}}}", v.name), mono(12.0, 400), p.accent);
            let scope = painter.layout_no_wrap(scope_word(&v.scope).into(), sans(11.0, 400), p.text_faint);
            let shown = if v.scope == "partition" {
                tr("depending on the partition", "selon la partition").to_string()
            } else if v.value.is_empty() {
                tr("(empty)", "(vide)").to_string()
            } else {
                v.value.clone()
            };
            let vx = x + name.size().x + 8.0;
            let value = super::sample::wrapped(&painter, shown, mono(12.0, 400), p.text, (x + w - scope.size().x - 8.0 - vx).max(40.0), LINE);
            let mid = top + LINE / 2.0;
            painter.galley(pos2(x, mid - name.size().y / 2.0), name, p.accent);
            let vh = value.size().y.max(LINE);
            painter.galley(pos2(vx, top), value, p.text);
            painter.galley(pos2(x + w - scope.size().x, mid + 0.5 - scope.size().y / 2.0), scope, p.text_faint);
            y = top + vh;
            let sub: Vec<String> = v.shadows.iter().map(|s| format!("{} {}{} {}", tr("hides the", "masque la"), scope_word(&s.scope), tr(":", " :"), if s.value.is_empty() { tr("(empty)", "(vide)") } else { &s.value })).chain((!v.note.is_empty()).then(|| v.note.clone())).collect();
            if !sub.is_empty() {
                y += 4.0;
                y += form::hint(&painter, p, x, y, w, &sub.join(" · "), false);
            }
            y += 3.0;
            if k + 1 < rows.len() {
                painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
            }
            y += 1.0;
        }
        if let Some(why) = self.held.as_ref().map(|h| h.instance_unread.clone()).filter(|w| !w.is_empty()) {
            y += 6.0;
            y += form::hint(&painter, p, x, y, w, &tr(format!("The instance's variables could not be read ({why}): a variable that is neither here nor there may be one."), format!("Les variables de l'instance n'ont pas pu être lues ({why}) : une variable qui n'est ni ici ni là peut en être une.")), false);
        }
        y += 13.0;
        rule(y);
        y += 1.0;

        // `Local` and `Standard`: a box of JSON each, 130 and 190 px.
        let mut over_code = false;
        for (k, (legend, hint, h)) in [
            (tr("Local", "Locales"), tr("This instance's own: they do not leave with the bundle and hide a standard one of the same name.", "Propres à cette instance : elles ne partent pas avec le bundle et masquent une standard du même nom."), 130.0),
            ("Standard", tr("Travel with the bundle: what the project takes from one instance to another.", "Voyagent avec le bundle : ce que le projet emporte d'une instance à l'autre."), 190.0),
        ]
        .into_iter()
        .enumerate()
        {
            y += 13.0;
            form::legend(&painter, p, x, y, legend, "");
            // `.vars-hint`'s margins lose to `.ds-hint`'s, later in
            // app.css: its 6 px collapse into the legend's 9, and nothing
            // under it.
            y += LINE + 9.0;
            y += form::hint(&painter, p, x, y, w, hint, false);
            let wrap = Rect::from_min_size(pos2(x, y), vec2(w, h));
            painter.rect_stroke(wrap, kit::RADIUS, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            let field = if k == 0 { &mut self.local } else { &mut self.standard };
            let out = ui.push_id(legend, |ui| field.ui(ui, p, wrap.shrink(1.0), "json")).inner;
            if out.changed {
                self.refresh_after_typing();
            }
            over_code |= ui.rect_contains_pointer(wrap.intersect(body));
            y += h + 13.0;
            if k == 0 {
                rule(y);
                y += 1.0;
            }
        }
        y += 14.0;

        // The body scrolls as one, unless the pointer is over a code box,
        // which scrolls itself.
        let content = y + self.scroll - body.top();
        if ui.rect_contains_pointer(body) && !over_code {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
    }

    fn refresh_after_typing(&mut self) {
        if self.saving.is_none() {
            self.refresh();
        }
    }
}
