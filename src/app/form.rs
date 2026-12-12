//! The settings form both panels share:
//! a section's legend, a field's label, the name with its own button,
//! a hint, and the description with the tags under it.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::kit;
use super::theme::{Palette, mono, sans};

/// `line-height: 1.45` at 12 px.
pub const LINE: f32 = 12.0 * 1.45;

/// Small capitals, and a count beside them.
pub fn legend(painter: &egui::Painter, p: &Palette, x: f32, y: f32, text: &str, count: &str) {
    legend_in(painter, x, y, text, count, p.text_dim, p.text_faint);
}

/// `legend` in other colours: a reused output's is faint.
pub fn legend_in(painter: &egui::Painter, x: f32, y: f32, text: &str, count: &str, color: egui::Color32, faint: egui::Color32) {
    let mut job = egui::text::LayoutJob::default();
    job.append(&text.to_uppercase(), 0.0, egui::TextFormat { font_id: sans(12.0, 550), color, extra_letter_spacing: 12.0 * 0.02, ..Default::default() });
    if !count.is_empty() {
        job.append(&format!(" {count}"), 0.0, egui::TextFormat { font_id: sans(12.0, 450), color: faint, extra_letter_spacing: 12.0 * 0.02, ..Default::default() });
    }
    painter.galley(pos2(x, y + (LINE - 12.0 * 1.2) / 2.0), painter.layout_job(job), color);
}

/// A field's label.
pub fn label(painter: &egui::Painter, p: &Palette, x: f32, y: f32, text: &str) {
    painter.text(pos2(x, y + LINE / 2.0), Align2::LEFT_CENTER, text, sans(12.0, 450), p.text_dim);
}

/// A hint at `y`, wrapping; answers its height.
pub fn hint(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, text: &str, warn: bool) -> f32 {
    let color = if warn { p.warn } else { p.text_faint };
    let g = super::sample::wrapped(painter, text.into(), sans(12.0, 400), color, w, LINE);
    let h = g.size().y;
    painter.galley(pos2(x, y), g, color);
    h
}

/// The name and its button, which is its own because a rename is not a
/// save; answers where the field ends and whether a rename was asked —
/// by the button or by Enter.
#[allow(clippy::too_many_arguments)]
pub fn name_row(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, name: &mut String, editable: bool, id: &str) -> (f32, bool) {
    let label = tr("Rename", "Renommer");
    let tiny = kit::tiny_width(painter, p, label);
    let field = Rect::from_min_size(pos2(x, y), vec2(w - 6.0 - tiny, 29.0));
    let resp = kit::input(ui, painter, p, field, ui.make_persistent_id(id), name, "", mono(12.0, 400), vec2(10.0, 0.0), editable, None);
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let rename = Rect::from_min_size(pos2(field.right() + 6.0, field.center().y - 10.0), vec2(tiny, 20.0));
    let clicked = kit::tiny(ui, painter, p, rename, ui.make_persistent_id((id, "rename")), label, false);
    (field.bottom(), clicked || enter)
}

