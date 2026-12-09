//! The composer, as compose.js has it in the seat: a new recipe or a new
//! dataset, opened already proposed — the selection as the input, the output
//! named and addressed, a query over the inputs' columns — and corrected
//! rather than filled in. Re-drafting never overwrites a field someone has
//! touched, and nothing exists in DSS until « Create ».
//!
//! What is about to exist is drawn on the flow too (`setGhosts`): the recipe
//! and its dataset, dashed, one column right of what they read.

use crate::i18n::tr;
use std::collections::HashSet;

use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::code::CodeField;
use super::form::{self, LINE};
use super::kit;
use super::theme::{Palette, mono, sans};
use super::{Task, View};
use crate::dss::datasets::DatasetField;
use crate::dss::draft::Draft;
use crate::ui::Server;
use crate::ui::create::{CreateRequest, CreateResponse, DraftResponse};
use crate::ui::flow::{FlowNode, FlowResponse};

/// `.save-state`'s classes.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    Saved,
    Saving,
    Error,
}

pub(crate) struct Compose {
    /// "recipe" or "dataset".
    pub kind: &'static str,
    project: String,
    pub inputs: Vec<String>,
    /// The project's own datasets, each with the recipe that writes it, or
    /// "" (`ownDatasets`).
    existing: Vec<(String, String)>,
    names: Vec<String>,
    asking: Option<Task<Result<DraftResponse, String>>>,
    draft: Option<Draft>,
    connections: Vec<String>,
    /// The connection the dataset's draft was asked for.
    connection: String,
    name: String,
    /// The address's fields, as the draft has them, and what is in each.
    storage: Vec<(DatasetField, String)>,
    code: CodeField,
    recipe_type: String,
    /// The fields made someone's own: "name", "code", "storage:<key>".
    touched: HashSet<String>,
    status: (State, String),
    note: (String, bool),
    editable: bool,
    creating: Option<Task<Result<CreateResponse, String>>>,
    scroll: f32,
    /// The name takes the caret, selected, once the first draft is in.
    focus_name: bool,
    /// The first proposal is framed once it can be drawn (`framePending`).
    pub frame: bool,
    ghosts: Option<(u64, Option<Ghosts>)>,
    /// The badge and the title are travelling from or to another panel.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
    Created(CreateResponse),
}

/// `.compose`: the editor's place, min(52vw, 620) wide, never leaving the
/// flow less than 360.
pub fn rect(full: Rect) -> Rect {
    let w = (full.width() * 0.52).min(620.0).min(full.width() - 360.0);
    Rect::from_min_max(pos2(full.right() - 10.0 - w, full.top() + 57.0), pos2(full.right() - 10.0, full.bottom() - 10.0))
}

