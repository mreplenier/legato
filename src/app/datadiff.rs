//! A dataset's rows read on another instance too, in the Data view, as
//! one row per difference, a changed
//! cell holding both values — this instance's above, struck — a row read on
//! one side only in that side's colour, and the key they are matched by,
//! which can be another column.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use super::Task;
use super::kit::{self, Entry};
use super::sample::{clip_chars, col_name, wrapped};
use super::theme::{Palette, mono, sans};
use crate::dss::data::SampleColumn;
use crate::dss::datadiff::RowDiff;
use crate::dss::rowfilter::FilterTerm;
use crate::dss::tablesql::ReadSpec;
use crate::ui::Server;
use crate::ui::rows::DataDiffResponse;

/// A row's line: 12 px, 1.45 apart.
const LINE: f32 = 12.0 * 1.45;
/// A cell's content at most.
const CELL_MAX: f32 = 360.0;

pub(crate) struct DataDiff {
    pub instance: String,
    key: String,
    reading: Option<Task<Result<DataDiffResponse, String>>>,
    got: Option<Result<DataDiffResponse, String>>,
    scroll: Vec2,
    /// The key's list, under its select.
    list: Option<Pos2>,
}

/// What the view asks of the rows.
pub(crate) enum Ask {
    Back,
    /// The comparison again, by another key.
    Key(String),
}

/// `KIND`: a row's mark, and what it says.
fn mark(kind: &str) -> &str {
    match kind {
        "changed" => "≠",
        "here" => tr("here", "ici"),
        "there" => tr("there", "là-bas"),
        "unknown" => "?",
        _ => kind,
    }
}

impl DataDiff {
    /// The rows the filter passes, on both instances.
    #[allow(clippy::too_many_arguments)]
    pub fn open(server: &Server, ctx: &egui::Context, here: &str, against: &str, project: &str, name: &str, filter: &[FilterTerm], key: &str) -> DataDiff {
        let (s, h, t, p, n, k) = (server.clone(), here.to_string(), against.to_string(), project.to_string(), name.to_string(), key.to_string());
        let spec = ReadSpec { filter: filter.to_vec(), ..Default::default() };
        let task = Task::spawn(ctx, async move {
            let (here, there) = (s.client(&h).map_err(|e| format!("{e:#}"))?, s.client(&t).map_err(|e| format!("{e:#}"))?);
            s.data_diff(&here, &there, &p, &n, spec, k).await.map_err(|e| e.said())
        });
        DataDiff { instance: against.into(), key: key.into(), reading: Some(task), got: None, scroll: Vec2::ZERO, list: None }
    }

    /// Escape: the key's list, else the view itself — not while it reads.
    pub fn escape(&mut self) -> Option<bool> {
        if self.list.take().is_some() {
            return Some(true);
        }
        self.reading.is_none().then_some(false)
    }

    /// The view over `area`; answers what it asks, and the footer's note
    /// once the comparison is known.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, area: Rect, all: &[SampleColumn], case: &str) -> (Option<Ask>, Option<(String, bool)>) {
        let mut note = None;
        if let Some(task) = &mut self.reading
            && let Some(got) = task.ready()
        {
            let got = std::mem::replace(got, Err(String::new()));
            self.reading = None;
            note = Some(match &got {
                Ok(d) => (format!("{} · {}.", tr("Read-only", "Lecture seule"), d.summary), d.diff.changed + d.diff.here_only + d.diff.there_only > 0),
                Err(_) => (tr("Comparison impossible.", "Comparaison impossible.").into(), true),
            });
            if let Ok(d) = &got {
                self.key = d.diff.key.clone();
            }
            self.got = Some(got);
        }
        let painter = ui.painter_at(area);
        let (left, w) = (area.left(), area.width());
        let mut asked = None;

