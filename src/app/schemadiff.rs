//! A dataset's schema on another instance, in the Compare view:
//! the same rows as a code diff — gutter, marks, tints — one per
//! column, its name, « moved » when both sides have it elsewhere, and its
//! type at the end. What is true of the dataset as a whole goes above: a
//! schema that matches on another table is not a match.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Stroke, Vec2, pos2, vec2};

use super::Task;
use super::kit;
use super::sample::col_name;
use super::theme::{Palette, mono, sans};
use crate::dss::is_not_found;
use crate::dss::schema::{DatasetDiff, compare_dataset};
use crate::ui::{Server, failure, within};

/// 6 px, an 11 px line, 7 px, its border.
const HEAD: f32 = 6.0 + 11.0 * 1.45 + 7.0 + 1.0;
/// A row's line: 13 px, 1.55 apart.
const LINE: f32 = 13.0 * 1.55;

pub(crate) struct SchemaDiff {
    pub instance: String,
    read: Option<Task<Result<(DatasetDiff, String), String>>>,
    got: Option<Result<(DatasetDiff, String), String>>,
    /// Saved, renamed or rewritten since: the next press reads again.
    pub stale: bool,
    scroll: Vec2,
}

impl SchemaDiff {
    /// The dataset's settings on both sides.
    pub fn read(server: &Server, ctx: &egui::Context, here: &str, against: &str, project: &str, name: &str) -> SchemaDiff {
        let (s, h, t, p, n) = (server.clone(), here.to_string(), against.to_string(), project.to_string(), name.to_string());
        let read = Task::spawn(ctx, async move {
            let (a, b) = (s.client(&h).map_err(|e| format!("{e:#}"))?, s.client(&t).map_err(|e| format!("{e:#}"))?);
            match within(60, compare_dataset(&a, &b, &p, &n)).await {
                Ok(d) => {
                    let summary = d.summary(&h, &t);
                    Ok((d, summary))
                }
                Err(e) if is_not_found(&e) => Err(tr(format!("dataset {n} cannot be found on {t}"), format!("le dataset {n} est introuvable sur {t}"))),
                Err(e) => Err(failure(&e, format!("{e:#}")).1.said()),
            }
        });
        SchemaDiff { instance: against.into(), read: Some(read), got: None, stale: false, scroll: Vec2::ZERO }
    }

    /// Read, and not about a dataset that has changed since.
    pub fn fresh(&self) -> bool {
        self.got.is_some() && !self.stale
    }

    /// What the footer says of it, once it is known.
    pub fn note(&self) -> Option<(String, bool)> {
        Some(match self.got.as_ref()? {
            Err(_) => (tr(format!("Comparison with {} impossible.", self.instance), format!("Comparaison à {} impossible.", self.instance)), true),
            Ok((d, summary)) => (format!("{summary} · {}.", tr("read-only", "lecture seule")), !d.identical),
        })
    }

