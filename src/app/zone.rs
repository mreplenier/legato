//! Flow zones in the inspector, as zone.js has them — one, or several
//! selected together on the map: what they hold, the name (of one) and the
//! colour, the way to select their objects, and their deletion. It saves on
//! demand — half a name is not a name, and a zone renamed on every keystroke
//! would relayout the flow on every keystroke — and deleting arms before it
//! goes, with the consequence written out: the objects are not deleted, they
//! go back to the default zone.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use crate::layout::ZoneBox;

use super::Task;
use super::canvas::hex;
use super::form::{self, LINE};
use super::inspector::{self, ButtonLook, soft_wrap};
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::ui::Server;
use crate::ui::flow::{FlowNode, FlowResponse};
use crate::ui::remove::ZoneEditResult;

/// `ARM_TIMEOUT`.
const ARM_S: f64 = 6.0;

type Edit = Task<Result<ZoneEditResult, String>>;

pub(crate) struct ZonePanel {
    /// The zones selected, in the order they were; "" for the box of the
    /// objects DSS lists in no zone.
    pub ids: Vec<String>,
    /// Which opening of the seat this is: another zone is a crossfade.
    pub serial: u32,
    /// The zones as the flow last had them: name and colour.
    zones: Vec<(String, String)>,
    /// What is typed and picked.
    field: String,
    chosen: String,
    /// The swatches offered: the palette, and the zone's own colour first
    /// when it is not in it — refreshed where zone.js calls `render`.
    offered: Vec<String>,
    picking: bool,
    saving: Option<Edit>,
    deleting: Option<Edit>,
    armed_at: Option<f64>,
    note: Option<(String, inspector::Tone)>,
    del_note: Option<(String, inspector::Tone)>,
    /// The badge and the name are travelling from or to another panel.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
    /// Saved: the name to say when something changed; the flow is read again.
    Saved(Option<String>),
    /// Deleted, under this name — or not, and why.
    Deleted(Result<Vec<String>, String>),
    /// Their objects, as a selection of cards.
    Select(Vec<String>),
    /// Another set of zones: one left out by its ×.
    Change(Vec<String>),
}

/// A zone's name as the panel says it.
fn zone_name(z: &ZoneBox) -> String {
    if !z.name.is_empty() {
        z.name.clone()
    } else if z.id.is_empty() {
        tr("Default zone", "Zone par défaut").into()
    } else {
        z.id.clone()
    }
}

/// `zoneMembers`: what the zone holds of this project. The zone is "" for
/// the objects DSS lists in no zone and "default" for an instance that
/// lists it: both are the same box.
pub fn members<'a>(f: &'a FlowResponse, id: &str) -> impl Iterator<Item = &'a FlowNode> {
    let id = id.to_string();
    f.nodes.iter().filter(move |n| n.foreign.is_empty() && (n.zone == id || (id == "default" && n.zone.is_empty())))
}

impl ZonePanel {
    /// `openZonePanel`: the zones of `ids` the flow has, or nothing.
    pub fn open(f: &FlowResponse, ids: &[String], serial: u32) -> Option<ZonePanel> {
        let found: Vec<&ZoneBox> = ids.iter().filter_map(|id| f.zones.iter().find(|z| &z.id == id)).collect();
        if found.is_empty() {
            return None;
        }
        // Several zones start with the colour they share, if they share one.
        let shared = found.iter().all(|z| z.color.eq_ignore_ascii_case(&found[0].color));
        let mut panel = ZonePanel {
            ids: found.iter().map(|z| z.id.clone()).collect(),
            serial,
            field: if found.len() == 1 { zone_name(found[0]) } else { String::new() },
            chosen: if shared { found[0].color.clone() } else { String::new() },
            zones: found.iter().map(|z| (zone_name(z), z.color.clone())).collect(),
            offered: vec![],
            picking: false,
            saving: None,
            deleting: None,
            armed_at: None,
            note: None,
            del_note: None,
            hide_head: false,
        };
        panel.offer(f);
        Some(panel)
    }

    /// One zone's name, or how many.
    pub fn name(&self) -> String {
        match self.zones.as_slice() {
            [(name, _)] => name.clone(),
            many => format!("{} zones", many.len()),
        }
    }

    fn one(&self) -> bool {
        self.ids.len() == 1
    }

    /// `editableIds`: the zones an edit reaches — the box of the objects in
    /// no zone has nothing to rename, recolour or delete.
    fn editable(&self) -> Vec<String> {
        self.ids.iter().filter(|id| !id.is_empty()).cloned().collect()
    }