/// The description, two lines of it that pull taller, then the tags and
/// their chips; answers where they end.
#[allow(clippy::too_many_arguments)]
pub fn describe(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, x: f32, mut y: f32, w: f32, desc: &mut String, desc_h: &mut f32, tags: &mut String, editable: bool, placeholder: &str, id: &str) -> f32 {
    // The field has 9 px of padding either side and lines 1.45 apart,
    // so it is its 46 px
    // least height with the words against its top.
    let field = Rect::from_min_size(pos2(x, y), vec2(w, *desc_h));
    kit::input(ui, painter, p, field, ui.make_persistent_id((id, "desc")), desc, placeholder, sans(13.0, 400), vec2(10.0, 1.0), editable, Some(13.0 * 1.45));
    // The grip in the corner, for a vertical resize: two strokes and
    // their light edge, in either scheme.
    let (dark, light) = if p.dark { (egui::Color32::from_gray(0x0a), egui::Color32::from_gray(0xa3)) } else { (egui::Color32::from_gray(0x66), egui::Color32::WHITE) };
    // Pixel by pixel, in a mesh: a feathered 1 px rectangle draws nothing.
    let mut mesh = egui::Mesh::default();
    let corner = pos2(field.right().round(), (field.bottom() - 0.5).round());
    for (len, from) in [(7, 9.0), (3, 5.0)] {
        for k in 0..len {
            let at = corner + vec2(-4.0 - k as f32, k as f32 - from);
            mesh.add_colored_rect(Rect::from_min_size(at, vec2(1.0, 1.0)), dark);
            if k > 0 {
                mesh.add_colored_rect(Rect::from_min_size(at + vec2(1.0, 0.0), vec2(1.0, 1.0)), light);
            }
        }
    }
    painter.add(mesh);
    let grip = ui.interact(Rect::from_min_max(field.max - vec2(12.0, 12.0), field.max), ui.make_persistent_id((id, "grip")), Sense::drag());
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    *desc_h = (*desc_h + grip.drag_delta().y).max(46.0);
    y = field.bottom() + 11.0;
    label(painter, p, x, y, "Tags");
    y += LINE + 5.0;
    let row = Rect::from_min_size(pos2(x, y), vec2(w, 29.0));
    kit::input(ui, painter, p, row, ui.make_persistent_id((id, "tags")), tags, tr("comma-separated", "séparés par des virgules"), sans(13.0, 400), vec2(10.0, 0.0), editable, None);
    y = row.bottom();
    // A pill per tag, wrapping; none, and no room taken.
    let list = split_tags(tags);
    if list.is_empty() {
        return y;
    }
    y += 5.0;
    let mut cx = x;
    for t in list {
        let g = painter.layout_no_wrap(t, sans(12.0, 400), p.text_dim);
        let cw = 1.0 + 7.0 + g.size().x + 7.0 + 1.0;
        if cx > x && cx + cw > x + w {
            cx = x;
            y += LINE + 4.0 + 4.0;
        }
        let chip = Rect::from_min_size(pos2(cx, y), vec2(cw, LINE + 4.0));
        painter.rect_stroke(chip, chip.height() / 2.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        painter.galley(chip.center() - g.size() / 2.0, g, p.text_dim);
        cx += cw + 4.0;
    }
    y + LINE + 4.0
}

/// Comma separated, blanks dropped.
pub fn split_tags(tags: &str) -> Vec<String> {
    tags.split(',').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()
}

/// A segmented control in a panel: equal columns, as wide as the widest word and 2 px
/// either side of it or splitting `width` (a section's whole width), 24 px
/// buttons, the pressed one in the accent, the
/// others' hover coming in over `DUR`. Answers the button clicked.
pub fn seg(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, at: egui::Pos2, id: egui::Id, labels: &[&str], pressed: usize, width: Option<f32>) -> Option<usize> {
    let font = sans(12.0, 500);
    let n = labels.len() as f32;
    let col = match width {
        Some(w) => (w - 6.0 - (n - 1.0) * 2.0) / n,
        None => labels.iter().map(|v| painter.layout_no_wrap(v.to_string(), font.clone(), p.text).size().x + 4.0).fold(0.0, f32::max),
    };
    let seg = Rect::from_min_size(at, vec2(1.0 + 2.0 + n * col + (n - 1.0) * 2.0 + 2.0 + 1.0, 30.0));
    painter.rect(seg, kit::RADIUS, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let mut clicked = None;
    for (k, v) in labels.iter().enumerate() {
        let r = Rect::from_min_size(pos2(seg.left() + 3.0 + k as f32 * (col + 2.0), seg.top() + 3.0), vec2(col, 24.0));
        let bid = id.with(k);
        let resp = ui.interact(r, bid, Sense::click());
        let hover = kit::fade(ui, bid, resp.hovered());
        let (fill, c) = if pressed == k { (p.accent_soft, p.accent) } else { (p.bg_hover.gamma_multiply(hover), kit::mix(p.text_dim, p.text, hover)) };
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        painter.rect_filled(r, kit::RADIUS - 3.0, fill);
        painter.text(r.center(), Align2::CENTER_CENTER, *v, font.clone(), c);
        if resp.clicked() {
            clicked = Some(k);
        }
    }
    clicked
}
