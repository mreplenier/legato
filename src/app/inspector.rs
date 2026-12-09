//! The inspector: the floating panel on the right that says what the flow
//! knows of the selected object, as app.css's `.inspector` lays it out — the
//! kind's badge, the name, the fields, the columns, the zone, the builds and
//! the actions, these last three held to the bottom.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, pos2, vec2};

use super::canvas::truncate;
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::dss::build::BuildMode;
use crate::ui::details::DetailsResponse;
use crate::ui::flow::{ColumnsResponse, FlowNode, FlowResponse};

/// `.inspector`: 310 px, 10 px from the window's right and bottom edges, under
/// the top bar.
pub const WIDTH: f32 = 310.0;
const PAD: f32 = 13.0;
/// `line-height: 1.45` at `--fs-xs`.
const LINE: f32 = 12.0 * 1.45;

/// What the inspector reads besides the flow, when it has been read.
pub struct Extra<'a> {
    pub details: Option<&'a DetailsResponse>,
    pub columns: Option<&'a ColumnsResponse>,
    pub details_error: Option<&'a str>,
    /// Why nothing may be built here, as the server would refuse it.
    pub unbuildable: Option<&'a str>,
    /// "All upstream" pressed once, waiting for the confirmation.
    pub armed: bool,
    /// The note under the builds: what the last one did.
    pub note: Option<(&'a str, Tone)>,
    /// The badge and the name are travelling to another panel (motion.rs).
    pub hide_head: bool,
    /// The instance takes writes: a recipe's inputs may be changed.
    pub writable: bool,
    /// `colName`'s case, from the settings.
    pub case: &'a str,
}

/// `.build-note`'s classes.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Running,
    Failed,
    Plain,
}

/// What a click in the panel asks for.
pub enum Ask {
    Close,
    Build(BuildMode),
    /// The first press of "All upstream", which arms it.
    Arm,
    OpenInDss,
    Remove,
    Edit,
    /// "Settings and data": the dataset's panel.
    Settings,
    /// Into this zone, or a new one by that name.
    MoveZone { zone: String, new_zone: String },
    /// "Change" beside it: the zone panel.
    EditZone,
    /// The name typed in the heading's field (`inspRename`).
    Rename(String),
    /// `changeInputs`: datasets the recipe reads from now on, or no longer.
    Inputs { add: Vec<String>, remove: Vec<String> },
    /// An input's name clicked: the card brought to the middle.
    Focus(String),
    /// « Copy » beside the columns: their names, one a line, and how many.
    CopyColumns(String, usize),
}

/// A dataset's column names as the list shows them, one a line, and how
/// many; `None` while its schema is unknown.
pub fn column_list(index: &ColumnsResponse, n: &FlowNode, case: &str) -> Option<(String, usize)> {
    let cols = &index.datasets.iter().find(|d| d.name == n.name)?.columns;
    (!cols.is_empty()).then(|| (cols.iter().map(|c| super::sample::col_name(&c.name, case)).collect::<Vec<_>>().join("\n"), cols.len()))
}

pub fn rect(full: Rect) -> Rect {
    Rect::from_min_max(pos2(full.right() - 10.0 - WIDTH, full.top() + 57.0), pos2(full.right() - 10.0, full.bottom() - 10.0))
}

/// `.inspector-head` and `.inspector-name`: the badge, then the name, 14 px
/// 550, on as many lines as it takes.
pub fn head(painter: &egui::Painter, p: &Palette, n: &FlowNode, full: Rect) -> kit::Head {
    let inner = rect(full).shrink(PAD);
    let mid = inner.top() + 12.0;
    let lines = soft_wrap(painter, &n.name, &sans(14.0, 550), inner.width());
    let badge = kit::Badge { text: n.kind.replace('_', " "), ground: p.bg_active, ink: p.text_dim, dot: p.kind(&n.kind) };
    kit::Head { badge: Some((pos2(inner.left(), mid), badge)), name: (pos2(inner.left(), mid + 12.0 + 9.0 + 10.0), lines, 14.0, p.text, 20.0) }
}

/// `rename` is the heading's field when the object may be renamed here.
#[allow(clippy::too_many_arguments)]
pub fn ui(ui: &mut egui::Ui, p: &Palette, f: &FlowResponse, n: &FlowNode, extra: &Extra, zone_edit: &mut ZoneEdit, inputs_edit: &mut InputsEdit, rename: Option<&mut Option<(String, bool)>>, full: Rect) -> Option<Ask> {
    let panel = rect(full);
    kit::surface(&ui.painter_at(full), panel, kit::RADIUS_LG, p);
    let _ = ui.interact(panel, ui.scope_id().with("inspector"), Sense::click_and_drag());
    // `overflow-y: auto`, the last resort: on a window too short for the
    // fields, the columns' floor and the foot, the whole panel scrolls by
    // what does not fit — measured as it is drawn, the frame drawn again
    // when that changes rather than shown wrong once.
    let sid = ui.scope_id().with("insp-scroll");
    let (mut scroll, over) = ui.data(|d| d.get_temp::<(f32, f32)>(sid)).unwrap_or_default();
    if over > 0.0 && ui.rect_contains_pointer(panel) {
        scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    scroll = scroll.clamp(0.0, over);
    let clip = panel.shrink(1.0);
    let was_clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(was_clip));
    let painter = ui.painter_at(clip);
    let room = panel.shrink(PAD);
    let inner = Rect::from_min_max(room.min - vec2(0.0, scroll), room.max + vec2(0.0, over - scroll));
    let x = inner.left();
    let w = inner.width();
    let mut asked = None;

    // `.inspector-head`: the badge, and the close button.
    let head = Rect::from_min_size(inner.min, vec2(w, 24.0));
    let mut named = self::head(&painter, p, n, full);
    named.name.0.y -= scroll;
    if let Some((at, _)) = &mut named.badge {
        at.y -= scroll;
    }
    let mut name_h = 20.0 * named.name.1.len() as f32;
    if !extra.hide_head {
        // `.inspector-name + .inline-rename`: 29 px where the name was.
        if let Some(edit) = rename {
            let top = named.name.0.y - 10.0;
            let title = Rect::from_min_size(pos2(x, top), vec2(w, name_h));
            let field = Rect::from_min_size(pos2(x, top), vec2(w, 29.0));
            if let Some(to) = kit::inline_rename(ui, &painter, p, ui.scope_id().with("insp-name"), title, field, &n.name, edit) {
                asked = Some(Ask::Rename(to));
            }
            if edit.is_some() {
                named.name.1.clear();
                name_h = 29.0;
            }
        }
        named.paint(&painter);
    }
    if close_button(ui, &painter, p, pos2(head.right() - 24.0, head.top())) {
        asked = Some(Ask::Close);
    }

    let mut y = head.bottom() + 9.0 + name_h + 12.0;

    // `.fields`: a row per fact, a hairline over each.
    for (label, value, kind) in fields(n, extra) {
        let (font, color) = match kind {
            Kind::Plain => (mono(12.0, 400), p.text),
            Kind::Note => (sans(12.0, 400), p.text_faint),
            Kind::Prose => (sans(12.0, 400), p.text_dim),
        };
        y = field_row(&painter, p, x, inner.right(), y, &label, &value, font, color);
    }

    // From the bottom up: the actions, the builds and the zone keep their
    // place at the foot of the panel, and the columns take what is between.
    let mut bottom = inner.bottom();
    let (b, ask) = actions(ui, &painter, p, n, x, w, bottom);
    bottom = b;
    asked = asked.or(ask);
    let (b, ask) = build(ui, &painter, p, x, w, bottom, n, extra);
    bottom = b;
    asked = asked.or(ask);
    if n.foreign.is_empty() {
        let (b, ask) = zone(ui, &painter, p, f, n, x, w, bottom, zone_edit);
        bottom = b;
        asked = asked.or(ask);
    }
    if n.kind == "recipe" && n.foreign.is_empty() {
        let (b, ask) = inputs(ui, &painter, p, f, n, x, w, bottom, inputs_edit, extra.writable);
        bottom = b;
        asked = asked.or(ask);
    }
    // `.columns`' floor, about six rows, then `.insp-spacer`, which as a
    // flex item gives up its 11 px before anything overflows.
    let listed = n.kind == "dataset" && n.foreign.is_empty();
    let foot = inner.bottom() - bottom;
    let spare = room.height() - ((y - inner.top()) + if listed { 12.0 + 164.0 } else { 0.0 } + foot);
    bottom -= spare.clamp(0.0, 11.0);
    if listed {
        if let Some(a) = columns(ui, &painter, p, n, extra.columns, extra.case, x, w, y + 12.0, bottom) {
            asked = Some(a);
        }
    }
    let next = (-spare).max(0.0);
    if (next - over).abs() > 0.5 {
        ui.ctx().request_discard("inspector: scroll");
    }
    ui.data_mut(|d| d.insert_temp(sid, (scroll.min(next), next)));
    ui.set_clip_rect(was_clip);
    asked
}