    /// `render`'s swatches.
    fn offer(&mut self, f: &FlowResponse) {
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        self.offered = f.zone_palette.iter().map(|c| c.to_string()).collect();
        if !self.chosen.is_empty() && !self.offered.iter().any(|c| same(c, &self.chosen)) {
            self.offered.insert(0, self.chosen.clone());
        }
    }

    /// The badge, the zone's colour on its dot, and the name.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let inner = inspector::rect(full).shrink(13.0);
        let mid = inner.top() + 12.0;
        let lines = soft_wrap(painter, &self.name(), &sans(14.0, 550), inner.width());
        let dot = if self.one() { hex(&self.zones[0].1) } else { None };
        let badge = kit::Badge { text: if self.one() { "zone" } else { "zones" }.into(), ground: p.bg_active, ink: p.text_dim, dot: dot.unwrap_or(p.accent) };
        kit::Head { badge: Some((pos2(inner.left(), mid), badge)), name: (pos2(inner.left(), mid + 12.0 + 9.0 + 10.0), lines, 14.0, p.text, 20.0) }
    }

    fn dirty(&self) -> bool {
        let recoloured = |c: &str| !self.chosen.is_empty() && !self.chosen.eq_ignore_ascii_case(c);
        match self.zones.as_slice() {
            _ if self.editable().is_empty() => false,
            [(name, color)] => self.field.trim() != name || recoloured(color),
            many => many.iter().zip(&self.ids).any(|((_, c), id)| !id.is_empty() && recoloured(c)),
        }
    }

    /// `save`: the name and the colour, on a fresh read of the zone.
    fn save(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if !self.dirty() || self.saving.is_some() {
            return;
        }
        let name = if self.one() { self.field.trim().to_string() } else { String::new() };
        if self.one() && name.is_empty() {
            self.note = Some((tr("A zone needs a name.", "Une zone a besoin d'un nom.").into(), inspector::Tone::Failed));
            return;
        }
        self.note = Some((tr("Saving…", "Enregistrement…").into(), inspector::Tone::Running));
        let (s, i, p, ids, color) = (server.clone(), instance.to_string(), project.to_string(), self.editable(), self.chosen.clone());
        self.saving = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.edit_zones(&client, &p, &ids, &name, &color).await.map_err(|(_, e)| e.said())
        }));
    }

    /// `remove`: the first press arms, the second deletes.
    fn remove(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, held: usize, now: f64) {
        let ids = self.editable();
        if self.armed_at.is_none() {
            self.armed_at = Some(now);
            let s = if held > 1 { "s" } else { "" };
            let n = ids.len();
            let (what_en, what_fr) = if n > 1 { (format!("The {n} zones go"), format!("Les {n} zones disparaissent")) } else { ("The zone goes".into(), "La zone disparaît".into()) };
            self.del_note = Some((
                if held > 0 {
                    tr(format!("{what_en}; their {held} object{s} join the default zone, without being deleted."), format!("{what_fr} ; leurs {held} objet{s} rejoignent la zone par défaut, sans être supprimé{s}."))
                } else if n > 1 {
                    tr(format!("{what_en}: they are empty, nothing else changes."), format!("{what_fr} : elles sont vides, rien d'autre ne change."))
                } else {
                    tr(format!("{what_en}: it is empty, nothing else changes."), format!("{what_fr} : elle est vide, rien d'autre ne change."))
                },
                inspector::Tone::Failed,
            ));
            return;
        }
        self.armed_at = None;
        self.del_note = Some((tr("Deleting…", "Suppression…").into(), inspector::Tone::Running));
        let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
        self.deleting = Some(Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.delete_zones(&client, &p, &ids).await.map_err(|(_, e)| e.said())
        }));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, f: &FlowResponse, instance: &str, project: &str, full: Rect) -> Option<Ask> {
        let mut asked = None;
        // The zones as the flow has them now: a reload after a save renames
        // them here too, and zones gone from the flow leave the panel.
        let found: Vec<&ZoneBox> = self.ids.iter().filter_map(|id| f.zones.iter().find(|z| &z.id == id)).collect();
        if found.is_empty() {
            return Some(Ask::Close);
        }
        self.ids = found.iter().map(|z| z.id.clone()).collect();
        self.zones = found.iter().map(|z| (zone_name(z), z.color.clone())).collect();
        if let Some(got) = self.saving.as_mut().and_then(|t| t.ready()) {
            match std::mem::replace(got, Err(String::new())) {
                Ok(r) => {
                    self.note = None;
                    asked = Some(Ask::Saved(r.changed.then_some(r.name)));
                }
                Err(e) => self.note = Some((e, inspector::Tone::Failed)),
            }
            self.saving = None;
        }
        if let Some(got) = self.deleting.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.deleting = None;
            let names = self.zones.iter().zip(&self.ids).filter(|(_, id)| !id.is_empty()).map(|((n, _), _)| n.clone()).collect();
            return Some(Ask::Deleted(got.map(|_| names)));
        }
        let now = ui.input(|i| i.time);
        if self.armed_at.is_some_and(|at| now - at > ARM_S) {
            self.armed_at = None;
            self.del_note = None;
        }
        if self.armed_at.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }

        let panel = inspector::rect(full);
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.scope_id().with("zone-panel"), Sense::click_and_drag());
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
            Ok((false, name)) => (false, tr(format!("Instance {name} is read-only: its zones are changed from the design node."), format!("L'instance {name} est en lecture seule : ses zones se modifient depuis le nœud de design."))),
            _ => (true, String::new()),
        };
        let editable = self.editable();
        let reachable = can && !editable.is_empty();
        let one = self.one();

        // `.inspector-name`'s margin, then `.insp-multi`'s.
        let mut y = inner.top() + 24.0 + 9.0 + name_h + 12.0 + 9.0;

        // `#zn-summary`: what the zone holds, by kind, the most first.
        let held: Vec<&FlowNode> = self.ids.iter().flat_map(|id| members(f, id)).collect();
        let mut kinds: Vec<(&str, usize)> = vec![];
        for n in &held {
            match kinds.iter_mut().find(|(k, _)| *k == n.kind) {
                Some((_, c)) => *c += 1,
                None => kinds.push((&n.kind, 1)),
            }
        }
        kinds.sort_by(|a, b| b.1.cmp(&a.1));
        let parts: Vec<String> = kinds.iter().map(|(k, n)| format!("{n} {}{}", k.replace('_', " "), if *n > 1 { "s" } else { "" })).collect();
        let mut summary = if held.is_empty() { tr("No object.", "Aucun objet.").to_string() } else { parts.join(" · ") };
        if one && editable.is_empty() {
            summary += tr(" — the zone of objects put nowhere: it is neither renamed nor deleted.", " — la zone des objets rangés nulle part : elle ne se renomme ni ne se supprime.");
        } else if !one && editable.len() < self.ids.len() {
            summary += tr(" — including the default zone, which nothing here changes.", " — dont la zone par défaut, que rien ici ne modifie.");
        }
        let g = super::sample::wrapped(&painter, summary, sans(12.0, 400), p.text_dim, w, LINE);
        let h = g.size().y;
        painter.galley(pos2(x, y), g, p.text_dim);
        y += h;

        // `#zn-list`: several zones, each with what it holds and its ×.
        if !one {
            y += 8.0;
            let font = mono(11.5, 400);
            for (k, (name, color)) in self.zones.iter().enumerate() {
                let item = Rect::from_min_size(pos2(x, y), vec2(w, 24.0));
                let id = ui.scope_id().with(("zn-item", k));
                let hovered = ui.rect_contains_pointer(item);
                if hovered {
                    painter.rect_filled(item, kit::RADIUS_SM, p.bg_hover);
                }
                let mid = item.center().y;
                painter.circle_filled(pos2(x + 4.0 + 3.0, mid), 3.0, hex(color).unwrap_or(p.text_faint));
                let n = members(f, &self.ids[k]).count();
                let count = tr(format!("{n} object{}", if n > 1 { "s" } else { "" }), format!("{n} objet{}", if n > 1 { "s" } else { "" }));
                let drop = Rect::from_center_size(pos2(item.right() - 2.0 - 10.0, mid), vec2(20.0, 20.0));
                let cw = painter.layout_no_wrap(count.clone(), sans(11.0, 400), p.text_faint).size().x;
                painter.text(pos2(drop.left() - 7.0, mid), Align2::RIGHT_CENTER, count, sans(11.0, 400), p.text_faint);
                let room = drop.left() - 7.0 - cw - 7.0 - (x + 17.0);
                let shown = super::canvas::truncate(name, room, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
                painter.text(pos2(x + 17.0, mid), Align2::LEFT_CENTER, shown, font.clone(), p.text);
                let d = ui.interact(drop, id, Sense::click());
                let fade = kit::fade(ui, id.with("fade"), hovered);
                if d.hovered() {
                    painter.rect_filled(drop, kit::RADIUS_SM, p.bg_hover);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let c = if d.hovered() { p.text } else { p.text_dim }.gamma_multiply(fade);
                let st = Stroke::new(1.4 * 10.0 / 12.0, c);
                let k2 = drop.center();
                painter.line_segment([k2 + vec2(-2.5, -2.5), k2 + vec2(2.5, 2.5)], st);
                painter.line_segment([k2 + vec2(2.5, -2.5), k2 + vec2(-2.5, 2.5)], st);
                if d.clicked() {
                    asked = Some(Ask::Change(self.ids.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, id)| id.clone()).collect()));
                }
                y += 24.0 + 1.0;
            }
            // `.multi-list`'s margin below.
            y += -1.0 + 6.0;
        }

        // `.zone-box`: the name, the colours, Save.
        y += 14.0;
        painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
        y += 1.0 + 13.0;
        // `#zn-name-field`: the name is one zone's.
        let mut enter = false;
        if one {
            form::label(&painter, p, x, y, tr("Name", "Nom"));
            y += LINE + 5.0;
            let id = ui.make_persistent_id("zn-name");
            let resp = kit::input(ui, &painter, p, Rect::from_min_size(pos2(x, y), vec2(w, 29.0)), id, &mut self.field, "", sans(13.0, 400), vec2(10.0, 0.0), reachable, None);
            enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            y += 29.0;
        }
        // `.zone-box`'s gap, after the name field even hidden (`.field`'s
        // display wins over `hidden` there).
        y += 11.0;
        form::label(&painter, p, x, y, tr("Colour", "Couleur"));
        y += LINE + 5.0;
        // `.zn-colors`: 22 px swatches 6 apart, wrapping, the free choice last.
        let mut sx = x;
        let mut picked = None;
        let mut custom = Rect::NOTHING;
        for k in 0..=self.offered.len() {
            if sx + 22.0 > x + w + 0.5 {
                sx = x;
                y += 22.0 + 6.0;
            }
            let r = Rect::from_min_size(pos2(sx, y), vec2(22.0, 22.0));
            sx += 22.0 + 6.0;
            let resp = ui.interact(r, ui.scope_id().with(("zn-swatch", k)), Sense::click());
            let fade = if reachable { 1.0 } else { 0.45 };
            match self.offered.get(k) {
                Some(c) => {
                    painter.circle_filled(r.center(), 9.0, hex(c).unwrap_or(p.text_faint).gamma_multiply(fade));
                    if c.eq_ignore_ascii_case(&self.chosen) {
                        painter.circle_stroke(r.center(), 10.0, Stroke::new(1.8, p.text.gamma_multiply(fade)));
                    }
                    if resp.clicked() && reachable {
                        picked = Some(c.clone());
                    }
                }
                None => {
                    conic(&painter, r.center(), 9.0, &[p.danger, p.warn, p.ok, p.node_dataset, p.node_folder, p.danger], fade);
                    custom = r;
                    if resp.clicked() && reachable {
                        self.picking = !self.picking;
                    }
                }
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(if reachable { egui::CursorIcon::PointingHand } else { egui::CursorIcon::NotAllowed });
            }
        }
        if let Some(c) = picked {
            self.chosen = c;
            self.picking = false;
            self.offer(f);
        }
        // « Other colour »: the page's colour input, as a picker under it.
        if self.picking {
            let mut c = hex(if self.chosen.is_empty() { "#8a8f98" } else { &self.chosen }).unwrap_or(p.text_faint);
            let area = egui::Area::new(ui.scope_id().with("zn-picker")).fixed_pos(pos2(custom.left(), custom.bottom() + 4.0)).order(egui::Order::Foreground);
            let shown = area.show(ui.ctx(), |ui| {
                egui::Frame::new().fill(p.bg_elevated).stroke(Stroke::new(1.0, p.border_strong)).corner_radius(kit::RADIUS).inner_margin(8.0).show(ui, |ui| {
                    if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
                        self.chosen = format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
                    }
                });
            });
            if shown.response.clicked_elsewhere() && !ui.rect_contains_pointer(custom) {
                self.picking = false;
            }
        }
        y += 22.0 + 8.0;
        let save = Rect::from_min_size(pos2(x, y), vec2(w, 26.0));
        let look = if can && self.dirty() && self.saving.is_none() { ButtonLook::Primary } else { ButtonLook::PrimaryOff };
        let n = editable.len();
        let word = if one { tr("Save", "Enregistrer").to_string() } else { tr(format!("Apply the colour to the {n} zones"), format!("Appliquer la couleur aux {n} zones")) };
        let clicked = inspector::button(ui, &painter, p, save, &word, look, 12.0).clicked() && look == ButtonLook::Primary;
        if clicked || (enter && reachable) {
            self.save(server, ui.ctx(), instance, project);
        }
        y += 26.0;
        let said = if can { self.note.clone() } else { Some((why, inspector::Tone::Plain)) };
        y += note(&painter, p, x, y, w, said.as_ref());

        // `Contenu`: its objects, as a selection.
        y += 14.0;
        painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
        y += 1.0 + 13.0;
        painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, tr("Content", "Contenu"), sans(12.0, 400), p.text_faint);
        y += LINE + 6.0 + 6.0 + 8.0;
        let n = held.len();
        let s = if n > 1 { "s" } else { "" };
        let (its, ses) = if one { ("its", "ses") } else { ("their", "leurs") };
        let label = if n > 0 { tr(format!("Select {its} {n} object{s}"), format!("Sélectionner {ses} {n} objet{s}")) } else { tr("No object to select", "Aucun objet à sélectionner").into() };
        // `.btn.multi-go`: no border, its word at the start, its hover in
        // over --dur.
        let select = Rect::from_min_size(pos2(x, y), vec2(w, 26.0));
        let id = ui.scope_id().with("zn-select");
        let resp = ui.interact(select, id, Sense::click());
        let hover = kit::fade(ui, id, n > 0 && resp.hovered());
        painter.rect_filled(select, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
        let ink = if n > 0 { kit::mix(p.text_dim, p.text, hover) } else { p.text_dim.gamma_multiply(0.45) };
        painter.text(pos2(select.left() + 10.0, select.center().y), Align2::LEFT_CENTER, label, sans(12.0, 450), ink);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if n > 0 { egui::CursorIcon::PointingHand } else { egui::CursorIcon::NotAllowed });
        }
        if resp.clicked() && n > 0 {
            asked = Some(Ask::Select(held.iter().map(|n| n.id.clone()).collect()));
        }
        y += 26.0;

        // The deletion, armed first.
        y += 14.0;
        painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
        y += 1.0 + 13.0;
        let del = Rect::from_min_size(pos2(x, y), vec2(w, 29.0));
        let default = self.ids.iter().any(|id| id == crate::model::DEFAULT_ZONE_ID);
        let open = reachable && !default && self.deleting.is_none();
        let n_del = editable.len();
        let word = if self.armed_at.is_some() {
            tr("Confirm the deletion", "Confirmer la suppression").to_string()
        } else if n_del > 1 {
            tr(format!("Delete the {n_del} zones…"), format!("Supprimer les {n_del} zones…"))
        } else {
            tr("Delete the zone…", "Supprimer la zone…").to_string()
        };
        let resp = inspector::button(ui, &painter, p, del, &word, if open { ButtonLook::Danger } else { ButtonLook::Disabled }, 13.0);
        if default {
            resp.clone().on_hover_text(tr("The default zone cannot be deleted: its objects would have nowhere to go.", "La zone par défaut ne se supprime pas : ses objets n'auraient nulle part où aller."));
        }
        if resp.clicked() && open {
            self.remove(server, ui.ctx(), instance, project, n, now);
        }
        if self.del_note.is_some() {
            note(&painter, p, x, y + 29.0 + 6.0, w, self.del_note.as_ref());
        }
        asked
    }
}