        // What is compared, the key and the way back.
        let head = match &self.got {
            None => tr(format!("Comparison with {}…", self.instance), format!("Comparaison à {}…", self.instance)),
            Some(Err(_)) => tr(format!("Comparison with {}", self.instance), format!("Comparaison à {}", self.instance)),
            Some(Ok(d)) => format!("{} ↔ {} · {}", d.here, d.there, d.summary),
        };
        let back_w = kit::tiny_width(&painter, p, tr("← Rows", "← Lignes"));
        let mut options: Vec<String> = all.iter().map(|c| col_name(&c.name, case)).collect();
        if self.key.is_empty() {
            options.insert(0, "—".into());
        }
        let key_w = (kit::select_width(&painter, p, &options.iter().map(String::as_str).collect::<Vec<_>>(), 4.0)).min(160.0);
        let key_word = painter.layout_no_wrap(tr("key", "clé").into(), sans(11.0, 400), p.text_faint);
        let pick_w = if self.reading.is_some() { 0.0 } else { key_word.size().x + 4.0 + key_w + 4.0 };
        let tools = pick_w + back_w;
        let g = wrapped(&painter, head, sans(12.0, 400), p.text_dim, w - 28.0 - 8.0 - tools, LINE);
        let head_h = (8.0 + (g.rows.len() as f32 * LINE).max(22.0)).max(33.0);
        painter.galley(pos2(left + 14.0, area.top() + (head_h - g.size().y) / 2.0), g, p.text_dim);
        painter.hline(area.x_range(), area.top() + head_h + 0.5, Stroke::new(1.0, p.border));
        let mid = area.top() + head_h / 2.0;
        let mut x = area.right() - 14.0 - tools;
        if pick_w > 0.0 {
            let size = key_word.size();
            painter.galley(pos2(x, mid - size.y / 2.0), key_word, p.text_faint);
            x += size.x + 4.0;
            let r = Rect::from_min_size(pos2(x, mid - 11.0), vec2(key_w, 22.0));
            let shown = if self.key.is_empty() { "—".to_string() } else { col_name(&self.key, case) };
            if kit::select(ui, &painter, p, r, ui.make_persistent_id("dd-key"), &shown, 4.0).clicked() {
                self.list = Some(r.left_bottom() + vec2(0.0, 4.0));
            }
            x = r.right() + 4.0;
        }
        let back = Rect::from_min_size(pos2(x, mid - 10.0), vec2(back_w, 20.0));
        if kit::tiny(ui, &painter, p, back, ui.make_persistent_id("dd-back"), tr("← Rows", "← Lignes"), false) {
            asked = Some(Ask::Back);
        }
        if let Some(at) = self.list {
            let entries: Vec<Entry> = all.iter().map(|c| Entry::Item { label: col_name(&c.name, case), hint: if c.name == self.key { "✓".into() } else { String::new() }, disabled: false }).collect();
            if let Some(picked) = kit::menu(ui, p, ui.make_persistent_id("dd-key-list"), at, &entries) {
                self.list = None;
                if let Some(i) = picked.filter(|&i| all[i].name != self.key) {
                    asked = Some(Ask::Key(all[i].name.clone()));
                }
            }
        }
        let y = area.top() + head_h + 1.0;

        match &self.got {
            None => {
                kit::note(&painter, p, left, y, w, tr("Reading the same rows on both sides, then looking on the other side for those read on one side only.", "Lecture des mêmes lignes des deux côtés, puis recherche de l'autre côté de celles qui ne sont lues que d'un seul."), false);
            }
            Some(Err(e)) => {
                kit::note(&painter, p, left, y, w, e, true);
            }
            Some(Ok(d)) => {
                let mut notes = d.notes.clone();
                if !d.diff.only_here.is_empty() {
                    let only = d.diff.only_here.iter().map(|c| col_name(c, case)).collect::<Vec<_>>().join(", "); notes.push(tr(format!("Columns only on {}, not compared: {only}.", d.here), format!("Colonnes seulement sur {}, non comparées : {only}.", d.here)));
                }
                if !d.diff.only_there.is_empty() {
                    let only = d.diff.only_there.iter().map(|c| col_name(c, case)).collect::<Vec<_>>().join(", "); notes.push(tr(format!("Columns only on {}, not compared: {only}.", d.there), format!("Colonnes seulement sur {}, non comparées : {only}.", d.there)));
                }
                for (who, src) in [(&d.here, &d.sources[0]), (&d.there, &d.sources[1])] {
                    if !src.fallback.is_empty() {
                        notes.push(tr(format!("{who}: read through DSS — {}.", src.fallback), format!("{who} : lu par DSS — {}.", src.fallback)));
                    }
                }
                // The legend and the notes at the foot, the table between.
                let notes: Vec<_> = notes.into_iter().map(|t| wrapped(&painter, kit::unbreakable(&t), sans(12.0, 400), p.text_faint, w - 42.0, LINE)).collect();
                let notes_h = if notes.is_empty() { 0.0 } else { 1.0 + 8.0 + notes.iter().map(|g| g.size().y).sum::<f32>() + 10.0 };
                let legend_h = 1.0 + 6.0 + 11.0 * 1.45 + 6.0;
                let top_of_foot = if d.diff.rows.is_empty() {
                    kit::note(&painter, p, left, y, w, tr("The rows read are identical on both sides.", "Les lignes lues sont identiques des deux côtés."), false)
                } else {
                    let frame = Rect::from_min_max(pos2(left, y), pos2(area.right(), (area.bottom() - legend_h - notes_h).max(y)));
                    table(ui, &painter, p, frame, d, case, &mut self.scroll);
                    frame.bottom()
                };
                legend(&painter, p, left, top_of_foot, w, &d.here, &d.there);
                let mut ny = top_of_foot + legend_h;
                if !notes.is_empty() {
                    painter.hline(area.x_range(), ny + 0.5, Stroke::new(1.0, p.border));
                    ny += 1.0 + 8.0;
                    for g in notes {
                        painter.text(pos2(left + 21.0, ny + LINE / 2.0), Align2::CENTER_CENTER, "•", sans(12.0, 400), p.text_faint);
                        let gh = g.size().y;
                        painter.galley(pos2(left + 28.0, ny), g, p.text_faint);
                        ny += gh;
                    }
                }
            }
        }
        (asked, note)
    }

}