/// `.fields div` at `y`: a hairline, the label in 84 px, the value wrapped
/// at the separators beside it; answers where the row ends.
#[allow(clippy::too_many_arguments)]
pub fn field_row(painter: &egui::Painter, p: &Palette, x: f32, right: f32, mut y: f32, label: &str, value: &str, font: FontId, color: Color32) -> f32 {
    painter.hline(x..=right, y.round() + 0.5, Stroke::new(1.0, p.border));
    y += 1.0 + 5.0;
    painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, label, sans(12.0, 400), p.text_faint);
    let dd = x + 84.0 + 8.0;
    let lines = soft_wrap(painter, value, &font, right - dd);
    for (i, l) in lines.iter().enumerate() {
        painter.text(pos2(dd, y + LINE * (i as f32 + 0.5)), Align2::LEFT_CENTER, l, font.clone(), color);
    }
    y + LINE * lines.len().max(1) as f32 + 5.0
}

/// `#insp-close`: a 24 px cross from `at`, its hover coming in over --dur.
pub fn close_button(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, at: egui::Pos2) -> bool {
    let close = Rect::from_min_size(at, vec2(24.0, 24.0));
    let close_id = ui.scope_id().with("insp-close");
    let c = ui.interact(close, close_id, Sense::click());
    let hover = kit::fade(ui, close_id, c.hovered());
    painter.rect_filled(close, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
    let cc = kit::mix(p.text_dim, p.text, hover);
    let k = close.center();
    painter.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, cc));
    painter.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, cc));
    c.clicked()
}

enum Kind {
    Plain,
    Note,
    Prose,
}

/// `renderInspectorFields`.
fn fields(n: &FlowNode, extra: &Extra) -> Vec<(String, String, Kind)> {
    let mut out: Vec<(String, String, Kind)> = vec![];
    let read = extra.details.and_then(|d| d.nodes.get(&n.id));
    if n.id != n.name {
        out.push((tr("Id", "Identifiant").into(), n.id.clone(), Kind::Plain));
    }
    if !n.sub_type.is_empty() {
        out.push(("Type".into(), n.sub_type.clone(), Kind::Plain));
    }
    if !n.foreign.is_empty() {
        out.push((tr("Project", "Projet").into(), n.foreign.clone(), Kind::Plain));
    }
    if n.kind == "dataset" {
        match read {
            Some(r) if !r.unread.is_empty() => out.push((tr("Definition", "Définition").into(), r.unread.clone(), Kind::Note)),
            _ => {
                let lines = if n.details.is_empty() { read.and_then(|r| r.details.clone()).unwrap_or_default() } else { n.details.clone() };
                for d in lines {
                    let kind = match d.kind.as_str() {
                        "prose" => Kind::Prose,
                        "note" => Kind::Note,
                        _ => Kind::Plain,
                    };
                    out.push((d.label.clone(), d.value.clone(), kind));
                }
            }
        }
    }
    let metrics = read.and_then(|r| r.metrics.as_ref());
    let timing = read.and_then(|r| r.timing.as_ref());
    if !n.state.is_empty() {
        let word = match n.state.as_str() {
            "built" => tr("Up to date", "À jour"),
            "out_of_date" => tr("Out of date", "Périmé"),
            "empty" => tr("Never built", "Jamais construit"),
            "failed" => tr("Last build failed", "Dernier build en échec"),
            other => other,
        };
        out.push((tr("State", "État").into(), word.to_string(), Kind::Plain));
    }
    let built_at = metrics.map(|m| m.built_at).filter(|&t| t > 0).or((n.last_built > 0).then_some(n.last_built)).or(timing.map(|t| t.last_at).filter(|&t| t > 0));
    if let Some(at) = built_at {
        let outcome = match metrics.map(|m| m.built.as_str()) {
            Some("failed") => tr(" · failed", " · en échec"),
            Some("ok") => tr(" · succeeded", " · réussi"),
            _ => "",
        };
        out.push((tr("Last build", "Dernier build").into(), format!("{} · {}{outcome}", stamp(at), since(at)), Kind::Plain));
    }
    if let Some(m) = metrics.filter(|m| m.build_ms > 0) {
        out.push((tr("Duration", "Durée").into(), human_ms(m.build_ms), Kind::Plain));
    } else if let Some(t) = timing.filter(|t| t.last_ms > 0) {
        let mean = if t.runs > 1 { tr(format!(" · avg. {} over {} builds", human_ms(t.mean_ms), t.runs), format!(" · moy. {} sur {} builds", human_ms(t.mean_ms), t.runs)) } else { String::new() };
        out.push((tr("Duration", "Durée").into(), human_ms(t.last_ms) + &mean, Kind::Plain));
    }
    if let Some(m) = metrics.filter(|m| m.records_present) {
        out.push((tr("Rows", "Lignes").into(), thousands(m.records), Kind::Plain));
    }
    if let Some(m) = metrics.filter(|m| m.warnings_present && m.warnings > 0) {
        out.push((tr("Warnings", "Avertissements").into(), m.warnings.to_string(), Kind::Note));
    }
    if extra.details.is_none() && (n.kind == "dataset" || n.kind == "recipe") {
        let text = match extra.details_error {
            Some(e) => tr(format!("unreadable: {e}"), format!("illisibles : {e}")),
            None => tr("reading…", "lecture en cours…").to_string(),
        };
        out.push((tr("Metrics", "Mesures").into(), text, Kind::Note));
    }
    out
}