/// `.build-note` from `y`, wrapping; answers its height.
pub fn note(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, note: Option<&(String, inspector::Tone)>) -> f32 {
    let Some((text, tone)) = note.filter(|(t, _)| !t.is_empty()) else { return 0.0 };
    let color = match tone {
        inspector::Tone::Running => p.accent,
        inspector::Tone::Failed => p.danger,
        inspector::Tone::Plain => p.text_dim,
    };
    let g = super::sample::wrapped(painter, text.clone(), sans(12.0, 400), color, w, LINE);
    let h = g.size().y;
    painter.galley(pos2(x, y), g, color);
    h
}

/// `.zn-custom`'s `conic-gradient`: the colours around a disc from the top,
/// clockwise.
fn conic(painter: &egui::Painter, c: egui::Pos2, r: f32, stops: &[Color32], fade: f32) {
    let steps = 48;
    let mut mesh = egui::Mesh::default();
    let at = |t: f32| {
        let s = t * (stops.len() - 1) as f32;
        let k = (s as usize).min(stops.len() - 2);
        kit::mix(stops[k], stops[k + 1], s - k as f32).gamma_multiply(fade)
    };
    for i in 0..steps {
        let (a, b) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
        let point = |t: f32| {
            let angle = t * std::f32::consts::TAU;
            c + vec2(angle.sin(), -angle.cos()) * r
        };
        let color = at((a + b) / 2.0);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(c, color);
        mesh.colored_vertex(point(a), color);
        mesh.colored_vertex(point(b), color);
        mesh.add_triangle(base, base + 1, base + 2);
    }
    painter.add(mesh);
}
