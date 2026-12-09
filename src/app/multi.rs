//! Several objects acted on at once, as multi.js has them: the selection in
//! the inspector's place, made on the canvas — Maj+clic adds or removes a
//! card, Maj+glisser boxes several — and each action keeping the rule it has
//! for one object, scaled up. A zone change is shown as a plan before it
//! happens and moves exactly what the plan named; a build of several arms,
//! whatever its mode; deleting opens the removal panel on the whole set.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use eframe::egui::text::{LayoutJob, TextFormat};

use super::Task;
use super::form::LINE;
use super::inspector::{self, ButtonLook, Tone, soft_wrap};
use super::kit;
use super::theme::{Palette, mono, sans};
use super::View;
use crate::dss::build::BuildMode;
use crate::dss::zones::ZonePlan;
use crate::ui::Server;
use crate::ui::flow::{FlowNode, FlowResponse};
use crate::ui::remove::ZoneMoveResult;

/// `ARM_TIMEOUT`.
const ARM_S: f64 = 6.0;

/// The three builds, as `#multi-build` lists them, and `BUILD_WORDS`.
/// Each word in English and in French.
const BUILDS: [([&str; 2], BuildMode, [&str; 2]); 3] = [
    (["These objects", "Ces objets"], BuildMode::Only, ["these objects alone", "ces objets seuls"]),
    (["What is missing", "Ce qui manque"], BuildMode::Missing, ["what is missing upstream", "ce qui manque en amont"]),
    (["All upstream", "Tout l'amont"], BuildMode::All, ["all of their upstream", "tout leur amont"]),
];

#[derive(Default)]
pub(crate) struct Multi {
    pub ids: Vec<String>,
    /// The zone select: its list open, the value picked ("" for none,
    /// "__new__" for a zone to create), and the new zone's name.
    menu: bool,
    target: String,
    naming: String,
    /// The plan on screen, and the one asked: an answer about one set.
    plan: Option<ZonePlan>,
    asking: Option<Task<Result<ZonePlan, String>>>,
    moving: Option<Task<Result<ZoneMoveResult, String>>>,
    zone_note: Option<(String, Tone)>,
    /// The build armed, and since when.
    armed: Option<(usize, f64)>,
    build_note: Option<(String, Tone)>,
    /// The object a build started from here is told about, and how many
    /// were left out.
    starting: Option<(String, usize, usize)>,
    scroll: f32,
    /// The badge and the name are travelling from or to another panel.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
    /// An object dropped from the selection.
    Change(Vec<String>),
    /// A name pressed: its card brought to the middle.
    Focus(String),
    Build(BuildMode, Vec<String>),
    Compose,
    Storage,
    Delete(Vec<String>),
    /// The move's answer, or none when it failed: the flow is read again.
    Moved(Option<ZoneMoveResult>),
}

impl Multi {
    /// `showMulti`: a set of another size or order drops what was said
    /// about the last one — and so does `fresh`, the set shown again.
    pub fn set(&mut self, ids: Vec<String>, fresh: bool) {
        if fresh || ids != self.ids {
            self.plan = None;
            self.asking = None;
            self.armed = None;
            self.build_note = None;
            self.zone_note = None;
        }
        self.ids = ids;
    }

    /// `buildMulti`: the keyboard's and the menu's way in, the same button
    /// armed or fired.
    pub fn press_build(&mut self, mode: BuildMode, f: &FlowResponse, now: f64) -> Option<Ask> {
        let i = BUILDS.iter().position(|b| b.1 == mode)?;
        self.press(i, f, now)
    }

    /// `focusMultiZone`: the zone's list open.
    pub fn focus_zone(&mut self) {
        self.menu = true;
        self.scroll = 0.0;
    }