/// `.badge`: the kind, after a dot of its colour.
/// Lines no wider than `room`, broken after `_ . - /` the way the page's
/// `softBreak` allows, and at spaces; in the middle of a word only for a
/// piece that would still not fit.
pub fn soft_wrap(painter: &egui::Painter, s: &str, font: &FontId, room: f32) -> Vec<String> {
    let width = |t: &str| painter.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    let mut pieces = vec![];
    let mut cur = String::new();
    for ch in s.chars() {
        cur.push(ch);
        if matches!(ch, '_' | '.' | '-' | '/' | ' ') {
            pieces.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        pieces.push(cur);
    }
    let mut lines: Vec<String> = vec![];
    let mut line = String::new();
    for piece in pieces {
        let next = format!("{line}{piece}");
        if line.is_empty() || width(next.trim_end()) <= room {
            line = next;
        } else {
            lines.push(line.trim_end().to_string());
            line = piece;
        }
        // A piece wider than the whole room is cut where the line ends.
        while width(line.trim_end()) > room && line.chars().count() > 1 {
            let chars: Vec<char> = line.chars().collect();
            let mut k = chars.len() - 1;
            while k > 1 && width(&chars[..k].iter().collect::<String>()) > room {
                k -= 1;
            }
            lines.push(chars[..k].iter().collect());
            line = chars[k..].iter().collect();
        }
    }
    if !line.trim_end().is_empty() || lines.is_empty() {
        lines.push(line.trim_end().to_string());
    }
    lines
}

/// `.columns`: "Columns n", then a row per column, its type on the right;
/// « Copy » at the end of the heading takes the names.
#[allow(clippy::too_many_arguments)]
fn columns(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, n: &FlowNode, index: Option<&ColumnsResponse>, case: &str, x: f32, w: f32, top: f32, bottom: f32) -> Option<Ask> {
    let index = index?;
    let cols = index.datasets.iter().find(|d| d.name == n.name).map(|d| d.columns.as_slice()).unwrap_or(&[]);
    let font = sans(12.0, 400);
    let head = painter.layout_no_wrap(tr("Columns", "Colonnes").into(), font.clone(), p.text_faint);
    let hw = head.size().x;
    painter.galley(pos2(x, top + LINE / 2.0 - head.size().y / 2.0), head, p.text_faint);
    painter.text(pos2(x + hw + 6.0, top + LINE / 2.0), Align2::LEFT_CENTER, cols.len().to_string(), font, p.text_faint);
    let mut asked = None;
    if let Some((names, count)) = column_list(index, n, case) {
        let tw = kit::tiny_width(painter, p, tr("Copy", "Copier"));
        let r = Rect::from_min_size(pos2(x + w - tw, top + LINE / 2.0 - 10.0), vec2(tw, 20.0));
        if kit::tiny(ui, painter, p, r, ui.scope_id().with("copy-columns"), tr("Copy", "Copier"), false) {
            asked = Some(Ask::CopyColumns(names, count));
        }
    }
    let mut y = top + LINE + 6.0;
    let clip = painter.with_clip_rect(Rect::from_min_max(pos2(x, y), pos2(x + w, bottom)));
    if cols.is_empty() {
        clip.text(pos2(x + 6.0, y + 4.0 + LINE / 2.0), Align2::LEFT_CENTER, tr("Unknown schema", "Schéma inconnu"), mono(12.0, 400), p.text);
        return asked;
    }
    for c in cols {
        if y > bottom {
            break;
        }
        let ty = clip.layout_no_wrap(c.r#type.clone(), sans(11.0, 400), p.text_faint);
        let room = w - 12.0 - ty.size().x - 8.0;
        let lines = soft_wrap(painter, &super::sample::col_name(&c.name, case), &mono(12.0, 400), room);
        for (i, l) in lines.iter().enumerate() {
            clip.text(pos2(x + 6.0, y + 4.0 + LINE * (i as f32 + 0.5)), Align2::LEFT_CENTER, l, mono(12.0, 400), p.text);
        }
        let tw = ty.size().x;
        // Baseline-aligned with the name: a step smaller, so a little lower.
        clip.galley(pos2(x + w - 6.0 - tw, y + 4.0 + LINE / 2.0 - ty.size().y / 2.0 + 1.0), ty, p.text_faint);
        y += 4.0 + LINE * lines.len() as f32 + 4.0;
    }
    asked
}

/// The inputs box's own state, kept by the flow while its recipe is selected.
#[derive(Default)]
pub struct InputsEdit {
    /// The input whose × was pressed once, and when: a second press within
    /// six seconds takes it away.
    pub armed: Option<(String, f64)>,
    /// `#inputs-add`.
    pub text: String,
    /// `#inputs-note`.
    pub note: Option<(String, Tone)>,
}

/// How long a × stays armed (`inputsArmTimer`).
const INPUT_ARM_S: f64 = 6.0;

/// `#inputs-box`: what the recipe reads, read off the flow's edges, each
/// taken away by its × pressed twice — the code may still read it — and a
/// field to add one, offered what can be read without making a loop.
#[allow(clippy::too_many_arguments)]
fn inputs(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, f: &FlowResponse, n: &FlowNode, x: f32, w: f32, bottom: f32, edit: &mut InputsEdit, writable: bool) -> (f32, Option<Ask>) {
    let now = ui.input(|i| i.time);
    if edit.armed.as_ref().is_some_and(|(_, at)| now - at > INPUT_ARM_S) {
        edit.armed = None;
        edit.note = None;
    }
    if edit.armed.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    let refs: Vec<&str> = f.edges.iter().filter(|e| e.to == n.id).map(|e| e.from.as_str()).collect();
    let droppable = writable && refs.len() > 1;
    let name_font = mono(11.5, 400);
    // `.multi-name`'s `font` shorthand: the line is the face's own.
    let pitch = 11.5 * 1.32;
    let name_room = w - 4.0 - 2.0 - 6.0 - 7.0 - if droppable { 7.0 + 20.0 } else { 0.0 };
    let rows: Vec<(&str, Option<&FlowNode>, Vec<String>, f32)> = refs
        .iter()
        .map(|r| {
            let node = f.nodes.iter().find(|m| m.id == *r);
            let lines = soft_wrap(painter, node.map_or(r, |m| m.name.as_str()), &name_font, name_room);
            let content = pitch * lines.len() as f32;
            (*r, node, lines, if droppable { content.max(20.0) } else { content } + 4.0)
        })
        .collect();
    let list_h = rows.iter().map(|r| r.3).sum::<f32>() + (rows.len().max(1) - 1) as f32;
    let add_h = if writable { 7.0 + 29.0 } else { 0.0 };
    let note_lines = edit.note.as_ref().map(|(t, _)| soft_wrap(painter, t, &sans(12.0, 400), w)).unwrap_or_default();
    let note_h = if note_lines.is_empty() { 0.0 } else { 6.0 + LINE * note_lines.len() as f32 };
    // The label's margin and the list's collapse into the larger, 7.
    let top = bottom - (14.0 + 1.0 + 13.0 + LINE + 7.0 + list_h + add_h + note_h);
    section(painter, p, x, w, top + 14.0, tr("Inputs", "Entrées"));
    let mut y = top + 14.0 + 1.0 + 13.0 + LINE + 7.0;
    let mut asked = None;
    for (r, node, lines, row_h) in &rows {
        // `.multi-item`: the dot, the name, and × on hover — armed, in the
        // danger's tint.
        let item = Rect::from_min_size(pos2(x, y.round()), vec2(w, *row_h));
        let id = ui.scope_id().with(("input", *r));
        let hovered = ui.rect_contains_pointer(item);
        let armed = edit.armed.as_ref().is_some_and(|(a, _)| a == r);
        if armed {
            painter.rect_filled(item, kit::RADIUS_SM, p.danger.gamma_multiply(0.12));
        } else if hovered {
            painter.rect_filled(item, kit::RADIUS_SM, p.bg_hover);
        }
        let mid = item.center().y;
        painter.circle_filled(pos2(x + 4.0 + 3.0, mid), 3.0, p.kind(node.map_or("dataset", |m| m.kind.as_str())));
        let nx = x + 4.0 + 6.0 + 7.0;
        let name_resp = ui.interact(Rect::from_min_size(pos2(nx, item.top() + 2.0), vec2(name_room, row_h - 4.0)), id.with("name"), Sense::click());
        let ink = if name_resp.hovered() { kit::accent_hover(p) } else { p.text };
        let first = mid - pitch * (lines.len() as f32 - 1.0) / 2.0;
        for (k, l) in lines.iter().enumerate() {
            painter.text(pos2(nx, first + pitch * k as f32), Align2::LEFT_CENTER, l, name_font.clone(), ink);
        }
        if name_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if name_resp.clicked() {
            asked = Some(Ask::Focus(r.to_string()));
        }
        if droppable {
            let drop = Rect::from_center_size(pos2(item.right() - 2.0 - 10.0, mid), vec2(20.0, 20.0));
            let d = ui.interact(drop, id.with("drop"), Sense::click());
            let fade = kit::fade(ui, id.with("drop-fade"), hovered || armed);
            if d.hovered() {
                painter.rect_filled(drop, kit::RADIUS_SM, p.bg_hover);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let c = if armed { p.danger } else if d.hovered() { p.text } else { p.text_dim }.gamma_multiply(fade);
            let k = drop.center();
            let st = Stroke::new(1.4 * 10.0 / 12.0, c);
            painter.line_segment([k + vec2(-2.5, -2.5), k + vec2(2.5, 2.5)], st);
            painter.line_segment([k + vec2(2.5, -2.5), k + vec2(-2.5, 2.5)], st);
            if d.clicked() && armed {
                edit.armed = None;
                asked = Some(Ask::Inputs { add: vec![], remove: vec![r.to_string()] });
            } else if d.clicked() {
                edit.armed = Some((r.to_string(), now));
                edit.note = Some((tr(format!("Click × again to remove {r} from the script's inputs. Its code is not changed."), format!("Cliquer encore sur × pour retirer {r} des entrées du script. Son code n'est pas modifié.")), Tone::Failed));
            }
        }
        y += row_h + 1.0;
    }
    y = top + 14.0 + 1.0 + 13.0 + LINE + 7.0 + list_h;

    // `.zone-row`: the field, offered every dataset that is neither read
    // already nor downstream of the recipe.
    if writable {
        y += 7.0;
        let field = Rect::from_min_size(pos2(x, y), vec2(w, 29.0));
        let resp = kit::input(ui, painter, p, field, ui.make_persistent_id("inputs-add"), &mut edit.text, tr("Add a dataset, then Enter", "Ajouter un dataset, puis Entrée"), sans(13.0, 400), vec2(10.0, 0.0), true, None);
        let below = downstream(f, &n.id);
        let options: Vec<String> = f.nodes.iter().filter(|m| m.kind == "dataset" && !refs.contains(&m.id.as_str()) && !below.contains(m.id.as_str())).map(|m| m.id.clone()).collect();
        let listed = kit::suggest(ui, painter, p, &resp, field, &mut edit.text, &options);
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !listed {
            let r = edit.text.trim().to_string();
            if r.is_empty() {
            } else if !f.nodes.iter().any(|m| m.id == r) {
                edit.note = Some((tr(format!("{r} is not a dataset of this flow."), format!("{r} n'est pas un dataset de ce flow.")), Tone::Failed));
            } else {
                asked = Some(Ask::Inputs { add: vec![r], remove: vec![] });
            }
        }
        y += 29.0;
    }
    if let Some((_, tone)) = &edit.note {
        let color = match tone {
            Tone::Running => p.accent,
            Tone::Failed => p.danger,
            Tone::Plain => p.text_dim,
        };
        for (k, l) in note_lines.iter().enumerate() {
            painter.text(pos2(x, y + 6.0 + LINE * (k as f32 + 0.5)), Align2::LEFT_CENTER, l, sans(12.0, 400), color);
        }
    }
    (top, asked)
}

/// `downstream`: everything the object's edges reach.
fn downstream<'a>(f: &'a FlowResponse, id: &str) -> std::collections::HashSet<&'a str> {
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![id.to_string()];
    while let Some(at) = stack.pop() {
        for e in f.edges.iter().filter(|e| e.from == at) {
            if seen.insert(e.to.as_str()) {
                stack.push(e.to.clone());
            }
        }
    }
    seen
}

/// The zone box's own state, kept by the flow while its object is selected.
#[derive(Default)]
pub struct ZoneEdit {
    /// The select's list is open.
    pub menu: bool,
    /// "New zone…" was picked: the row to name it is shown.
    pub naming: bool,
    pub name: String,
    /// `#zone-note`: "Moving…", or why the move failed (`warn`).
    pub note: Option<(String, bool)>,
}

/// `.zone-box`: the zone the object is in, and the way to change it — a
/// zone of the project, or a new one named on the spot.
#[allow(clippy::too_many_arguments)]
fn zone(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, f: &FlowResponse, n: &FlowNode, x: f32, w: f32, bottom: f32, edit: &mut ZoneEdit) -> (f32, Option<Ask>) {
    let new_row = if edit.naming { 7.0 + 29.0 } else { 0.0 };
    let note_lines = edit.note.as_ref().map(|(t, _)| soft_wrap(painter, t, &sans(12.0, 400), w)).unwrap_or_default();
    let note_h = if note_lines.is_empty() { 0.0 } else { 6.0 + LINE * note_lines.len() as f32 };
    // margin 14, border, padding 13, then the row 25 under the label's top.
    let top = bottom - (14.0 + 1.0 + 13.0 + LINE + 7.0 + 27.0 + new_row + note_h);
    section(painter, p, x, w, top + 14.0, "Zone");
    let row = top + 14.0 + 1.0 + 13.0 + LINE + 7.0;
    let current = f.zones.iter().find(|z| z.id == n.zone && !z.id.is_empty());
    let label = current.map_or(tr("Default zone", "Zone par défaut").to_string(), |z| if z.name.is_empty() { z.id.clone() } else { z.name.clone() });
    let edit_w = if current.is_some() {
        let tw = painter.layout_no_wrap(tr("Change", "Modifier").into(), sans(12.0, 450), p.text_dim).size().x;
        1.0 + 7.0 + tw + 7.0 + 1.0
    } else {
        0.0
    };
    let select = Rect::from_min_size(pos2(x, row), vec2(w - if edit_w > 0.0 { edit_w + 6.0 } else { 0.0 }, 27.0));
    // `renderZoneBox`'s options, in the select's list.
    let mut options: Vec<(String, String)> = vec![];
    if current.is_none() {
        options.push((String::new(), tr("Default zone", "Zone par défaut").into()));
    }
    options.extend(f.zones.iter().filter(|z| !z.id.is_empty()).map(|z| (z.id.clone(), if z.name.is_empty() { z.id.clone() } else { z.name.clone() })));
    let mut asked = None;
    match zone_select(ui, painter, p, select, "zone", &label, &mut edit.menu, &options, &n.zone, true, f) {
        Some(Picked::New(name)) if name.is_empty() => {
            edit.naming = true;
            edit.name.clear();
        }
        Some(Picked::New(name)) => {
            edit.naming = false;
            asked = Some(Ask::MoveZone { zone: String::new(), new_zone: name });
        }
        Some(Picked::Zone(id)) if id != n.zone => {
            edit.naming = false;
            asked = Some(Ask::MoveZone { zone: id, new_zone: String::new() });
        }
        _ => {}
    }
    if edit_w > 0.0 {
        let r = Rect::from_min_size(pos2(x + w - edit_w, select.center().y - 10.0), vec2(edit_w, 20.0));
        if button(ui, painter, p, r, tr("Change", "Modifier"), ButtonLook::Quiet, 12.0).clicked() {
            asked = Some(Ask::EditZone);
        }
    }

    // `#zone-new-row`: the new zone's name, and "Create" (Enter too).
    let mut y = row + 27.0;
    if edit.naming {
        y += 7.0;
        let tw = painter.layout_no_wrap(tr("Create", "Créer").into(), sans(12.0, 450), p.text_dim).size().x;
        let create_w = 1.0 + 7.0 + tw + 7.0 + 1.0;
        let input = Rect::from_min_size(pos2(x, y), vec2(w - create_w - 6.0, 29.0));
        let id = ui.make_persistent_id("zone-new");
        let focused = ui.memory(|m| m.has_focus(id));
        painter.rect(input, kit::RADIUS_SM, p.bg_panel, Stroke::new(1.0, if focused { p.accent } else { p.border }), egui::StrokeKind::Inside);
        let cased = kit::case_keys(ui, id, &mut edit.name);
        let field = egui::TextEdit::singleline(&mut edit.name)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(sans(13.0, 400))
            .text_color(p.text)
            .hint_text(egui::RichText::new(tr("Name of the new zone", "Nom de la nouvelle zone")).color(p.text_faint).font(sans(13.0, 400)))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(input.width() - 18.0);
        let mut resp = ui.put(input.shrink2(vec2(9.0, 0.0)), field);
        if cased {
            resp.mark_changed();
        }
        if !focused && edit.name.is_empty() {
            resp.request_focus();
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let r = Rect::from_min_size(pos2(x + w - create_w, input.center().y - 10.0), vec2(create_w, 20.0));
        let create = button(ui, painter, p, r, tr("Create", "Créer"), ButtonLook::Bordered, 12.0).clicked();
        if (create || enter) && !edit.name.trim().is_empty() {
            asked = Some(Ask::MoveZone { zone: String::new(), new_zone: edit.name.trim().to_string() });
        }
        y += 29.0;
    }
    if let Some((_, warn)) = &edit.note {
        for (k, l) in note_lines.iter().enumerate() {
            painter.text(pos2(x, y + 6.0 + LINE * (k as f32 + 0.5)), Align2::LEFT_CENTER, l, sans(12.0, 400), if *warn { p.warn } else { p.text_dim });
        }
    }
    (top, asked)
}

/// What the zone picker answers: a zone of the flow, by id, or a new one
/// by its name — empty when « New zone… » was picked without one.
pub enum Picked {
    Zone(String),
    New(String),
}

/// How many rows the picker's list shows before it scrolls.
const PICKER_ROWS: f32 = 10.0;

/// `.select` with its word and its caret; while `open`, a picker on the
/// side that has room — a field that filters the zones as it is typed in
/// and names a new one, the zones with their colour and what they hold,
/// scrolled past ten, walked by ↑/↓, taken by Enter or a click, closed by
/// Escape or a press elsewhere. Departs from the page's `<select>`, whose
/// list ran off the window under the inspector and could not be searched.
#[allow(clippy::too_many_arguments)]
pub fn zone_select(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, select: Rect, salt: &str, label: &str, open: &mut bool, options: &[(String, String)], current: &str, enabled: bool, f: &FlowResponse) -> Option<Picked> {
    let s = ui.interact(select, ui.scope_id().with((salt, "select")), Sense::click());
    let hover = kit::fade(ui, s.id.with("hover"), (s.hovered() || *open) && enabled);
    let (fill, edge) = (kit::mix(p.bg_elevated, p.bg_hover, hover), kit::mix(p.border, p.border_strong, hover));
    let fade = if enabled { 1.0 } else { 0.5 };
    painter.rect(select, kit::RADIUS_SM, fill, Stroke::new(1.0, if *open { p.accent } else { edge }), egui::StrokeKind::Inside);
    painter.text(pos2(select.left() + 10.0, select.center().y), Align2::LEFT_CENTER, label, sans(13.0, 400), p.text.gamma_multiply(fade));
    let c = pos2(select.right() - 1.0 - 8.0 - 3.5, select.center().y - 0.5);
    let d = 3.5 * std::f32::consts::SQRT_2;
    painter.line(vec![c + vec2(-d, 0.0), c + vec2(0.0, d), c + vec2(d, 0.0)], Stroke::new(1.3, p.text_faint.gamma_multiply(fade)));
    if s.hovered() {
        ui.ctx().set_cursor_icon(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::NotAllowed });
    }
    let id = ui.scope_id().with((salt, "picker"));
    if s.clicked() && enabled {
        *open = !*open;
        ui.data_mut(|d| d.remove::<(String, usize)>(id));
    }
    if !*open || !enabled {
        *open = false;
        return None;
    }
    // Escape is the picker's, not the panel's under it (`kit::suggesting`).
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| d.insert_temp(egui::Id::unique("suggest-open"), pass));
    let first = ui.data(|d| d.get_temp::<(String, usize)>(id)).is_none();
    let (mut q, mut hot) = ui.data(|d| d.get_temp::<(String, usize)>(id)).unwrap_or_default();

    let typed = q.trim().to_string();
    let needle = typed.to_lowercase();
    let shown: Vec<&(String, String)> = options.iter().filter(|o| o.0 != "__new__" && (o.1.to_lowercase().contains(&needle) || o.0.to_lowercase().contains(&needle))).collect();
    let exact = options.iter().any(|o| o.1.eq_ignore_ascii_case(&typed) || o.0.eq_ignore_ascii_case(&typed));
    let create = if typed.is_empty() { Some(tr("New zone…", "Nouvelle zone…").to_string()) } else if exact { None } else { Some(tr(format!("Create the zone « {typed} »"), format!("Créer la zone « {typed} »"))) };
    let rows = shown.len() + create.is_some() as usize;

    // Under the select, or over it when there is no room under it.
    let (row_h, field_h, pad) = (27.0, 29.0, 4.0);
    let screen = ui.ctx().content_rect();
    let list_full = rows.max(1) as f32 * row_h;
    let chrome = pad + field_h + pad + pad;
    let (below, above) = (screen.bottom() - 8.0 - select.bottom() - 4.0, select.top() - 4.0 - screen.top() - 8.0);
    let down = chrome + list_full.min(PICKER_ROWS * row_h) <= below || below >= above;
    let list_h = list_full.min(PICKER_ROWS * row_h).min((if down { below } else { above }) - chrome).max(row_h);
    let h = chrome + list_h;
    let top = if down { select.bottom() + 4.0 } else { select.top() - 4.0 - h };
    let w = select.width().max(240.0);

    let (down_k, up_k, enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let mut moved = false;
    if rows > 0 && down_k {
        hot = (hot + 1).min(rows - 1);
        moved = true;
    }
    if up_k && hot > 0 {
        hot -= 1;
        moved = true;
    }
    let mut picked: Option<Picked> = None;
    let mut close = false;
    let take = |k: usize| -> Picked {
        match shown.get(k) {
            Some(o) => Picked::Zone(o.0.clone()),
            None => Picked::New(typed.clone()),
        }
    };
    let area = egui::Area::new(id.with("area")).fixed_pos(pos2(select.left(), top)).order(egui::Order::Foreground);
    let shown_area = area.show(ui.ctx(), |ui| {
        let r = Rect::from_min_size(pos2(select.left(), top), vec2(w, h));
        // The whole box is the layer's, the list under the field too: what
        // the wheel scrolls is found by the layer under the pointer.
        ui.allocate_rect(r, Sense::hover());
        ui.set_clip_rect(r);
        let pt = ui.painter().clone();
        kit::surface(&pt, r, kit::RADIUS, p);
        pt.rect_filled(r.shrink(1.0), kit::RADIUS - 1.0, p.bg_elevated);
        pt.rect_stroke(r, kit::RADIUS, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let field = Rect::from_min_size(r.min + vec2(pad, pad), vec2(w - pad * 2.0, field_h));
        let fid = id.with("field");
        let before = q.clone();
        let resp = kit::input(ui, &pt, p, field, fid, &mut q, tr("Search or name a zone", "Chercher ou nommer une zone"), sans(13.0, 400), vec2(9.0, 0.0), true, None);
        if first {
            resp.request_focus();
        }
        if q != before {
            hot = 0;
        }
        if resp.lost_focus() && esc {
            close = true;
        } else if resp.lost_focus() && enter && rows > 0 {
            picked = Some(take(hot));
        } else if !resp.has_focus() && !first && !close {
            // Back in the field: the keys stay the picker's.
            resp.request_focus();
        }
        let list = Rect::from_min_size(pos2(r.left() + pad, field.bottom() + pad), vec2(w - pad * 2.0, list_h));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt(id.with("scroll")).max_height(list_h).auto_shrink([false, true]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if rows == 0 {
                let (rr, _) = ui.allocate_exact_size(vec2(list.width(), row_h), Sense::hover());
                ui.painter().text(pos2(rr.left() + 9.0, rr.center().y), Align2::LEFT_CENTER, tr("No zone matches", "Aucune zone ne correspond"), sans(13.0, 400), p.text_faint);
            }
            for k in 0..rows {
                let (rr, row) = ui.allocate_exact_size(vec2(list.width(), row_h), Sense::click());
                if moved && k == hot {
                    row.scroll_to_me(None);
                }
                if row.hovered() {
                    hot = k;
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if k == hot {
                    ui.painter().rect_filled(rr, kit::RADIUS_SM, p.bg_hover);
                }
                if row.clicked() {
                    picked = Some(take(k));
                }
                let Some(o) = shown.get(k) else {
                    // The way to a new zone, in the accent: named here, or
                    // the row to name it.
                    ui.painter().text(pos2(rr.left() + 9.0, rr.center().y), Align2::LEFT_CENTER, create.as_deref().unwrap_or(""), sans(13.0, 450), p.accent);
                    continue;
                };
                let z = f.zones.iter().find(|z| z.id == o.0);
                let colour = z.and_then(|z| super::canvas::hex(&z.color)).unwrap_or(p.text_faint);
                let dot = Rect::from_center_size(pos2(rr.left() + 9.0 + 3.5, rr.center().y), vec2(7.0, 7.0));
                ui.painter().rect_filled(dot, 2.3, colour);
                let on = o.0 == current;
                let held = z.map_or_else(|| f.nodes.iter().filter(|n| n.zone == o.0).count(), |z| z.datasets + z.recipes + z.others);
                let count = if o.0.is_empty() && z.is_none() && !f.nodes.iter().any(|n| n.zone.is_empty()) { String::new() } else { format!("{held} {}{}", tr("object", "objet"), if held > 1 { "s" } else { "" }) };
                let cw = ui.painter().layout_no_wrap(count.clone(), sans(12.0, 400), p.text_faint).size().x;
                ui.painter().text(pos2(rr.right() - 9.0, rr.center().y), Align2::RIGHT_CENTER, count, sans(12.0, 400), p.text_faint);
                let room = rr.width() - 9.0 - 7.0 - 8.0 - cw - 9.0 - if on { 18.0 } else { 0.0 } - 8.0;
                let font = sans(13.0, if on { 550 } else { 400 });
                let name = truncate(&o.1, room, |t| ui.painter().layout_no_wrap(t.into(), font.clone(), p.text).size().x);
                let nw = ui.painter().layout_no_wrap(name.clone(), font.clone(), p.text).size().x;
                let nx = dot.right() + 8.0;
                ui.painter().text(pos2(nx, rr.center().y), Align2::LEFT_CENTER, name, font, if on { p.text } else { p.text_dim });
                if on {
                    // Where the object already is.
                    let cx = nx + nw + 8.0;
                    let cy = rr.center().y;
                    ui.painter().line(vec![pos2(cx, cy), pos2(cx + 3.5, cy + 3.5), pos2(cx + 10.0, cy - 3.5)], Stroke::new(1.5, p.accent));
                }
            }
        });
    });
    if picked.is_some() || close || (shown_area.response.clicked_elsewhere() && !s.clicked() && !ui.input(|i| i.pointer.interact_pos()).is_some_and(|q| select.contains(q))) {
        *open = false;
        ui.data_mut(|d| d.remove::<(String, usize)>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, (q, hot)));
    }
    picked
}

/// `.build`: the three ways to build the object, `flex: 1` each, the widest
/// word taking what it needs; the widest build arms before it runs, and a
/// note under them says what the last one did.
#[allow(clippy::too_many_arguments)]
fn build(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, x: f32, w: f32, bottom: f32, n: &FlowNode, extra: &Extra) -> (f32, Option<Ask>) {
    // `renderBuild` and `armBuild`: the reason nothing may be built, or the
    // warning of the armed button, or the last build's news.
    let armed_text = tr(format!("Will rebuild all upstream of {}, up to date or not. Confirm to start.", n.name), format!("Reconstruira tout l'amont de {}, à jour ou non. Confirmez pour lancer.", n.name));
    let note: Option<(String, Color32)> = if let Some(why) = extra.unbuildable {
        Some((why.to_string(), p.text_dim))
    } else if extra.armed {
        Some((armed_text, p.danger))
    } else {
        extra.note.map(|(t, tone)| {
            let color = match tone {
                Tone::Running => p.accent,
                Tone::Failed => p.danger,
                Tone::Plain => p.text_dim,
            };
            (t.to_string(), color)
        })
        // `buildability`'s word for a recipe, until a build says more.
        .or_else(|| (n.kind == "recipe").then(|| (tr("Builds what this script writes.", "Construit ce que ce script écrit.").to_string(), p.text_dim)))
    };
    let note_lines = note.as_ref().map(|(t, _)| soft_wrap(painter, t, &sans(12.0, 400), w)).unwrap_or_default();
    let note_h = if note_lines.is_empty() { 0.0 } else { 6.0 + LINE * note_lines.len() as f32 };
    // The label's margin and the column's gap, 6 each, before the row.
    let top = bottom - (14.0 + 1.0 + 13.0 + LINE + 12.0 + 26.0 + note_h);
    section(painter, p, x, w, top + 14.0, tr("Build", "Construire"));
    let row = top + 14.0 + 1.0 + 13.0 + LINE + 12.0;
    let modes = [
        (tr("This object", "Cet objet"), BuildMode::Only),
        (tr("What is missing", "Ce qui manque"), BuildMode::Missing),
        (tr("All upstream", "Tout l'amont"), BuildMode::All),
    ];
    let armed = extra.armed.then_some(2);
    let asked = build_row(ui, painter, p, x, w, row, [modes[0].0, modes[1].0, modes[2].0], armed, extra.unbuildable.is_none())
        .map(|i| if i == 2 && !extra.armed { Ask::Arm } else { Ask::Build(modes[i].1) });
    if let Some((_, color)) = &note {
        for (k, l) in note_lines.iter().enumerate() {
            painter.text(pos2(x, row + 26.0 + 6.0 + LINE * (k as f32 + 0.5)), Align2::LEFT_CENTER, l, sans(12.0, 400), *color);
        }
    }
    (top, asked)
}

/// `.build-row` at `row`: three `.build-btn`s, `flex: 1` each, the widest word
/// taking what it needs, the one `armed` saying « Confirm ». Answers the
/// one pressed.
#[allow(clippy::too_many_arguments)]
pub fn build_row(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, x: f32, w: f32, row: f32, labels: [&str; 3], armed: Option<usize>, enabled: bool) -> Option<usize> {
    let need: Vec<f32> = labels.iter().map(|l| 1.0 + 6.0 + painter.layout_no_wrap(l.to_string(), sans(12.0, 450), p.text_dim).size().x + 6.0 + 1.0).collect();
    let room = w - 4.0 * 2.0;
    // flex: 1 1 0 with a floor at the content: what does not fit its share
    // keeps its size, the others split the rest.
    let fixed: Vec<bool> = need.iter().map(|&n| n > room / 3.0).collect();
    let taken: f32 = need.iter().zip(&fixed).filter(|(_, f)| **f).map(|(n, _)| n).sum();
    let free = fixed.iter().filter(|f| !**f).count().max(1) as f32;
    let mut bx = x;
    let mut pressed = None;
    for i in 0..3 {
        let bw = if fixed[i] { need[i] } else { (room - taken) / free };
        let r = Rect::from_min_size(pos2(bx, row), vec2(bw, 26.0));
        let (label, look) = if armed == Some(i) { (tr("Confirm", "Confirmer"), ButtonLook::Armed) } else { (labels[i], ButtonLook::Bordered) };
        if button(ui, painter, p, r, label, if enabled { look } else { ButtonLook::Disabled }, 12.0).clicked() && enabled {
            pressed = Some(i);
        }
        bx += bw + 4.0;
    }
    pressed
}

/// `.inspector-actions`: the main action across, then two side by side.
fn actions(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, n: &FlowNode, x: f32, w: f32, bottom: f32) -> (f32, Option<Ask>) {
    let primary = match n.kind.as_str() {
        "recipe" => Some(tr("Edit the code", "Éditer le code")),
        "dataset" if n.foreign.is_empty() => Some(tr("Settings and data", "Réglages et données")),
        _ => None,
    };
    let rows = if primary.is_some() { 2.0 } else { 1.0 };
    let height = 29.0 * rows + 6.0 * (rows - 1.0);
    let top = bottom - (14.0 + 1.0 + 13.0 + height);
    painter.hline(x..=x + w, top + 14.0, Stroke::new(1.0, p.border));
    let mut y = top + 14.0 + 1.0 + 13.0;
    let mut edit = false;
    if let Some(t) = primary {
        edit = button(ui, painter, p, Rect::from_min_size(pos2(x, y), vec2(w, 29.0)), t, ButtonLook::Primary, 13.0).clicked();
        y += 29.0 + 6.0;
    }
    let half = (w - 6.0) / 2.0;
    let open = button(ui, painter, p, Rect::from_min_size(pos2(x, y), vec2(half, 29.0)), tr("Open in DSS", "Ouvrir dans DSS"), ButtonLook::Bordered, 13.0).clicked();
    let mut remove = false;
    if n.foreign.is_empty() {
        remove = button(ui, painter, p, Rect::from_min_size(pos2(x + half + 6.0, y), vec2(half, 29.0)), tr("Delete", "Supprimer"), ButtonLook::Danger, 13.0).clicked();
    }
    let ask = if edit && n.kind == "dataset" {
        Some(Ask::Settings)
    } else if edit {
        Some(Ask::Edit)
    } else if remove {
        Some(Ask::Remove)
    } else {
        open.then_some(Ask::OpenInDss)
    };
    (top, ask)
}

/// A section's hairline, its padding and its label.
fn section(painter: &egui::Painter, p: &Palette, x: f32, w: f32, rule: f32, label: &str) {
    // The border's top at `rule`, on the pixel row Chrome snaps it to.
    painter.hline(x..=x + w, rule.round() + 0.5, Stroke::new(1.0, p.border));
    painter.text(pos2(x, rule + 1.0 + 13.0 + LINE / 2.0), Align2::LEFT_CENTER, label, sans(12.0, 400), p.text_faint);
}

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonLook {
    Quiet,
    Bordered,
    Primary,
    /// `.btn-primary:disabled`, at 0.45.
    PrimaryOff,
    Danger,
    /// `.build-btn[data-armed]`: the danger's border and word.
    Armed,
    /// `:disabled`, at 0.45.
    Disabled,
}

/// `.btn` in its inspector variants, its word centred.
pub fn button(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, r: Rect, text: &str, look: ButtonLook, size: f32) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(("insp-btn", text)), Sense::click());
    // The hover's ground, border and word come in over --dur.
    let h = if matches!(look, ButtonLook::PrimaryOff | ButtonLook::Disabled) { 0.0 } else { kit::hover(ui, &resp) };
    let (fill, edge, color) = match look {
        ButtonLook::Primary => (kit::mix(p.accent, kit::accent_hover(p), h), Color32::TRANSPARENT, Color32::WHITE),
        // The whole button at 0.45: its word is white at 0.45 over the panel.
        ButtonLook::PrimaryOff => (p.accent.gamma_multiply(0.45), Color32::TRANSPARENT, kit::mix(p.bg_panel, Color32::WHITE, 0.45)),
        ButtonLook::Danger => (p.danger.gamma_multiply(0.10 * h), kit::mix(p.border, p.danger.gamma_multiply(0.45), h), kit::mix(p.text_dim, p.danger, h)),
        ButtonLook::Quiet => (p.bg_hover.gamma_multiply(h), Color32::TRANSPARENT, kit::mix(p.text_dim, p.text, h)),
        ButtonLook::Armed => (p.bg_hover.gamma_multiply(h), p.danger, p.danger),
        ButtonLook::Disabled => (Color32::TRANSPARENT, p.border.gamma_multiply(0.45), p.text_dim.gamma_multiply(0.45)),
        ButtonLook::Bordered => (p.bg_hover.gamma_multiply(h), p.border, kit::mix(p.text_dim, p.text, h)),
    };
    painter.rect(r, kit::RADIUS_SM, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let weight = if matches!(look, ButtonLook::Primary | ButtonLook::PrimaryOff) { 500 } else { 450 };
    let font = sans(size, weight);
    let label = truncate(text, r.width() - 12.0, |t| painter.layout_no_wrap(t.to_string(), font.clone(), color).size().x);
    painter.text(r.center(), Align2::CENTER_CENTER, label, font, color);
    if resp.hovered() {
        let off = matches!(look, ButtonLook::Disabled | ButtonLook::PrimaryOff);
        ui.ctx().set_cursor_icon(if off { egui::CursorIcon::NotAllowed } else { egui::CursorIcon::PointingHand });
    }
    resp
}

