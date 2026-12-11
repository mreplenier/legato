//! A recipe laid beside the editor, to read and to copy from, as
//! reference.js has it: code that cannot be typed in — coloured, numbered,
//! searchable, with a selection that copies — while the editor stays the one
//! place DSS is written to. It stays put while the seat's occupant changes:
//! its right edge is the seat's left edge, wherever that is.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Stroke, pos2, vec2};

use super::Task;
use super::code::CodeField;
use super::kit;
use super::motion::{self, Look};
use super::theme::{Palette, sans};
use crate::ui::Server;
use crate::ui::recipes::RecipeResponse;

pub struct Reference {
    pub instance: String,
    pub project: String,
    pub name: String,
    kind: String,
    read: Task<Result<RecipeResponse, String>>,
    field: Option<CodeField>,
    find: super::find::Find,
    note: (String, bool),
    /// When it opened, for `morph-open`.
    since: f64,
    /// Its right edge moving to the seat's: from where, to where, since when.
    right: (f32, f32, f64),
}

/// What the reference asks of the flow.
pub enum Ask {
    Close,
    /// "Edit": this recipe into the editor, the editor's beside.
    Swap,
}

impl Reference {
    /// `openReference`: read from `project`, the previous one on screen until
    /// this one arrives — an empty pane in between would flash on every swap.
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str, name: &str, kind: &str, was: Option<Reference>) -> Reference {
        let now = ctx.input(|i| i.time);
        let read = read(server, ctx, instance, project, name);
        match was {
            Some(r) => Reference { instance: instance.into(), project: project.into(), name: name.into(), kind: kind.into(), read, note: (tr("Reading…", "Lecture…").into(), false), ..r },
            None => Reference {
                instance: instance.into(),
                project: project.into(),
                name: name.into(),
                kind: kind.into(),
                read,
                field: None,
                find: Default::default(),
                note: (tr("Reading…", "Lecture…").into(), false),
                since: now,
                right: (f32::NAN, 0.0, now),
            },
        }
    }

    /// `refreshReference`: the same recipe, read again.
    fn refresh(&mut self, server: &Server, ctx: &egui::Context) {
        self.read = read(server, ctx, &self.instance, &self.project, &self.name);
        self.note = (tr("Reading…", "Lecture…").into(), false);
    }

    /// `.reference` against `seat`, the seat's width with its edges (0 when
    /// empty); `project` is the flow's, against which another one's is said.
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, full: Rect, seat: f32, project: &str) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        if let Some(got) = self.read.ready() {
            match std::mem::replace(got, Err(String::new())) {
                Ok(r) => {
                    let mut field = CodeField::new(r.payload.clone(), true);
                    field.focus = false;
                    self.field = Some(field);
                    self.kind = if r.r#type.is_empty() { "recipe".into() } else { r.r#type.clone() };
                    // Another project's recipe says where it is from.
                    let from = if self.project != project { format!("{} · ", self.project) } else { String::new() };
                    let at = chrono::Local::now().format("%H:%M");
                    self.note = (tr(format!("{from}read at {at} · read-only"), format!("{from}lue à {at} · lecture seule")), false);
                }
                Err(e) if !e.is_empty() => {
                    self.field = None;
                    self.note = (e, true);
                }
                Err(_) => {}
            }
        }

        let rect = self.rect(ui, full, seat, now);
        // `morph-open`: in from 14 px to the right, over --dur-morph.
        let t = kit::progress(ui, now, self.since, 0.0, kit::DUR_MORPH, kit::ease_morph);
        let pic = motion::begin(ui, Look { opacity: t, shift: vec2(14.0 * (1.0 - t), 0.0), clip: None, blur: motion::into(t) });
        let asked = self.panel(ui, server, p, rect);
        super::slot::reference_grip(ui, p, server, rect, full);
        motion::end(ui, pic);
        asked
    }

    /// Where it is: 10 px left of the seat (`--ref-r`), its right edge
    /// moving there over --dur; as wide as 34 % of the window, 520 at most,
    /// or as pulled by hand (`slot`), 280 at least, never leaving the flow
    /// less than 360.
    pub fn rect(&mut self, ui: &egui::Ui, full: Rect, seat: f32, now: f64) -> Rect {
        let to = seat.max(10.0);
        if self.right.0.is_nan() {
            self.right = (to, to, now);
        } else if (to - self.right.1).abs() > 0.5 {
            let at = self.right_at(ui, now);
            self.right = (at, to, now);
        }
        let r = self.right_at(ui, now);
        let w = super::slot::REFERENCE.get((full.width() * 0.34).min(520.0)).min(full.width() - r - 360.0).max(280.0);
        Rect::from_min_max(pos2(full.right() - r - w, full.top() + 57.0), pos2(full.right() - r, full.bottom() - 10.0))
    }

    fn right_at(&self, ui: &egui::Ui, now: f64) -> f32 {
        let (from, to, since) = self.right;
        kit::mix_f(from, to, kit::progress(ui, now, since, 0.0, kit::dur(), kit::ease))
    }

    fn panel(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, panel: Rect) -> Option<Ask> {
        let painter = ui.painter_at(panel.expand(40.0));
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.make_persistent_id("reference"), egui::Sense::click_and_drag());
        let mut asked = None;

        // `.editor-head`: the badge, the name, Edit and the two buttons,
        // shrunk as flex shrinks them when the name is long: the name and the
        // icons give way in proportion, the button keeps its word.
        let inner = Rect::from_min_max(panel.min + vec2(1.0 + 12.0, 1.0 + 10.0), pos2(panel.right() - 1.0 - 10.0, panel.bottom()));
        let badge = kit::Badge { text: self.kind.clone(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let badge_w = badge.width(&painter);
        let edit = tr("Edit", "Éditer");
        let swap_w = kit::tiny_width(&painter, p, edit);
        let font = sans(13.0, 550);
        let measure = |t: &str| {
            let mut job = egui::text::LayoutJob::single_section(t.into(), egui::TextFormat { font_id: font.clone(), extra_letter_spacing: -0.13, ..Default::default() });
            job.wrap.max_width = f32::INFINITY;
            painter.layout_job(job).size().x
        };
        let room = inner.width() - badge_w - swap_w - 4.0 * 9.0;
        let name_w = measure(&self.name);
        let chunks = soft_chunks(&self.name);
        let name_min = chunks.iter().map(|c| measure(c)).fold(0.0, f32::max);
        let over = (name_w + 48.0 - room).max(0.0);
        let mut shown_w = name_w - over * name_w / (name_w + 48.0);
        let mut icon = 24.0 - over * 24.0 / (name_w + 48.0);
        if shown_w < name_min {
            shown_w = name_min;
            icon = ((room - name_min) / 2.0).max(12.0);
        }
        let lines = wrap_chunks(&chunks, shown_w, &measure);
        let name_h = lines.len() as f32 * 13.0 * 1.45;
        let head_h = name_h.max(24.0);
        let mid = inner.top() + head_h / 2.0;
        badge.paint(&painter, pos2(inner.left(), mid), 1.0);
        let nx = inner.left() + badge_w + 9.0;
        for (k, line) in lines.iter().enumerate() {
            let mut job = egui::text::LayoutJob::single_section(line.clone(), egui::TextFormat { font_id: font.clone(), color: p.text, extra_letter_spacing: -0.13, ..Default::default() });
            job.wrap.max_width = f32::INFINITY;
            let g = painter.layout_job(job);
            painter.galley(pos2(nx, mid - name_h / 2.0 + k as f32 * 13.0 * 1.45 + (13.0 * 1.45 - g.size().y) / 2.0), g, p.text);
        }
        let close = Rect::from_min_size(pos2(inner.right() - icon, mid - 12.0), vec2(icon, 24.0));
        let refresh = close.translate(vec2(-icon - 9.0, 0.0));
        let swap = Rect::from_min_size(pos2(refresh.left() - 9.0 - swap_w, mid - 10.0), vec2(swap_w, 20.0));
        if self.field.is_some() && kit::tiny(ui, &painter, p, swap, ui.make_persistent_id("ref-swap"), edit, false) {
            asked = Some(Ask::Swap);
        } else if self.field.is_none() {
            painter.text(swap.center(), Align2::CENTER_CENTER, edit, sans(12.0, 450), p.text_faint);
        }
        if super::editor::icon_button(ui, &painter, p, refresh, "ref-refresh", |pt, c, k| {
            // The page's arc and its arrow head.
            let pts: Vec<egui::Pos2> = (0..=20).map(|i| {
                let a = (i as f32 / 20.0) * 1.62 * std::f32::consts::PI;
                k + vec2(4.0 * a.cos(), 4.0 * a.sin())
            }).collect();
            pt.add(egui::Shape::line(pts, Stroke::new(1.3, c)));
            pt.add(egui::Shape::line(vec![k + vec2(4.0, -4.2), k + vec2(4.0, -1.8), k + vec2(1.6, -1.8)], Stroke::new(1.3, c)));
        }) {
            self.refresh(server, ui.ctx());
        }
        if super::editor::icon_button(ui, &painter, p, close, "ref-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            asked = Some(Ask::Close);
        }
        let head_b = inner.top() + head_h + 10.0;
        painter.hline(panel.x_range(), head_b + 0.5, Stroke::new(1.0, p.border));

        // `.editor-foot`: the note alone.
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let g = super::sample::wrapped(&painter, self.note.0.clone(), sans(12.0, 400), note_color, panel.width() - 2.0 - 20.0, 12.0 * 1.4);
        let foot_top = panel.bottom() - 1.0 - 9.0 - g.size().y - 9.0;
        painter.hline(panel.x_range(), foot_top - 0.5, Stroke::new(1.0, p.border));
        painter.galley(pos2(panel.left() + 1.0 + 10.0, foot_top + 9.0), g, note_color);

        let area = Rect::from_min_max(pos2(panel.left() + 1.0, head_b + 1.0), pos2(panel.right() - 1.0, foot_top - 1.0));
        if let Some(field) = &mut self.field {
            ui.push_id("reference-code", |ui| {
                let out = field.ui(ui, p, area, &self.kind);
                self.find.ui(ui, p, field, area, out.focused);
            });
        }
        asked
    }
}