    /// A build of this set has started, or not: said under its buttons.
    pub fn started(&mut self, object: &str, tone: Tone, text: String) {
        let Some((_, n, left)) = self.starting.take_if(|s| s.0 == object) else { return };
        self.build_note = Some(match tone {
            Tone::Failed => (text, Tone::Failed),
            _ => {
                let s = if n > 1 { "s" } else { "" };
                let tail = if left > 0 { tr(format!(" — {left} from another project left aside"), format!(" — {left} d'un autre projet laissé{} de côté", if left > 1 { "s" } else { "" })) } else { String::new() };
                (tr(format!("Build of {n} object{s} started{tail}."), format!("Build de {n} objet{s} lancé{tail}.")), Tone::Running)
            }
        });
    }

    fn nodes<'a>(&self, f: &'a FlowResponse) -> Vec<&'a FlowNode> {
        self.ids.iter().filter_map(|id| f.nodes.iter().find(|n| &n.id == id)).collect()
    }

    fn press(&mut self, i: usize, f: &FlowResponse, now: f64) -> Option<Ask> {
        let local: Vec<String> = self.nodes(f).iter().filter(|n| n.foreign.is_empty()).map(|n| n.id.clone()).collect();
        if self.armed.is_some_and(|(k, _)| k == i) {
            self.armed = None;
            self.build_note = Some((tr("Starting the build…", "Démarrage du build…").into(), Tone::Running));
            let left = self.ids.len() - local.len();
            self.starting = local.first().map(|o| (o.clone(), local.len(), left));
            return Some(Ask::Build(BUILDS[i].1, local));
        }
        let n = local.len();
        self.armed = Some((i, now));
        let ([en, fr], s) = (BUILDS[i].2, if n > 1 { "s" } else { "" });
        self.build_note = Some((tr(format!("Will build {en} for {n} object{s}, in a single job. Confirm to start."), format!("Construira {fr} pour {n} objet{s}, en un seul job. Confirmez pour lancer.")), Tone::Failed));
        None
    }

    /// `askPlan`: what moving the set into the zone picked would do.
    fn ask_plan(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let new_zone = if self.target == "__new__" { self.naming.trim().to_string() } else { String::new() };
        if self.target.is_empty() || (self.target == "__new__" && new_zone.is_empty()) {
            self.plan = None;
            self.asking = None;
            return;
        }
        self.zone_note = Some((tr("Working out the move…", "Calcul du déplacement…").into(), Tone::Plain));
        let zone = if self.target == "__new__" { String::new() } else { self.target.clone() };
        let (s, i, p, ids) = (server.clone(), instance.to_string(), project.to_string(), self.ids.clone());
        self.asking = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.zone_plan(&client, &p, &zone, &new_zone, &ids).await.map_err(|(_, e)| e.said())
        }));
    }

    /// `move`: exactly what the plan named.
    fn go(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        let Some(plan) = self.plan.take().filter(|p| !p.moving.is_empty()) else { return };
        self.zone_note = Some((tr("Moving…", "Déplacement…").into(), Tone::Running));
        let (zone, new_zone) = if plan.create { (String::new(), plan.zone_name.clone()) } else { (plan.zone.clone(), String::new()) };
        let refs: Vec<String> = plan.moving.iter().map(|m| m.r#ref.clone()).collect();
        let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
        self.moving = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.move_to_zone(&client, &p, &zone, &new_zone, &refs).await.map_err(|e| format!("{e:#}"))
        }));
    }

    /// The badge, on the accent, and how many objects.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let inner = inspector::rect(full).shrink(13.0);
        let mid = inner.top() + 12.0;
        let name = format!("{} {}", self.ids.len(), tr("objects", "objets"));
        let lines = soft_wrap(painter, &name, &sans(14.0, 550), inner.width());
        let badge = kit::Badge { text: tr("selection", "sélection").into(), ground: p.bg_active, ink: p.text_dim, dot: p.accent };
        kit::Head { badge: Some((pos2(inner.left(), mid), badge)), name: (pos2(inner.left(), mid + 12.0 + 9.0 + 10.0), lines, 14.0, p.text, 20.0) }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, f: &FlowResponse, instance: &str, project: &str, full: Rect) -> Option<Ask> {
        let mut asked = None;
        let now = ui.input(|i| i.time);
        if let Some(got) = self.asking.as_mut().and_then(|t| t.ready()) {
            match std::mem::replace(got, Err(String::new())) {
                Ok(plan) => {
                    self.zone_note = (!plan.note.is_empty()).then(|| (plan.note.clone(), Tone::Plain));
                    self.plan = Some(plan);
                }
                Err(e) => {
                    self.plan = None;
                    self.zone_note = Some((e, Tone::Failed));
                }
            }
            self.asking = None;
        }
        if let Some(got) = self.moving.as_mut().and_then(|t| t.ready()) {
            // Whatever moved has moved even when the call failed halfway: the
            // flow is read again either way.
            asked = Some(Ask::Moved(match std::mem::replace(got, Err(String::new())) {
                Ok(r) => Some(r),
                Err(e) => {
                    self.zone_note = Some((e, Tone::Failed));
                    None
                }
            }));
            self.moving = None;
        }
        if self.armed.is_some_and(|(_, at)| now - at > ARM_S) {
            self.armed = None;
            self.build_note = None;
        }
        if self.armed.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }

        let panel = inspector::rect(full);
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.scope_id().with("multi-panel"), Sense::click_and_drag());
        let inner = panel.shrink(13.0);
        let (x, w) = (inner.left(), inner.width());
        let head = self.head(&painter, p, full);
        let name_h = 20.0 * head.name.1.len() as f32;
        if !self.hide_head {
            head.paint(&painter);
        }
        if inspector::close_button(ui, &painter, p, pos2(inner.right() - 24.0, inner.top())) {
            asked = Some(Ask::Close);
        }
        let writable = server.client(instance).map(|c| (c.instance().writable(), c.instance().name.clone()));
        let (can, why) = match writable {
            Ok((false, name)) => (false, tr(format!("Instance {name} is read-only: its objects are changed from the design node."), format!("L'instance {name} est en lecture seule : ses objets se modifient depuis le nœud de design."))),
            _ => (true, String::new()),
        };

        // `.insp-multi`: what follows the name scrolls, under it.
        let top = inner.top() + 24.0 + 9.0 + name_h + 12.0 + 9.0;
        let body = Rect::from_min_max(pos2(panel.left(), top), pos2(panel.right(), inner.bottom()));
        let painter = painter.with_clip_rect(body);
        if ui.rect_contains_pointer(body) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let mut y = top - self.scroll;
        let list = self.nodes(f);
        let zone_name = |id: &str| if id.is_empty() { tr("Default zone", "Zone par défaut").to_string() } else { f.zones.iter().find(|z| z.id == id).map_or(id.to_string(), |z| if z.name.is_empty() { id.to_string() } else { z.name.clone() }) };
        let font = sans(12.0, 400);
        let format = |c: Color32| TextFormat { font_id: font.clone(), color: c, line_height: Some(LINE), extra_letter_spacing: kit::TRACK, ..Default::default() };

        // `#multi-summary`: the kinds, the most first, how many zones the set
        // spans, and what is of another project.
        let mut kinds: Vec<(&str, usize)> = vec![];
        for n in &list {
            match kinds.iter_mut().find(|(k, _)| *k == n.kind) {
                Some((_, c)) => *c += 1,
                None => kinds.push((&n.kind, 1)),
            }
        }
        kinds.sort_by(|a, b| b.1.cmp(&a.1));
        let mut bits: Vec<(String, Color32)> = vec![];
        let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{n} {}{}", k.replace('_', " "), if *n > 1 { "s" } else { "" })).collect();
        if !kinds.is_empty() {
            bits.push((kinds.join(" · "), p.text_dim));
        }
        if !f.zones.is_empty() {
            let mut spanned: Vec<&str> = list.iter().map(|n| n.zone.as_str()).collect();
            spanned.sort();
            spanned.dedup();
            bits.push((format!("{} zone{}", spanned.len(), if spanned.len() > 1 { "s" } else { "" }), p.text_dim));
        }
        let foreign = list.iter().filter(|n| !n.foreign.is_empty()).count();
        if foreign > 0 {
            bits.push((tr(format!("{foreign} from another project"), format!("{foreign} d'un autre projet")), p.warn));
        }
        let mut job = LayoutJob::default();
        for (k, (t, c)) in bits.iter().enumerate() {
            if k > 0 {
                job.append(" · ", 0.0, format(p.text_dim));
            }
            job.append(t, 0.0, format(*c));
        }
        job.wrap.max_width = w;
        let g = painter.layout_job(job);
        let h = g.size().y.max(LINE);
        painter.galley(pos2(x, y), g, p.text_dim);
        y += h;

        // `.zone-box`: where to move the set, and the plan of the move.
        y += 14.0;
        section(&painter, p, x, w, y, "Zone");
        y += 1.0 + 13.0 + LINE + 7.0;
        let mut options = vec![(String::new(), tr("Pick a zone…", "Choisir une zone…").to_string())];
        options.extend(f.zones.iter().map(|z| (z.id.clone(), if z.name.is_empty() { z.id.clone() } else { z.name.clone() })));
        let label = if self.target == "__new__" { tr("New zone…", "Nouvelle zone…").to_string() } else { options.iter().find(|o| o.0 == self.target).map_or(options[0].1.clone(), |o| o.1.clone()) };
        let select = Rect::from_min_size(pos2(x, y.round()), vec2(w, 27.0));
        // « Pick a zone… » is the select's word, not a zone to pick.
        if let Some(v) = inspector::zone_select(ui, &painter, p, select, "multi-zone", &label, &mut self.menu, &options[1..], &self.target, can && self.moving.is_none(), f) {
            let (target, naming) = match v {
                inspector::Picked::Zone(id) => (id, String::new()),
                inspector::Picked::New(name) => ("__new__".to_string(), name),
            };
            self.target = target;
            self.naming = naming;
            self.plan = None;
            self.zone_note = None;
            self.ask_plan(server, ui.ctx(), instance, project);
        }
        y += 27.0;
        if self.target == "__new__" {
            y += 7.0;
            let id = ui.make_persistent_id("multi-zone-new");
            let r = Rect::from_min_size(pos2(x, y.round()), vec2(w, 29.0));
            let resp = kit::input(ui, &painter, p, r, id, &mut self.naming, tr("Name of the new zone, then Enter", "Nom de la nouvelle zone, puis Entrée"), sans(13.0, 400), vec2(10.0, 0.0), can, None);
            if self.naming.is_empty() && !resp.has_focus() && self.plan.is_none() && self.asking.is_none() {
                resp.request_focus();
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.ask_plan(server, ui.ctx(), instance, project);
            }
            y += 29.0;
        }
        // `renderPlan`: grouped by the zone each object leaves — "5 depuis
        // Ingestion" is what is checked, and forty names are not — what is
        // there already, and every object left behind, and why.
        if let Some(plan) = &self.plan {
            y += 8.0;
            let mut rows: Vec<Vec<(String, Color32, bool)>> = vec![];
            if !plan.moving.is_empty() {
                let mut from: Vec<(&str, usize)> = vec![];
                for m in &plan.moving {
                    match from.iter_mut().find(|(z, _)| *z == m.from_name) {
                        Some((_, c)) => *c += 1,
                        None => from.push((&m.from_name, 1)),
                    }
                }
                let origins: Vec<String> = from.iter().map(|(z, n)| tr(format!("{n} from {z}"), format!("{n} depuis {z}"))).collect();
                rows.push(vec![
                    (plan.moving.len().to_string(), p.text, true),
                    (tr(format!(" go to {}{} — {}", plan.zone_name, if plan.create { " (created)" } else { "" }, origins.join(", ")), format!(" vont dans {}{} — {}", plan.zone_name, if plan.create { " (créée)" } else { "" }, origins.join(", "))), p.text_dim, false),
                ]);
            }
            if !plan.already.is_empty() {
                rows.push(vec![(tr(format!("{} are already there", plan.already.len()), format!("{} y sont déjà", plan.already.len())), p.text_faint, false)]);
            }
            for r in &plan.refused {
                rows.push(vec![(r.reason.clone(), p.warn, false)]);
            }
            for (k, row) in rows.iter().enumerate() {
                let mut job = LayoutJob::default();
                for (t, c, bold) in row {
                    job.append(&kit::unbreakable(t), 0.0, TextFormat { font_id: sans(12.0, if *bold { 550 } else { 400 }), ..format(*c) });
                }
                job.wrap.max_width = w;
                let g = painter.layout_job(job);
                let h = g.size().y.max(LINE);
                painter.galley(pos2(x, y), g, p.text_dim);
                y += h + if k + 1 < rows.len() { 3.0 } else { 0.0 };
            }
            // `#multi-zone-go`.
            y += 8.0;
            let n = plan.moving.len();
            let word = if n > 1 { tr(format!("Move the {n} objects"), format!("Déplacer les {n} objets")) } else if n == 1 { tr("Move the object", "Déplacer l'objet").into() } else { tr("Nothing to move", "Rien à déplacer").into() };
            let on = n > 0 && self.moving.is_none();
            let r = Rect::from_min_size(pos2(x, y.round()), vec2(w, 26.0));
            if inspector::button(ui, &painter, p, r, &word, if on { ButtonLook::Primary } else { ButtonLook::PrimaryOff }, 12.0).clicked() && on {
                self.go(server, ui.ctx(), instance, project);
            }
            y += 26.0;
        }
        if let Some(n) = &self.zone_note {
            y += 6.0;
            y += super::zone::note(&painter, p, x, y, w, Some(n));
        }

        // `#multi-build`: three builds, each armed first.
        let buildable = list.iter().filter(|n| n.foreign.is_empty() && n.kind != "streaming_endpoint").count();
        y += 14.0;
        section(&painter, p, x, w, y, tr("Build", "Construire"));
        y += 1.0 + 13.0 + LINE + 12.0;
        let labels = BUILDS.map(|b| tr(b.0[0], b.0[1]));
        if let Some(i) = inspector::build_row(ui, &painter, p, x, w, y.round(), labels, self.armed.map(|a| a.0), can && buildable > 0) {
            asked = self.press(i, f, now).or(asked);
        }
        y += 26.0;
        let said = if can { self.build_note.clone() } else { Some((why, Tone::Plain)) };
        if said.as_ref().is_some_and(|(t, _)| !t.is_empty()) {
            y += 6.0;
            y += super::zone::note(&painter, p, x, y, w, said.as_ref());
        }

        // `#multi-compose-box` and `#multi-storage-box`: only where there is a
        // dataset of this project to read or to re-point.
        let datasets = list.iter().filter(|n| n.foreign.is_empty() && n.kind == "dataset").count();
        if datasets > 0 {
            y += 14.0;
            section(&painter, p, x, w, y, tr("Create", "Créer"));
            y += 1.0 + 13.0 + LINE + 6.0 + 6.0 + 8.0;
            let word = if datasets > 1 { tr(format!("New script on these {datasets} datasets…"), format!("Nouveau script sur ces {datasets} datasets…")) } else { tr("New script on this dataset…", "Nouveau script sur ce dataset…").into() };
            if quiet_button(ui, &painter, p, Rect::from_min_size(pos2(x, y.round()), vec2(w, 26.0)), "multi-compose", &word, can) {
                asked = Some(Ask::Compose);
            }
            y += 26.0;
            y += 14.0;
            section(&painter, p, x, w, y, "Stockage");
            y += 1.0 + 13.0 + LINE + 6.0 + 6.0;
            let word = if datasets > 1 { tr(format!("Change the storage of the {datasets} datasets…"), format!("Changer le stockage des {datasets} datasets…")) } else { tr("Change the dataset's storage…", "Changer le stockage du dataset…").into() };
            let r = Rect::from_min_size(pos2(x, y.round()), vec2(w, 29.0));
            if inspector::button(ui, &painter, p, r, &word, if can { ButtonLook::Bordered } else { ButtonLook::Disabled }, 12.0).clicked() && can {
                asked = Some(Ask::Storage);
            }
            y += 29.0;
        }

        // `#multi-delete`: the removal panel on what is of this project.
        let local: Vec<String> = list.iter().filter(|n| n.foreign.is_empty()).map(|n| n.id.clone()).collect();
        y += 14.0;
        painter.hline(x..=x + w, y.round() + 0.5, Stroke::new(1.0, p.border));
        y += 1.0 + 13.0;
        let word = if local.len() > 1 { tr(format!("Delete the {} objects…", local.len()), format!("Supprimer les {} objets…", local.len())) } else { tr("Delete the object…", "Supprimer l'objet…").into() };
        let on = can && !local.is_empty();
        let r = Rect::from_min_size(pos2(x, y.round()), vec2(w, 29.0));
        if inspector::button(ui, &painter, p, r, &word, if on { ButtonLook::Danger } else { ButtonLook::Disabled }, 13.0).clicked() && on {
            asked = Some(Ask::Delete(local));
        }
        y += 29.0;

        // The list after the actions: forty objects would push them under
        // the fold otherwise.
        y += 14.0;
        section(&painter, p, x, w, y, tr("Objects", "Objets"));
        y += 1.0 + 13.0 + LINE + 6.0 + 6.0;
        let name_font = mono(11.5, 400);
        let pitch = 11.5 * 1.32;
        for n in &list {
            // `.multi-item`: the dot, the name, its zone, and × on hover.
            let zone = if n.foreign.is_empty() { zone_name(&n.zone) } else { n.foreign.clone() };
            let room = w - 4.0 - 2.0;
            let zone_font = sans(11.0, 400);
            let zone_w = painter.layout_no_wrap(zone.clone(), zone_font.clone(), p.text_faint).size().x.min(room * 0.45);
            let name_room = room - 6.0 - 7.0 - 7.0 - zone_w - 7.0 - 20.0;
            let lines = soft_wrap(&painter, &n.name, &name_font, name_room);
            let row_h = (pitch * lines.len() as f32).max(20.0) + 4.0;
            let item = Rect::from_min_size(pos2(x, y.round()), vec2(w, row_h));
            let id = ui.scope_id().with(("multi-item", &n.id));
            let seen = item.intersect(body);
            let hovered = seen.is_positive() && ui.rect_contains_pointer(seen);
            if hovered {
                painter.rect_filled(item, kit::RADIUS_SM, p.bg_hover);
            }
            let mid = item.center().y;
            painter.circle_filled(pos2(x + 4.0 + 3.0, mid), 3.0, p.kind(&n.kind));
            let nx = x + 4.0 + 6.0 + 7.0;
            let name_r = Rect::from_min_size(pos2(nx, item.top() + 2.0), vec2(name_room, row_h - 4.0));
            let drop = Rect::from_center_size(pos2(item.right() - 2.0 - 10.0, mid), vec2(20.0, 20.0));
            let (name_resp, drop_resp) = if seen.is_positive() {
                (ui.interact(name_r.intersect(body), id.with("name"), Sense::click()), Some(ui.interact(drop.intersect(body), id.with("drop"), Sense::click())))
            } else {
                (ui.interact(Rect::NOTHING, id.with("name"), Sense::hover()), None)
            };
            let ink = if name_resp.hovered() { kit::accent_hover(p) } else { p.text };
            let top_line = mid - pitch * (lines.len() as f32 - 1.0) / 2.0;
            for (k, l) in lines.iter().enumerate() {
                painter.text(pos2(nx, top_line + pitch * k as f32), Align2::LEFT_CENTER, l, name_font.clone(), ink);
            }
            let zone_t = super::canvas::truncate(&zone, zone_w + 0.5, |t| painter.layout_no_wrap(t.into(), zone_font.clone(), p.text_faint).size().x);
            painter.text(pos2(drop.left() - 7.0, mid), Align2::RIGHT_CENTER, zone_t, zone_font, p.text_faint);
            if name_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if name_resp.clicked() {
                asked = Some(Ask::Focus(n.id.clone()));
            }
            if let Some(d) = drop_resp {
                let fade = kit::fade(ui, id.with("drop-fade"), hovered);
                if d.hovered() {
                    painter.rect_filled(drop, kit::RADIUS_SM, p.bg_hover);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let c = if d.hovered() { p.text } else { p.text_dim }.gamma_multiply(fade);
                let k = drop.center();
                let st = Stroke::new(1.4 * 10.0 / 12.0, c);
                painter.line_segment([k + vec2(-2.5, -2.5), k + vec2(2.5, 2.5)], st);
                painter.line_segment([k + vec2(2.5, -2.5), k + vec2(-2.5, 2.5)], st);
                if d.clicked() {
                    asked = Some(Ask::Change(self.ids.iter().filter(|i| **i != n.id).cloned().collect()));
                }
            }
            y += row_h + 1.0;
        }
        // `.multi-list`'s margin, the column's gap and `.ds-hint`'s margin.
        y += -1.0 + 6.0 + 6.0 + 6.0;
        let g = super::sample::wrapped(&painter, tr("Shift+click adds or removes · Shift+drag frames · Esc clears the selection.", "Maj+clic ajoute ou retire · Maj+glisser encadre · Échap vide la sélection.").into(), font.clone(), p.text_faint, w, LINE);
        let h = g.size().y;
        painter.galley(pos2(x, y), g, p.text_faint);
        y += h;
        // Scrolled no further than what there is.
        let content = y + self.scroll - top;
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
        asked
    }
}