/// `stamp`: 17/11 08:46, the year only when it is not this one.
fn stamp(ms: i64) -> String {
    use chrono::Datelike;
    let Some(t) = chrono::DateTime::from_timestamp_millis(ms) else { return String::new() };
    let t = t.with_timezone(&chrono::Local);
    let year = if t.year() == chrono::Local::now().year() { String::new() } else { format!("/{:02}", t.year() % 100) };
    format!("{}{year} {}", t.format("%d/%m"), t.format("%H:%M"))
}

/// `since` (app.js): how long ago, in the terms anyone reads it in.
pub fn since(ms: i64) -> String {
    let minutes = (chrono::Utc::now().timestamp_millis() - ms).max(0) as f64 / 60000.0;
    if minutes < 1.0 {
        return tr("just now", "à l'instant").into();
    }
    if minutes < 60.0 {
        return tr(format!("{} min ago", minutes.round()), format!("il y a {} min", minutes.round()));
    }
    let hours = minutes / 60.0;
    if hours < 24.0 {
        return tr(format!("{} h ago", hours.round()), format!("il y a {} h", hours.round()));
    }
    let days = (hours / 24.0).round();
    if days == 1.0 { tr("yesterday", "hier").into() } else { tr(format!("{days} days ago"), format!("il y a {days} jours")) }
}

/// `humanMS` (app.js).
fn human_ms(ms: i64) -> String {
    if ms <= 0 {
        return "—".into();
    }
    if ms < 1000 {
        return format!("{ms} ms");
    }
    if ms < 60_000 {
        return format!("{:.1} s", ms as f64 / 1000.0);
    }
    if ms < 3_600_000 {
        return format!("{} min {:02} s", ms / 60_000, (ms % 60_000) / 1000);
    }
    format!("{} h {:02} min", ms / 3_600_000, (ms % 3_600_000) / 60_000)
}

/// `toLocaleString("fr-FR")`: groups of three, a narrow no-break space
/// between.
fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}