/// `outputZone`: the zone most of `ins` are in, the first on a tie; an
/// object with none is in the default zone when there is one. With whether
/// the inputs disagreed.
fn output_zone<'a>(flow: &FlowResponse, ins: &[&'a FlowNode]) -> Option<(&'a str, bool)> {
    let dflt = if flow.zones.iter().any(|z| z.id == "default") { "default" } else { "" };
    let mut count: Vec<(&'a str, usize)> = vec![];
    for n in ins {
        let z: &'a str = if n.zone.is_empty() { dflt } else { n.zone.as_str() };
        if z.is_empty() {
            continue;
        }
        match count.iter_mut().find(|(id, _)| *id == z) {
            Some(c) => c.1 += 1,
            None => count.push((z, 1)),
        }
    }
    let mut best: Option<(&str, usize)> = None;
    for c in count {
        if best.is_none_or(|b| c.1 > b.1) {
            best = Some(c);
        }
    }
    let id = best?.0;
    let mixed = ins.iter().any(|n| (if n.zone.is_empty() { "default" } else { n.zone.as_str() }) != id);
    Some((id, mixed))
}

/// `sameCase`: `name` spelt the way `model` was — a warehouse in upper case
/// keeps it.
fn same_case(model: &str, name: &str) -> String {
    let letters: String = model.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    if !letters.is_empty() && letters == letters.to_uppercase() { name.to_uppercase() } else { name.to_lowercase() }
}

impl Compose {
    /// `openComposer` on the flow: the dataset selected as the first input
    /// of a recipe, nothing else.
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, flow: &FlowResponse, kind: &'static str, from: &[&FlowNode]) -> Compose {
        // `inputsFrom`: the datasets of the selection, one or several.
        let inputs = from.iter().filter(|n| kind == "recipe" && n.kind == "dataset" && n.foreign.is_empty()).map(|n| n.id.clone()).collect();
        let writer = |id: &str| {
            flow.edges.iter().filter(|e| e.to == id).find_map(|e| flow.nodes.iter().find(|n| n.id == e.from && n.kind == "recipe")).map_or(String::new(), |r| r.name.clone())
        };
        let existing: Vec<(String, String)> = flow.nodes.iter().filter(|n| n.kind == "dataset" && n.foreign.is_empty()).map(|n| (n.id.clone(), writer(&n.id))).collect();
        let mut code = CodeField::new(String::new(), false);
        code.size = 12.0;
        code.focus = false;
        let mut c = Compose {
            kind,
            project: flow.project_key.clone(),
            inputs,
            names: existing.iter().map(|e| e.0.clone()).collect(),
            existing,
            asking: None,
            draft: None,
            connections: vec![],
            connection: String::new(),
            name: String::new(),
            storage: vec![],
            code,
            recipe_type: String::new(),
            touched: HashSet::new(),
            status: (State::Plain, String::new()),
            note: (String::new(), false),
            editable: true,
            creating: None,
            scroll: 0.0,
            focus_name: true,
            frame: true,
            ghosts: None,
            hide_head: false,
        };
        c.redraft(server, ctx, instance);
        c
    }

    fn title(&self) -> &'static str {
        if self.kind == "recipe" { tr("New script", "Nouveau script") } else { tr("New dataset", "Nouveau dataset") }
    }

    /// The badge and the title, cut short of the state and the cross.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = rect(full);
        let row = panel.top() + 1.0 + 10.0 + 12.0;
        let x = panel.left() + 1.0 + 12.0;
        let b = kit::Badge { text: tr("new", "nouveau").into(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let nx = x + b.width(painter) + 9.0;
        kit::Head { badge: Some((pos2(x, row), b)), name: (pos2(nx, row), vec![self.title().into()], 13.0, p.text, 0.0) }
    }

    /// `recipeName`: DSS's convention, kept true as the output is renamed.
    fn recipe_name(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() { String::new() } else { format!("compute_{name}") }
    }

    /// The dataset named, when it exists, with what writes it.
    fn found(&self) -> Option<&(String, String)> {
        let name = self.name.trim();
        if self.kind != "recipe" {
            return None;
        }
        self.existing.iter().find(|e| e.0 == name)
    }

    /// `toggleInput`, Maj+clic on a dataset of the flow: in or out.
    pub fn toggle_input(&mut self, server: &Server, ctx: &egui::Context, instance: &str, n: &FlowNode) -> bool {
        if self.kind != "recipe" || n.kind != "dataset" {
            return false;
        }
        match self.inputs.iter().position(|i| *i == n.id) {
            Some(i) => {
                self.inputs.remove(i);
            }
            None => self.inputs.push(n.id.clone()),
        }
        self.redraft(server, ctx, instance);
        true
    }

    /// `redraft`: the server asked what this should look like; a question
    /// asked after it replaces it.
    fn redraft(&mut self, server: &Server, ctx: &egui::Context, instance: &str) {
        if self.kind == "recipe" && self.inputs.is_empty() {
            self.asking = None;
            self.draft = None;
            self.apply(None);
            self.status = (State::Plain, String::new());
            return;
        }
        self.status = (State::Plain, "Proposition…".into());
        let (s, i, p, kind) = (server.clone(), instance.to_string(), self.project.clone(), self.kind);
        let inputs = self.inputs.clone();
        // A dataset's address follows the connection picked for it.
        let connection = if kind == "dataset" { self.connection.clone() } else { String::new() };
        self.asking = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.create_draft(&client, &p, kind, &inputs, &connection).await.map_err(|e| format!("{e:#}"))
        }));
    }

    /// `applyDraft`: every field nobody has touched takes the draft's.
    fn apply(&mut self, draft: Option<&Draft>) {
        let Some(d) = draft else {
            self.recipe_type.clear();
            if !self.touched.contains("code") {
                self.code.replace_all(String::new());
            }
            return;
        };
        self.recipe_type = d.recipe_type.clone();
        if !self.touched.contains("name") {
            self.name = d.name.clone();
        }
        if !self.touched.contains("code") {
            self.code.replace_all(d.payload.clone());
        }
        // `renderStorage`: the draft's fields, keeping what was typed in one.
        let before = std::mem::take(&mut self.storage);
        self.storage = d
            .storage
            .iter()
            .map(|f| {
                let typed = before.iter().find(|(b, _)| b.key == f.key).filter(|_| self.touched.contains(&format!("storage:{}", f.key)));
                (f.clone(), typed.map_or(f.value.clone(), |(_, v)| v.clone()))
            })
            .collect();
    }

    /// `followName`: the table follows the dataset's name, until it is typed.
    fn follow_name(&mut self) {
        let name = self.name.trim().to_string();
        for (f, v) in &mut self.storage {
            if matches!(f.key.as_str(), "table" | "collection" | "index" | "topic") && !self.touched.contains(&format!("storage:{}", f.key)) {
                *v = same_case(v, &name);
            }
        }
    }

    /// `followHeader`: the draft's first line names the recipe, while the
    /// code is still the draft's.
    fn follow_header(&mut self) {
        if self.touched.contains("code") || self.draft.is_none() {
            return;
        }
        let Some(first) = self.code.text.lines().next().filter(|l| l.starts_with("-- compute_")) else { return };
        let rest = self.code.text[first.len()..].to_string();
        let name = self.recipe_name();
        self.code.replace_all(format!("-- {}{rest}", if name.is_empty() { "compute_" } else { &name }));
    }

    fn settle(&mut self) {
        if let Some(got) = self.asking.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.asking = None;
            match got {
                Ok(r) => {
                    self.connections = r.connections;
                    self.apply(Some(&r.draft));
                    if !r.editable {
                        self.note = (if r.reason.is_empty() { tr("Read-only.", "Lecture seule.").into() } else { r.reason }, true);
                        self.editable = false;
                    } else {
                        self.editable = true;
                        self.note = (r.draft.note.clone(), !r.draft.note.is_empty());
                    }
                    self.draft = Some(r.draft);
                    self.status = (State::Plain, String::new());
                }
                Err(e) => {
                    self.status = (State::Error, tr("Error", "Erreur").into());
                    self.note = (e, false);
                }
            }
        }
    }

    /// `create`: what the panel holds, sent as it is.
    fn create(&mut self, server: &Server, ctx: &egui::Context, instance: &str, flow: &FlowResponse) {
        if self.creating.is_some() {
            return;
        }
        let name = self.name.trim().to_string();
        if name.is_empty() {
            self.note = (tr("Give the output a name.", "Donnez un nom à la sortie.").into(), false);
            self.focus_name = true;
            return;
        }
        if self.kind == "recipe" && self.inputs.is_empty() {
            self.note = (tr("A script is created from what it reads: add at least one input.", "Un script se crée à partir de ce qu'il lit : ajoutez au moins une entrée.").into(), false);
            return;
        }
        if let Some((_, by)) = self.found().filter(|f| !f.1.is_empty()) {
            self.note = (tr(format!("{name} is already written by {by}: a dataset has only one producer."), format!("{name} est déjà écrit par {by} : un dataset n'a qu'un producteur.")), false);
            return;
        }
        let recipe = self.kind == "recipe";
        let ins: Vec<&FlowNode> = self.inputs.iter().filter_map(|id| flow.nodes.iter().find(|n| n.id == *id)).collect();
        let req = CreateRequest {
            instance: instance.into(),
            project: self.project.clone(),
            kind: self.kind.into(),
            name,
            r#type: self.draft.as_ref().map_or(String::new(), |d| d.r#type.clone()),
            storage: self.storage.iter().map(|(f, v)| DatasetField { key: f.key.clone(), value: v.trim().to_string(), ..Default::default() }).collect(),
            inputs: self.inputs.clone(),
            recipe_name: self.recipe_name(),
            recipe_type: self.recipe_type.clone(),
            payload: if recipe { self.code.text.clone() } else { String::new() },
            reuse_output: self.found().is_some(),
            zone: output_zone(flow, &ins).map_or(String::new(), |z| z.0.to_string()),
        };
        self.status = (State::Saving, tr("Creating…", "Création…").into());
        self.note = (String::new(), false);
        let s = server.clone();
        self.creating = Some(Task::spawn(ctx, async move {
            let client = s.client(&req.instance).map_err(|e| format!("{e:#}"))?;
            s.create(&client, &req).await.map_err(|(_, e)| e.error)
        }));
    }

    /// The kind switched: the address and the code belonged to the other.
    fn switch(&mut self, server: &Server, ctx: &egui::Context, instance: &str, kind: &'static str) {
        self.kind = kind;
        self.touched.clear();
        self.connection.clear();
        self.draft = None;
        self.name.clear();
        self.code.replace_all(String::new());
        self.redraft(server, ctx, instance);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, flow: &FlowResponse, full: Rect) -> Option<Ask> {
        self.settle();
        let mut asked = None;
        if let Some(got) = self.creating.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.creating = None;
            match got {
                Ok(r) => {
                    self.status = (State::Saved, tr("Created", "Créé").into());
                    asked = Some(Ask::Created(r));
                }
                Err(e) => {
                    self.status = (State::Error, tr("Failed", "Échec").into());
                    self.note = (e, false);
                }
            }
        }
        // Ctrl+Enter creates from anywhere in the panel, the code included.
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
            self.create(server, ui.ctx(), instance, flow);
        }
        let panel = rect(full);
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.make_persistent_id("compose"), Sense::click_and_drag());

        // `.editor-head`: the badge, the title, the state, the cross.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(panel.width() - 2.0, 10.0 + 24.0 + 10.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let row = head.top() + 10.0 + 12.0;
        if !self.hide_head {
            self.head(&painter, p, full).paint(&painter);
        }
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if super::editor::icon_button(ui, &painter, p, close, "cp-close", |pt, c, k| {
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
        let sg = painter.layout_no_wrap(text.clone(), sans(12.0, 400), color);
        let sx = close.left() - 9.0 - sg.size().x;
        painter.galley(pos2(sx, row - sg.size().y / 2.0), sg, color);
        if !text.is_empty() {
            painter.circle_filled(pos2(sx - 5.0 - 2.5, row), 2.5, color);
        }

        // `.cp-modes`: Recipe or Dataset.
        let modes = Rect::from_min_max(pos2(head.left(), head.bottom() + 1.0), pos2(head.right(), head.bottom() + 1.0 + 10.0 + 30.0 + 10.0));
        painter.hline(panel.x_range(), modes.bottom(), Stroke::new(1.0, p.border));
        let pressed = if self.kind == "recipe" { 0 } else { 1 };
        if let Some(k) = form::seg(ui, &painter, p, pos2(modes.left() + 12.0, modes.top() + 10.0), ui.make_persistent_id("cp-kind"), &["Script", "Dataset"], pressed, None)
            && k != pressed
        {
            self.switch(server, ui.ctx(), instance, if k == 0 { "recipe" } else { "dataset" });
        }

        // `.editor-foot`: the note and Create.
        let label = if self.kind == "recipe" { tr("Create the script", "Créer le script") } else { tr("Create the dataset", "Créer le dataset") };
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
        let make = Rect::from_min_size(pos2(foot.right() - 10.0 - bw, foot.center().y - 13.5), vec2(bw, 27.0));
        let id = ui.make_persistent_id("cp-create");
        let resp = ui.interact(make, id, Sense::click());
        let hover = kit::fade(ui, id, resp.hovered());
        painter.rect_filled(make, kit::RADIUS_SM, kit::mix(p.accent, kit::accent_hover(p), hover));
        painter.text(make.center(), Align2::CENTER_CENTER, label, sans(13.0, 500), egui::Color32::WHITE);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // Disabled while read-only or creating; Ctrl+Enter is not.
        if resp.clicked() && self.editable && self.creating.is_none() {
            self.create(server, ui.ctx(), instance, flow);
        }

        let body = Rect::from_min_max(pos2(panel.left() + 1.0, modes.bottom() + 1.0), pos2(panel.right() - 1.0, foot.top() - 1.0));
        ui.scope(|ui| {
            ui.set_clip_rect(body);
            self.body(ui, server, p, instance, flow, body);
        });
        asked
    }

    /// `.ds-body`, scrolling: Inputs, Output, Code — the code taking what
    /// the others leave, 240 px at least.
    fn body(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, flow: &FlowResponse, body: Rect) {
        let painter = ui.painter_at(body);
        let x = body.left() + 14.0;
        let w = body.width() - 28.0;
        let mut y = body.top() + 4.0 - self.scroll;
        let rule = |y: f32| painter.hline(x..=x + w, y, Stroke::new(1.0, p.border));
        let recipe = self.kind == "recipe";
        let mut redraft = false;

        // `Inputs`: a chip per input, its × taking it out.
        if recipe {
            y += 13.0;
            let count = if self.inputs.is_empty() { String::new() } else { self.inputs.len().to_string() };
            form::legend(&painter, p, x, y, tr("Inputs", "Entrées"), &count);
            y += LINE + 9.0;
            if self.inputs.is_empty() {
                painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, tr("No input — Shift+click on a dataset of the flow.", "Aucune entrée — Maj+clic sur un dataset du flow."), sans(12.0, 400), p.text_faint);
                y += LINE;
            } else {
                let mut cx = x;
                let mut gone = None;
                for (k, name) in self.inputs.iter().enumerate() {
                    let font = mono(12.0, 400);
                    let shown = super::canvas::truncate(name, 220.0, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
                    let g = painter.layout_no_wrap(shown, font, p.text);
                    let cw = 1.0 + 9.0 + g.size().x + 5.0 + 16.0 + 4.0 + 1.0;
                    if cx > x && cx + cw > x + w {
                        cx = x;
                        y += 22.0 + 5.0;
                    }
                    let chip = Rect::from_min_size(pos2(cx, y), vec2(cw, 22.0));
                    painter.rect(chip, 11.0, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    painter.galley(pos2(chip.left() + 10.0, chip.center().y - g.size().y / 2.0), g, p.text);
                    let xr = Rect::from_center_size(pos2(chip.right() - 1.0 - 4.0 - 8.0, chip.center().y), vec2(16.0, 16.0));
                    let id = ui.make_persistent_id(("cp-chip-x", k));
                    let resp = ui.interact(xr, id, Sense::click());
                    let hover = kit::fade(ui, id, resp.hovered());
                    painter.circle_filled(xr.center(), 8.0, p.bg_hover.gamma_multiply(hover));
                    painter.text(xr.center(), Align2::CENTER_CENTER, "×", sans(13.0, 400), kit::mix(p.text_faint, p.text, hover));
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        gone = Some(k);
                    }
                    cx += cw + 5.0;
                }
                y += 22.0;
                if let Some(k) = gone {
                    self.inputs.remove(k);
                    redraft = true;
                }
            }
            y += 6.0;
            y += form::hint(&painter, p, x, y, w, tr("Shift+click on a dataset of the flow to add or remove it.", "Maj+clic sur un dataset du flow pour l'ajouter ou l'enlever."), false);
            y += 13.0;
            rule(y);
            y += 1.0;
        }

        // `Output`: the name, what it will do, the address.
        let found = self.found().cloned();
        y += 13.0;
        form::legend_in(&painter, x, y, tr("Output", "Sortie"), "", if found.is_some() { p.text_faint } else { p.text_dim }, p.text_faint);
        y += LINE + 9.0;
        form::label(&painter, p, x, y, tr("Name", "Nom"));
        y += LINE + 5.0;
        let field = Rect::from_min_size(pos2(x, y), vec2(w, 29.0));
        let id = ui.make_persistent_id("cp-name");
        let resp = kit::input(ui, &painter, p, field, id, &mut self.name, tr("dataset_name", "nom_du_dataset"), mono(12.0, 400), vec2(10.0, 0.0), true, None);
        let before = self.name.clone();
        kit::suggest(ui, &painter, p, &resp, field, &mut self.name, &self.names);
        if resp.changed() || self.name != before {
            self.touched.insert("name".into());
            // The table stops following once the name is an existing
            // dataset: there is no table of ours to name any more.
            if self.found().is_none() {
                self.follow_name();
            }
            self.follow_header();
        }
        if self.focus_name && self.asking.is_none() {
            self.focus_name = false;
            ui.memory_mut(|m| m.request_focus(id));
            let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(self.name.chars().count()))));
            st.store(ui.ctx(), id);
        }
        y = field.bottom();
        let found = self.found().cloned();
        let name = self.name.trim();
        // `renderOutputState`.
        let state = match &found {
            Some((_, by)) if !by.is_empty() => Some((tr(format!("{name} already exists and is written by {by} — DSS accepts only one script per dataset. Delete {by} first, or pick another name."), format!("{name} existe déjà et est écrit par {by} — DSS n'accepte qu'un script par dataset. Supprimez {by} d'abord, ou choisissez un autre nom.")), true)),
            Some(_) => Some((tr(format!("{name} already exists: this script will write it, and its address is not touched."), format!("{name} existe déjà : ce script l'écrira, et son adresse n'est pas touchée.")), false)),
            None if recipe && !name.is_empty() => {
                let ins: Vec<&FlowNode> = self.inputs.iter().filter_map(|id| flow.nodes.iter().find(|n| n.id == *id)).collect();
                Some((
                    match output_zone(flow, &ins) {
                        Some((id, mixed)) => {
                            let zone = flow.zones.iter().find(|z| z.id == id).map_or(id, |z| if z.name.is_empty() { id } else { z.name.as_str() });
                            tr(format!("{name} will be created in zone {zone}{}", if mixed { " — the inputs come from several zones, this one has the most." } else { "." }), format!("{name} sera créé dans la zone {zone}{}", if mixed { " — les entrées viennent de plusieurs zones, celle-ci est la plus représentée." } else { "." }))
                        }
                        None => tr(format!("{name} will be created."), format!("{name} sera créé.")),
                    },
                    false,
                ))
            }
            None => None,
        };
        if let Some((text, warn)) = state {
            y += 6.0;
            y += form::hint(&painter, p, x, y, w, &text, warn);
        }
        // The address, two fields to a row unless one is wide; hidden for
        // a dataset that already has one.
        if found.is_none() {
            y += 11.0;
            let half = (w - 11.0) / 2.0;
            let mut col = 0;
            let dataset = !recipe;
            let mut picked = None;
            for (f, v) in &mut self.storage {
                if f.wide && col == 1 {
                    col = 0;
                    y += LINE + 5.0 + 29.0 + 11.0;
                }
                let (fx, fw) = if f.wide { (x, w) } else { (x + col as f32 * (half + 11.0), half) };
                form::label(&painter, p, fx, y, if f.label.is_empty() { &f.key } else { &f.label });
                let r = Rect::from_min_size(pos2(fx, y + LINE + 5.0), vec2(fw, 29.0));
                let resp = kit::input(ui, &painter, p, r, ui.make_persistent_id(("cp-f", &f.key)), v, "", mono(12.0, 400), vec2(10.0, 0.0), true, None);
                if resp.changed() {
                    self.touched.insert(format!("storage:{}", f.key));
                }
                if f.key == "connection" {
                    let typed = v.clone();
                    kit::suggest(ui, &painter, p, &resp, r, v, &self.connections);
                    if *v != typed {
                        self.touched.insert("storage:connection".into());
                    }
                    // `change`: the field left, or a suggestion taken.
                    let next = v.trim();
                    if dataset && !next.is_empty() && next != self.connection && (resp.lost_focus() || *v != typed) {
                        picked = Some(next.to_string());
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
            if !self.storage.is_empty() {
                y -= 11.0;
            }
            // Another connection is another kind of address: the draft is
            // asked again, the other fields start over from it.
            if let Some(next) = picked {
                self.connection = next;
                self.touched.retain(|k| !k.starts_with("storage:") || k == "storage:connection");
                redraft = true;
            }
        }
        if !recipe {
            y += 6.0;
            y += form::hint(&painter, p, x, y, w, tr("The table must already exist on the connection: this dataset declares it, it does not create it.", "La table doit déjà exister sur la connexion : ce dataset la déclare, il ne la crée pas."), false);
        }
        y += 13.0;

        // `Code`, with the recipe's type beside it.
        let mut over_code = false;
        if recipe {
            rule(y);
            y += 1.0;
            y += 13.0;
            form::legend(&painter, p, x, y, "Code", &self.recipe_type.to_uppercase());
            y += LINE + 9.0;
            let h = (body.bottom() - 14.0 - 13.0 - y).max(240.0);
            let wrap = Rect::from_min_size(pos2(x, y), vec2(w, h));
            painter.rect_stroke(wrap, kit::RADIUS, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            let kind = self.recipe_type.clone();
            let out = ui.push_id("cp-code", |ui| self.code.ui(ui, p, wrap.shrink(1.0), &kind)).inner;
            if out.changed {
                self.touched.insert("code".into());
            }
            over_code = ui.rect_contains_pointer(wrap.intersect(body));
            y += h + 13.0;
        }
        y += 14.0;
        if redraft {
            self.redraft(server, ui.ctx(), instance);
        }

        let content = y + self.scroll - body.top();
        if ui.rect_contains_pointer(body) && !over_code {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
    }

    /// What is being proposed, as placed by `ghosts`.
    pub fn shown(&self) -> Option<&Ghosts> {
        self.ghosts.as_ref().and_then(|g| g.1.as_ref())
    }

    /// `composerPreview` placed on `flow` (`_placeGhosts`), kept while
    /// neither changes. Answers what to frame, the first time there is
    /// something drawn.
    pub fn ghosts(&mut self, flow: &FlowResponse) -> Option<[f64; 4]> {
        use std::hash::{Hash, Hasher};
        let name = self.name.trim().to_string();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&name, &self.inputs, self.kind, flow.nodes.len(), flow.width.to_bits(), flow.height.to_bits()).hash(&mut h);
        let key = h.finish();
        if self.ghosts.as_ref().is_none_or(|g| g.0 != key) {
            // A source dataset gets none: nothing reads it nor writes it yet.
            let shown = !name.is_empty() && self.kind == "recipe" && !self.inputs.is_empty() && !flow.nodes.is_empty();
            let reuse = self.found().is_some();
            self.ghosts = Some((key, shown.then(|| place(flow, &self.inputs, &name, &self.recipe_name(), reuse))));
        }
        let around = self.shown().map(|g| g.around).filter(|_| self.frame);
        if around.is_some() {
            self.frame = false;
        }
        around
    }
}

/// A box about to exist, in flow units.
struct Ghost {
    r: [f64; 4],
    label: String,
    chip: bool,
}

/// What is about to exist, as the flow draws it: the boxes, the wires,
/// what framing it takes in, and the zone grown to hold it.
pub(crate) struct Ghosts {
    boxes: Vec<Ghost>,
    edges: Vec<[(f64, f64); 2]>,
    pub around: [f64; 4],
    pub grown: Option<(String, [f64; 4])>,
}

/// `ZONE_GHOST_PAD`.
const ZONE_PAD: f64 = 22.0;

/// `_placeGhosts`: one column right of the furthest input, level with the
/// inputs of the zone it goes in, slid down until nothing is in the way.
fn place(flow: &FlowResponse, inputs: &[String], dataset: &str, recipe: &str, reuse: bool) -> Ghosts {
    let ins: Vec<&FlowNode> = inputs.iter().filter_map(|id| flow.nodes.iter().find(|n| n.id == *id)).collect();
    // `_sampleBox`: the size the real thing will be, off one that exists.
    let sample = |kind: &str| flow.nodes.iter().find(|n| n.kind == kind).map_or(if kind == "recipe" { (58.0, 22.0) } else { (150.0, 34.0) }, |n| (n.w, n.h));
    let (ds, rc) = (sample("dataset"), sample("recipe"));
    let home = output_zone(flow, &ins).map(|z| z.0.to_string());
    let gap = column_gap(flow, home.as_deref());
    let (mut x, mut y);
    if !ins.is_empty() {
        x = ins.iter().map(|n| n.x + n.w).fold(f64::NEG_INFINITY, f64::max) + gap;
        let beside: Vec<&&FlowNode> = match &home {
            Some(h) => ins.iter().filter(|n| (if n.zone.is_empty() { "default" } else { n.zone.as_str() }) == h).collect(),
            None => ins.iter().collect(),
        };
        y = beside.iter().map(|n| n.y + n.h / 2.0).sum::<f64>() / beside.len() as f64;
    } else {
        x = flow.width + gap;
        y = flow.height / 2.0;
    }
    let width = if reuse { rc.0 } else { (if recipe.is_empty() { 0.0 } else { rc.0 + gap }) + ds.0 };
    y = free_band(flow, x, width, y, ds.1.max(rc.1), gap);
    let target = if reuse { flow.nodes.iter().find(|n| n.id == dataset) } else { None };
    let mut boxes = vec![];
    let mut edges = vec![];
    let mut chip = None;
    if !recipe.is_empty() {
        chip = Some([x, y - rc.1 / 2.0, rc.0, rc.1]);
        boxes.push(Ghost { r: chip.unwrap(), label: recipe.into(), chip: true });
        x += rc.0 + gap;
    }
    let out = match target {
        Some(t) => [t.x, t.y, t.w, t.h],
        None => {
            let r = [x, y - ds.1 / 2.0, ds.0, ds.1];
            boxes.push(Ghost { r, label: dataset.into(), chip: false });
            r
        }
    };
    let head = chip.unwrap_or(out);
    for n in &ins {
        edges.push([(n.x + n.w, n.y + n.h / 2.0), (head[0], y)]);
    }
    if let Some(c) = chip {
        edges.push([(c[0] + c[2], y), (out[0], out[1] + out[3] / 2.0)]);
    }
    // `_growZoneFor`: the zone's box holds what is about to be in it.
    let mut grown = None;
    if let Some(id) = home.filter(|_| !boxes.is_empty() && !ins.is_empty() && flow.zones.len() >= 2)
        && let Some(z) = flow.zones.iter().find(|z| z.id == id)
    {
        let (mut x0, mut y0, mut x1, mut y1) = (z.x, z.y, z.x + z.w, z.y + z.h);
        for b in &boxes {
            x0 = x0.min(b.r[0] - ZONE_PAD);
            y0 = y0.min(b.r[1] - ZONE_PAD);
            x1 = x1.max(b.r[0] + b.r[2] + ZONE_PAD);
            y1 = y1.max(b.r[1] + b.r[3] + ZONE_PAD);
        }
        grown = Some((id, [x0, y0, x1 - x0, y1 - y0]));
    }
    let mut around = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let rects = ins.iter().map(|n| [n.x, n.y, n.w, n.h]).chain(boxes.iter().map(|b| b.r)).chain(target.map(|_| out));
    for r in rects {
        around = [around[0].min(r[0]), around[1].min(r[1]), around[2].max(r[0] + r[2]), around[3].max(r[1] + r[3])];
    }
    Ghosts { boxes, edges, around, grown }
}

/// `_freeBand`: a band slid down from `y` until no card is in it.
fn free_band(flow: &FlowResponse, x: f64, w: f64, mut y: f64, h: f64, gap: f64) -> f64 {
    let step = h + gap / 2.0;
    for _ in 0..60 {
        let (top, bottom) = (y - h / 2.0 - 6.0, y + h / 2.0 + 6.0);
        if !flow.nodes.iter().any(|n| !(n.x > x + w || n.x + n.w < x || n.y > bottom || n.y + n.h < top)) {
            return y;
        }
        y += step;
    }
    flow.height + h
}

/// `_columnGap`: the smallest gap an edge of the zone spans, else the
/// whole flow's, else 48.
fn column_gap(flow: &FlowResponse, zone: Option<&str>) -> f64 {
    let mut best = f64::INFINITY;
    for e in flow.edges.iter().filter(|e| !e.cross) {
        let (Some(from), Some(to)) = (flow.nodes.iter().find(|n| n.id == e.from), flow.nodes.iter().find(|n| n.id == e.to)) else { continue };
        if zone.is_some_and(|z| from.zone != z) {
            continue;
        }
        let gap = to.x - (from.x + from.w);
        if gap > 0.0 && gap < best {
            best = gap;
        }
    }
    if best.is_finite() {
        best
    } else if zone.is_some() {
        column_gap(flow, None)
    } else {
        48.0
    }
}

/// `_drawGhosts`: dashed in the accent, the wires at 0.75, the boxes on
/// the raised ground, their names in the accent.
pub fn paint_ghosts(painter: &egui::Painter, p: &Palette, view: View, g: &Ghosts, alpha: f32) {
    let z = view.zoom;
    let stroke = |a: f32| Stroke::new((0.9 * z).max(1.4), p.accent.gamma_multiply(a * alpha));
    let at = |x: f64, y: f64| view.to_screen(x, y);
    for [a, b] in &g.edges {
        let (a, b) = (at(a.0, a.1), at(b.0, b.1));
        let pts: Vec<egui::Pos2> = if z < super::canvas::SIMPLE {
            vec![a, b]
        } else {
            let mx = (a.x + b.x) / 2.0;
            egui::epaint::CubicBezierShape::from_points_stroke([a, pos2(mx, a.y), pos2(mx, b.y), b], false, egui::Color32::TRANSPARENT, Stroke::NONE).flatten(Some(0.25))
        };
        painter.extend(egui::Shape::dashed_line(&pts, stroke(0.75), 5.0, 4.0));
    }
    let font = sans((11.0 * z).max(9.5), 500);
    for b in &g.boxes {
        let r = Rect::from_min_size(at(b.r[0], b.r[1]), vec2(b.r[2] as f32 * z, b.r[3] as f32 * z));
        let radius = if b.chip { 8.0 } else { 6.0 } * z;
        painter.rect_filled(r, radius, p.bg_elevated.gamma_multiply(0.92 * alpha));
        let mut pts = super::canvas::rounded_rect_points(r, radius);
        pts.push(pts[0]);
        painter.extend(egui::Shape::dashed_line(&pts, stroke(1.0), 5.0, 4.0));
        let text = super::canvas::truncate_middle(&b.label, (b.r[2] as f32 - 14.0) * z, |t| painter.layout_no_wrap(t.into(), font.clone(), p.accent).size().x);
        let tg = painter.layout_no_wrap(text, font.clone(), p.accent.gamma_multiply(alpha));
        painter.galley(pos2(r.left() + 7.0 * z, r.center().y - tg.size().y / 2.0), tg, p.accent);
    }
}