/// A row's value in a column: this side's, or the other's when it has none.
fn value(r: &RowDiff, j: usize) -> &str {
    if r.here.is_empty() { &r.there } else { &r.here }.get(j).map_or("", String::as_str)
}

/// The header and the marks stay put while it scrolls.
#[allow(clippy::too_many_arguments)]
fn table(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, view: Rect, d: &DataDiffResponse, case: &str, scroll: &mut Vec2) {
    let cols = &d.diff.columns;
    let kj = cols.iter().position(|c| *c == d.diff.key);
    let cw = painter.layout_no_wrap("0".into(), mono(12.0, 400), p.text).size().x;
    let names: Vec<String> = cols.iter().map(|c| col_name(c, case)).collect();
    let chars = |v: &str| v.split('\n').map(|l| l.chars().count()).max().unwrap_or(0);
    // The table sizes its columns on their words, the spacing
    // between letters included.
    let track = |n: usize| kit::TRACK * n as f32;
    let lines = |v: &str| v.split('\n').count();
    let widths: Vec<f32> = (0..cols.len())
        .map(|j| {
            let head = painter.layout_no_wrap(names[j].clone(), sans(12.0, 550), p.text).size().x + track(names[j].chars().count());
            let widest = d.diff.rows.iter().map(|r| if r.changed.contains(&j) { chars(&r.here[j]).max(chars(&r.there[j])) } else { chars(value(r, j)) }).max().unwrap_or(0);
            head.max((widest as f32 * (cw + kit::TRACK)).min(CELL_MAX)) + 20.0
        })
        .collect();
    let mark_w = d.diff.rows.iter().map(|r| painter.layout_no_wrap(mark(&r.kind).into(), sans(12.0, 400), p.text).size().x + track(mark(&r.kind).chars().count())).fold(0.0, f32::max) + 20.0;
    let header_h = 4.0 + LINE + 4.0 + 1.0;
    let heights: Vec<f32> = d
        .diff
        .rows
        .iter()
        .map(|r| {
            let n = (0..cols.len()).map(|j| if r.changed.contains(&j) { lines(&r.here[j]) + lines(&r.there[j]) } else { lines(value(r, j)) }).max().unwrap_or(1);
            8.0 + LINE * n as f32 + 1.0
        })
        .collect();
    let content = vec2(mark_w + widths.iter().sum::<f32>(), header_h + heights.iter().sum::<f32>());
    if ui.rect_contains_pointer(view) {
        *scroll -= ui.input(|i| i.smooth_scroll_delta);
    }
    scroll.x = scroll.x.clamp(0.0, (content.x - view.width()).max(0.0));
    scroll.y = scroll.y.clamp(0.0, (content.y - view.height()).max(0.0));
    let (sx, sy) = (scroll.x, scroll.y);
    ui.interact(view, ui.make_persistent_id("dd-table"), Sense::hover());

    let body = Rect::from_min_max(pos2(view.left() + mark_w, view.top() + header_h), view.max);
    let cells = painter.with_clip_rect(body.intersect(painter.clip_rect()));
    let marks = painter.with_clip_rect(Rect::from_min_max(pos2(view.left(), body.top()), pos2(body.left(), view.bottom())).intersect(painter.clip_rect()));
    let heads = painter.with_clip_rect(Rect::from_min_max(pos2(body.left(), view.top()), pos2(view.right(), body.top())).intersect(painter.clip_rect()));
    let (del, add) = (p.danger.gamma_multiply(if p.dark { 0.22 } else { 0.13 }), p.ok.gamma_multiply(if p.dark { 0.22 } else { 0.13 }));
    let mut y = body.top() - sy;
    for (r, &h) in d.diff.rows.iter().zip(&heights) {
        if y > view.bottom() {
            break;
        }
        if y + h >= body.top() {
            let ground = match r.kind.as_str() {
                "here" => Some(del),
                "there" => Some(add),
                _ => None,
            };
            let faint = r.kind == "unknown";
            let mut x = body.left() - sx;
            for j in 0..cols.len() {
                let cell = Rect::from_min_size(pos2(x, y), vec2(widths[j], h));
                x += widths[j];
                if cell.right() < body.left() || cell.left() > view.right() {
                    continue;
                }
                let at = pos2(cell.left() + 10.0, cell.top() + 4.0);
                let key = Some(j) == kj;
                let font = mono(12.0, if key { 550 } else { 400 });
                if r.kind == "changed" && r.changed.contains(&j) {
                    // Both values, this side's struck.
                    cells.rect_filled(cell, 0.0, p.warn.gamma_multiply(0.08));
                    let a = clip(&r.here[j], cw);
                    let g = cells.layout(a, font.clone(), p.danger, f32::INFINITY);
                    let ga = g.size();
                    cells.galley(at, g, p.danger);
                    for k in 0..lines(&r.here[j]) {
                        let ly = at.y + LINE * k as f32 + LINE * 0.55;
                        let lw = cells.layout_no_wrap(r.here[j].split('\n').nth(k).unwrap_or("").to_string(), font.clone(), p.danger).size().x.min(ga.x);
                        cells.hline(at.x..=(at.x + lw), ly, Stroke::new(1.0, p.danger.gamma_multiply(0.5)));
                    }
                    cells.text(at + vec2(0.0, LINE * lines(&r.here[j]) as f32), Align2::LEFT_TOP, clip(&r.there[j], cw), font, p.ok);
                } else {
                    if let Some(c) = ground {
                        cells.rect_filled(cell, 0.0, c);
                    }
                    let v = value(r, j);
                    if v.is_empty() {
                        cells.rect_filled(cell, 0.0, p.text_faint.gamma_multiply(0.07));
                    }
                    let color = if faint { p.text_faint } else { p.text };
                    cells.text(at, Align2::LEFT_TOP, clip(v, cw), font, color);
                }
                cells.hline(cell.x_range(), cell.bottom() - 0.5, Stroke::new(1.0, p.border));
            }
            // The mark, sticky at the left.
            let m = Rect::from_min_size(pos2(view.left(), y), vec2(mark_w, h));
            marks.rect_filled(m, 0.0, p.bg_panel);
            marks.text(pos2(m.center().x, y + 4.0 + LINE / 2.0), Align2::CENTER_CENTER, mark(&r.kind), sans(12.0, 400), if faint { p.text_faint } else { p.text_dim });
            marks.hline(m.x_range(), m.bottom() - 0.5, Stroke::new(1.0, p.border));
        }
        y += h;
    }
    let header = Rect::from_min_size(view.min, vec2(view.width(), header_h));
    heads.rect_filled(header, 0.0, p.bg_elevated);
    let mut x = body.left() - sx;
    for j in 0..cols.len() {
        let th = Rect::from_min_size(pos2(x, view.top()), vec2(widths[j], header_h));
        x += widths[j];
        heads.text(pos2(th.left() + 10.0, th.top() + 4.0 + LINE / 2.0), Align2::LEFT_CENTER, &names[j], sans(12.0, 550), p.text);
        heads.hline(th.x_range(), th.bottom() - 0.5, Stroke::new(1.0, p.border));
    }
    let corner = Rect::from_min_size(view.min, vec2(mark_w, header_h));
    painter.rect_filled(corner, 0.0, p.bg_elevated);
    painter.hline(corner.x_range(), corner.bottom() - 0.5, Stroke::new(1.0, p.border));
}