fn read(server: &Server, ctx: &egui::Context, instance: &str, project: &str, name: &str) -> Task<Result<RecipeResponse, String>> {
    let (s, i, p, n) = (server.clone(), instance.to_string(), project.to_string(), name.to_string());
    Task::spawn(ctx, async move {
        let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
        s.recipe(&client, &p, &n).await.map_err(|e| format!("{e:#}"))
    })
}

/// `softBreak`: a name cut after each `_ . - /`, where it may wrap.
fn soft_chunks(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in name.chars() {
        out.last_mut().unwrap().push(c);
        if matches!(c, '_' | '.' | '-' | '/') {
            out.push(String::new());
        }
    }
    out.retain(|c| !c.is_empty());
    out
}

/// The chunks put on lines no wider than `w`, as many to a line as fit.
fn wrap_chunks(chunks: &[String], w: f32, measure: &impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for c in chunks {
        match lines.last_mut() {
            Some(l) if measure(&format!("{l}{c}")) <= w + 0.5 => l.push_str(c),
            _ => lines.push(c.clone()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_wrap_after_their_separators() {
        assert_eq!(soft_chunks("compute_contrats_enrichis"), ["compute_", "contrats_", "enrichis"]);
        let w = |t: &str| t.len() as f32;
        assert_eq!(wrap_chunks(&soft_chunks("compute_contrats_enrichis"), 17.0, &w), ["compute_contrats_", "enrichis"]);
    }
}