    /// The view over `area`; `here` is this instance, `name` the dataset.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, area: Rect, here: &str, name: &str, case: &str) {
        if let Some(got) = self.read.as_mut().and_then(|t| t.ready()) {
            self.got = Some(std::mem::replace(got, Err(String::new())));
            self.read = None;
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, p.bg_panel);
        let (left, w) = (area.left(), area.width());
        let other = &self.instance;
        let note = |top: f32, text: &str, warn: bool| kit::note(&painter, p, left + 14.0, top, w - 28.0, text, warn);
        let (d, _) = match &self.got {
            None => {
                note(area.top() + 12.0, &tr(format!("Reading {name} on {other}…"), format!("Lecture de {name} sur {other}…")), false);
                return;
            }
            Some(Err(e)) => {
                note(area.top() + 12.0, e, true);
                return;
            }
            Some(Ok(got)) => got,
        };
        let mut top = area.top();
        if !d.columns.is_empty() {
            // Which number is which instance, in the panel's chrome.
            let mut job = egui::text::LayoutJob::default();
            for (text, b) in [(tr("Column position: ", "Position de la colonne : "), false), (here, true), (tr(", then ", ", puis "), false), (other.as_str(), true)] {
                let (weight, color) = if b { (550, p.text_dim) } else { (400, p.text_faint) };
                job.append(text, 0.0, egui::TextFormat { font_id: sans(11.0, weight), color, ..Default::default() });
            }
            let g = painter.layout_job(job);
            painter.galley(pos2(left + 14.0, top + 6.0 + (11.0 * 1.45 - g.size().y) / 2.0), g, p.text_faint);
            painter.hline(area.x_range(), top + HEAD - 0.5, Stroke::new(1.0, p.border));
            top += HEAD;
        }
        let region = Rect::from_min_max(pos2(left, top), area.max);
        let rows = painter.with_clip_rect(region.intersect(painter.clip_rect()));
        let mut y = region.top() + 12.0 - self.scroll.y;
        let mut head = vec![];
        if d.here_type != d.there_type {
            head.push(tr(format!("type {} here, {} on {other}", or_q(&d.here_type), or_q(&d.there_type)), format!("type {} ici, {} sur {other}", or_q(&d.here_type), or_q(&d.there_type))));
        }
        if d.here_address != d.there_address {
            head.push(tr(format!("address {} here, {} on {other}", or_q(&d.here_address), or_q(&d.there_address)), format!("adresse {} ici, {} sur {other}", or_q(&d.here_address), or_q(&d.there_address))));
        }
        if !d.note.is_empty() {
            head.push(d.note.clone());
        }
        // The notes are the diff's 14 px in, and theirs on top.
        let note = |top: f32, text: &str, warn: bool| kit::note(&rows, p, left + 14.0, top, w - 28.0, text, warn);
        if !head.is_empty() {
            // A warning note, its parts a line each.
            let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&head.join("\n")), egui::TextFormat { font_id: sans(12.0, 400), color: p.warn, line_height: Some(18.0), extra_letter_spacing: kit::TRACK, ..Default::default() });
            job.wrap.max_width = w - 56.0;
            let g = rows.layout_job(job);
            let h = g.size().y;
            rows.galley(pos2(left + 28.0, y + 12.0), g, p.warn);
            y += 12.0 + h + 12.0;
        }
        if d.columns.is_empty() {
            note(y, tr("No column declared on either side.", "Aucune colonne déclarée d'un côté comme de l'autre."), false);
            return;
        }
        let cw = painter.layout_no_wrap("0".into(), mono(13.0, 400), p.text).size().x;
        let widest = d.columns.iter().map(|c| c.here_pos.max(c.there_pos)).max().unwrap_or(1).max(1);
        let gut = widest.to_string().len() as f32 * cw;
        let x0 = left + 14.0;
        let (name_x, end) = (left + 52.0 + 2.0 * gut, area.right() - 14.0);
        for c in &d.columns {
            let row = Rect::from_min_size(pos2(left, y), vec2(w, LINE));
            y += LINE;
            if row.bottom() < region.top() || row.top() > region.bottom() {
                continue;
            }
            let (tint, mark) = match c.kind.as_str() {
                "+" => (Some(p.ok.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.ok),
                "-" => (Some(p.danger.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.danger),
                "~" => (Some(p.warn.gamma_multiply(0.14)), p.warn),
                _ => (None, p.text_faint),
            };
            if let Some(t) = tint {
                rows.rect_filled(row, 0.0, t);
            }
            let mid = row.center().y;
            let num = |n: usize, right: f32, color| {
                if n > 0 {
                    rows.text(pos2(right, mid), Align2::RIGHT_CENTER, n.to_string(), mono(13.0, 400), color);
                }
            };
            num(c.here_pos, x0 + gut, if c.kind == "+" { kit::mix(p.text_faint, p.ok, 0.7) } else { p.text_faint });
            num(c.there_pos, x0 + 2.0 * gut + 8.0, if c.kind == "-" { kit::mix(p.text_faint, p.danger, 0.7) } else { p.text_faint });
            rows.text(pos2(x0 + 2.0 * gut + 16.0, mid), Align2::LEFT_CENTER, c.kind.trim(), mono(13.0, 400), mark);
            // The type at the end, the name before it, cut if they meet.
            let ty = if c.kind == "~" { format!("{} → {}", or_q(&c.here_type), or_q(&c.there_type)) } else if c.here_type.is_empty() { c.there_type.clone() } else { c.here_type.clone() };
            let tg = rows.layout_no_wrap(ty, mono(13.0, 400), p.text_faint);
            let tw = tg.size().x;
            rows.galley(pos2(end - tw, mid - tg.size().y / 2.0), tg, p.text_faint);
            let moved = c.moved.then(|| rows.layout_no_wrap(tr("moved", "déplacée").into(), sans(11.0, 400), p.warn));
            let room = end - tw - 12.0 - name_x - moved.as_ref().map_or(0.0, |g| 10.0 + g.size().x);
            let font = mono(13.0, 400);
            let shown = super::canvas::truncate(&col_name(&c.name, case), room, |t| rows.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
            let ng = rows.layout_no_wrap(shown, font, p.text);
            let nw = ng.size().x;
            rows.galley(pos2(name_x, mid - ng.size().y / 2.0), ng, p.text);
            if let Some(g) = moved {
                // A flex item of its own: its words at the top of its own
                // 11 px line, not on the row's middle.
                let h = g.size().y;
                rows.galley(pos2(name_x + nw + 10.0, row.top() + (11.0 * 1.55 - h) / 2.0), g, p.warn);
            }
        }
        let content = y + self.scroll.y - region.top() + 12.0;
        if ui.rect_contains_pointer(region) {
            self.scroll.y -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll.y = self.scroll.y.clamp(0.0, (content - region.height()).max(0.0));
    }
}

fn or_q(s: &str) -> &str {
    if s.is_empty() { "?" } else { s }
}