/// A cell's lines cut to its max width, `cw` a character's, as
/// `text-overflow: ellipsis` has them.
fn clip(v: &str, cw: f32) -> String {
    v.split('\n').map(|l| clip_chars(l, (CELL_MAX / cw) as usize)).collect::<Vec<_>>().join("\n")
}

/// Each side's colour, then what the marks say.
fn legend(painter: &egui::Painter, p: &Palette, left: f32, top: f32, w: f32, here: &str, there: &str) {
    painter.hline(left..=(left + w), top + 0.5, Stroke::new(1.0, p.border));
    let font = sans(11.0, 400);
    let mid = top + 1.0 + 6.0 + 11.0 * 1.45 / 2.0;
    let mut x = left + 14.0;
    for (who, c) in [(here, p.danger), (there, p.ok)] {
        // "■ ", drawn: the square sits on the words' baseline.
        painter.rect_filled(Rect::from_min_size(pos2(x + 1.0, mid - 3.5), vec2(7.0, 7.0)), 0.0, c);
        let g = painter.layout_no_wrap(who.into(), font.clone(), c);
        let gw = g.size().x;
        painter.galley(pos2(x + 12.0, mid - g.size().y / 2.0), g, c);
        x += 12.0 + gw + 12.0;
    }
    painter.text(pos2(x, mid), Align2::LEFT_CENTER, tr("≠ changed · here / there: only on one side · ? unchecked", "≠ modifiée · ici / là-bas : seulement d'un côté · ? non vérifiée"), font, p.text_faint);
}