/// `.build`'s border-top at `y`, on the pixel as the page paints it, and its
/// label under it.
fn section(painter: &egui::Painter, p: &Palette, x: f32, w: f32, y: f32, label: &str) {
    painter.hline(x..=x + w, y.round() + 0.5, Stroke::new(1.0, p.border));
    painter.text(pos2(x, y + 1.0 + 13.0 + LINE / 2.0), Align2::LEFT_CENTER, label, sans(12.0, 400), p.text_faint);
}

/// `.btn.multi-go`: no border, its word at the start, its hover in over --dur.
fn quiet_button(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, r: Rect, salt: &str, word: &str, on: bool) -> bool {
    let id = ui.scope_id().with(salt);
    let resp = ui.interact(r, id, Sense::click());
    let hover = kit::fade(ui, id, on && resp.hovered());
    painter.rect_filled(r, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
    let ink = if on { kit::mix(p.text_dim, p.text, hover) } else { p.text_dim.gamma_multiply(0.45) };
    painter.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, word, sans(12.0, 450), ink);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(if on { egui::CursorIcon::PointingHand } else { egui::CursorIcon::NotAllowed });
    }
    resp.clicked() && on
}

/// `inMarquee`: every card the box touches — touching rather than holding,
/// a long card half inside was aimed at. Proxies are left out: a box drawn
/// round a zone's cards is about what lives there.
pub fn boxed(f: &FlowResponse, (a, b): ((f64, f64), (f64, f64))) -> Vec<String> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    f.nodes.iter().filter(|n| n.x <= x1 && n.x + n.w >= x0 && n.y <= y1 && n.y + n.h >= y0).map(|n| n.id.clone()).collect()
}

/// `_drawMarquee`: the box being drawn, the accent faint inside a dashed
/// hairline — the vocabulary of a selected card.
pub fn paint_marquee(painter: &egui::Painter, p: &Palette, view: View, (a, b): ((f64, f64), (f64, f64))) {
    let r = Rect::from_two_pos(view.to_screen(a.0, a.1), view.to_screen(b.0, b.1));
    painter.rect_filled(r, 0.0, p.accent.gamma_multiply(0.08));
    let pts = vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0, p.accent), 4.0, 3.0));
}
