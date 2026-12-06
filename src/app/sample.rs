//! Rows on screen, as sample.js draws them: what they are and how many, a
//! table whose header and row numbers stay put while it scrolls both ways,
//! each column's shape on the rows read under its name, then the notes. A
//! column's name opens its menu (the rows read sorted), a cell its own (its
//! value copied, its row as a card read down), a row's number the card.
//! One table for a query's result and, later, a dataset's first lines.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use super::kit::{self, Entry};
use crate::dss::rowfilter::FilterTerm;

use super::theme::{Palette, mono, sans};
use crate::dss::data::DataSample;
use crate::dss::sampleprofile::ColumnProfile;

/// `.smp td`: 4 px, a 12 px line 1.45 apart, 4 px and its border.
const LINE: f32 = 12.0 * 1.45;
/// `.smp-type` and `.smp-fig`: 11 px, 1.45 apart.
const SMALL: f32 = 11.0 * 1.45;
/// `max-width` of a cell's content.
const CELL_MAX: f32 = 360.0;

pub struct Sample {
    scroll: Vec2,
    /// The column the rows read are sorted on, ascending or not.
    sort: Option<(usize, bool)>,
    /// The row read down in place of the table.
    card: Option<usize>,
    card_scroll: f32,
    menu: Option<(Pos2, Vec<Entry>, Vec<Pick>)>,
    /// What the owner offers beyond arranging the rows read.
    pub offer: Offer,
    /// The order the database applied, column and ascending: the rows
    /// arrive in it and are not rearranged.
    pub server_sort: Option<(usize, bool)>,
    /// Where the owner's tools go at the end of the head line, as wide as
    /// it asked: the last frame's.
    pub tools_at: Rect,
    /// The column held at the left edge, by name: the owner's, since it
    /// outlives a read.
    pub pin: String,
}

/// `wireSample`'s options: a dataset's rows can be filtered, sorted and
/// thinned by the source; a query's result is read again by running it.
#[derive(Default, Clone, Copy)]
pub struct Offer {
    pub filter: bool,
    pub server_sort: bool,
    pub hide: bool,
    pub pin: bool,
}

/// What the table asks of its owner.
pub enum Said {
    /// What a gesture says of itself: a copy.
    Note(String),
    Filter(FilterTerm),
    /// The whole dataset sorted by the database, by name and descending, or
    /// back to the reading order.
    ServerSort(Option<(String, bool)>),
    Hide(String),
    /// The filter form, on a column.
    Compose(String),
    /// The column to hold at the left edge, or none.
    Pin(String),
}

/// What a menu's entry does.
#[derive(Clone)]
enum Pick {
    None,
    Sort(Option<(usize, bool)>),
    Copy(String),
    Card(usize),
    Ask(Said),
}

impl Clone for Said {
    fn clone(&self) -> Said {
        match self {
            Said::Note(t) => Said::Note(t.clone()),
            Said::Filter(t) => Said::Filter(t.clone()),
            Said::ServerSort(s) => Said::ServerSort(s.clone()),
            Said::Hide(c) => Said::Hide(c.clone()),
            Said::Compose(c) => Said::Compose(c.clone()),
            Said::Pin(c) => Said::Pin(c.clone()),
        }
    }
}

/// Where a press on the table landed.
enum Hit {
    Head(usize),
    Cell(usize, usize),
    Number(usize),
}

/// `colName`: a name in the case the settings ask, unless it is quoted.
pub fn col_name(name: &str, case: &str) -> String {
    if name.contains(['"', '`', '[']) {
        return name.into();
    }
    match case {
        "upper" => name.to_uppercase(),
        "lower" => name.to_lowercase(),
        _ => name.into(),
    }
}

impl Default for Sample {
    fn default() -> Sample {
        Sample { scroll: Vec2::ZERO, sort: None, card: None, card_scroll: 0.0, menu: None, offer: Offer::default(), server_sort: None, tools_at: Rect::NOTHING, pin: String::new() }
    }
}

impl Sample {
    /// Escape: the menu, then the card; true when one of them went.
    pub fn escape(&mut self) -> bool {
        self.menu.take().is_some() || self.card.take().is_some()
    }

    /// The order shown: the database's, else the rows read sorted here.
    fn shown_sort(&self) -> Option<(usize, bool)> {
        self.server_sort.or(self.sort)
    }

    /// `displayOrder`: the rows as read, or in the column's order — a sort
    /// the database applied is already the order of the rows.
    fn order(&self, s: &DataSample) -> Vec<usize> {
        let sorted = self.sort.filter(|_| self.server_sort.is_none()).and_then(|(j, asc)| s.orders.get(j).map(|o| if asc { o.asc.clone() } else { o.desc.clone() }));
        sorted.unwrap_or_else(|| (0..s.rows.len()).collect())
    }

    /// `rowsAsTSV`: what is on screen, in the order shown, the way a
    /// spreadsheet pastes it — a value holding a tab, a line break or a
    /// quote quoted as Excel quotes it.
    pub fn tsv(&self, s: &DataSample) -> String {
        let quote = |v: &str| if v.contains(['\t', '\n', '\r', '"']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() };
        let mut lines = vec![s.columns.iter().map(|c| quote(&c.name)).collect::<Vec<_>>().join("\t")];
        for i in self.order(s) {
            lines.push((0..s.columns.len()).map(|j| quote(s.rows[i].get(j).map_or("", String::as_str))).collect::<Vec<_>>().join("\t"));
        }
        lines.join("\n")
    }

    /// `sampleHTML` over `area`: `head` is where the rows came from, `tail`
    /// what follows their count, `tools` the room the owner's tools take at
    /// the line's end. Answers what a gesture asks of the owner.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, area: Rect, s: &DataSample, head: &str, tail: &str, tools: f32, case: &str) -> Option<Said> {
        let (left, w) = (area.left(), area.width());
        let n = s.rows.len();
        let count = match n {
            0 => tr("No rows", "Aucune ligne").to_string(),
            _ => format!("{n} {}{}{}", tr("row", "ligne"), if n > 1 { "s" } else { "" }, if s.more { tr(", and more after", ", et d'autres après") } else { "" }),
        };
        let top = [head, &count, tail].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" · ");

        // `.smp-head`: at least 34 px, its words wrapping before the tools.
        let room = if tools > 0.0 { w - 28.0 - 8.0 - tools } else { w - 28.0 };
        let g = wrapped(painter, top, sans(12.0, 400), p.text_dim, room, LINE);
        let head_h = (8.0 + g.size().y.max(if tools > 0.0 { 22.0 } else { 0.0 })).max(33.0);
        painter.galley(pos2(left + 14.0, area.top() + (head_h - g.size().y) / 2.0), g, p.text_dim);
        self.tools_at = Rect::from_center_size(pos2(area.right() - 14.0 - tools / 2.0, area.top() + head_h / 2.0), vec2(tools, 22.0));
        painter.hline(area.x_range(), area.top() + head_h + 0.5, Stroke::new(1.0, p.border));
        let y = area.top() + head_h + 1.0;

        // `.smp-notes`, at the bottom: the table takes what is left between.
        let notes: Vec<_> = s.notes.iter().map(|t| wrapped(painter, t.clone(), sans(12.0, 400), p.text_faint, w - 42.0, LINE)).collect();
        let notes_h = if notes.is_empty() { 0.0 } else { 1.0 + 8.0 + notes.iter().map(|g| g.size().y).sum::<f32>() + 10.0 };
        if !notes.is_empty() {
            let mut ny = area.bottom() - notes_h;
            painter.hline(area.x_range(), ny + 0.5, Stroke::new(1.0, p.border));
            ny += 1.0 + 8.0;
            for g in notes {
                painter.text(pos2(left + 21.0, ny + LINE / 2.0), Align2::CENTER_CENTER, "•", sans(12.0, 400), p.text_faint);
                let gh = g.size().y;
                painter.galley(pos2(left + 28.0, ny), g, p.text_faint);
                ny += gh;
            }
        }
        if s.columns.is_empty() {
            return None;
        }
        let table = Rect::from_min_max(pos2(left, y), pos2(area.right(), area.bottom() - notes_h));
        let mut said = None;
        let hit = match self.card {
            Some(row) => {
                said = self.card_ui(ui, painter, p, table, s, row, case).map(Said::Note);
                None
            }
            None => self.table(ui, painter, p, table, s, case),
        };
        let at = ui.input(|i| i.pointer.interact_pos()).unwrap_or(table.center());
        match hit {
            Some(Hit::Head(j)) => self.menu = Some(column_menu(s, j, self.shown_sort(), self.offer, &self.pin, case, at)),
            Some(Hit::Cell(i, j)) => self.menu = Some(cell_menu(s, i, j, self.offer, case, at)),
            Some(Hit::Number(i)) => self.open_card(i),
            None => {}
        }
        if let Some((at, entries, picks)) = &self.menu
            && let Some(picked) = kit::menu(ui, p, ui.make_persistent_id("smp-menu"), *at, entries)
        {
            let pick = picked.map_or(Pick::None, |i| picks[i].clone());
            self.menu = None;
            match pick {
                Pick::Sort(sort) => self.sort = sort,
                Pick::Copy(text) => said = Some(Said::Note(copy(ui, &text, None))),
                Pick::Ask(a) => said = Some(a),
                Pick::Card(i) => self.open_card(i),
                Pick::None => {}
            }
        }
        said
    }

    fn open_card(&mut self, row: usize) {
        self.card = Some(row);
        self.card_scroll = 0.0;
    }

    /// `cardHTML`: one row read down, its place among those shown, and the
    /// way back to the table.
    #[allow(clippy::too_many_arguments)]
    fn card_ui(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, view: Rect, s: &DataSample, row: usize, case: &str) -> Option<String> {
        let order = self.order(s);
        let at = order.iter().position(|&i| i == row).unwrap_or(0);
        let mut said = None;
        let mut step = None;
        // `.smp-card-head`: 6 px around 20 px buttons, then its border.
        let mut x = view.left() + 14.0;
        let by = view.top() + 6.0;
        let button = |ui: &mut egui::Ui, x: &mut f32, label: &str, enabled: bool| {
            let r = Rect::from_min_size(pos2(*x, by), vec2(kit::tiny_width(painter, p, label), 20.0));
            *x = r.right() + 6.0;
            if enabled {
                kit::tiny(ui, painter, p, r, ui.make_persistent_id(("smp-card", label)), label, false)
            } else {
                painter.text(r.center(), Align2::CENTER_CENTER, label, sans(12.0, 450), p.text_faint);
                false
            }
        };
        if button(ui, &mut x, tr("← Table", "← Tableau"), true) {
            self.card = None;
        }
        let right_w = ["↑", "↓", tr("Copy as JSON", "Copier en JSON")].iter().map(|l| kit::tiny_width(painter, p, l) + 6.0).sum::<f32>() - 6.0;
        let pos_x = x;
        let mut rx = view.right() - 14.0 - right_w;
        if button(ui, &mut rx, "↑", at > 0) {
            step = Some(-1);
        }
        if button(ui, &mut rx, "↓", at + 1 < order.len()) {
            step = Some(1);
        }
        if button(ui, &mut rx, tr("Copy as JSON", "Copier en JSON"), true) {
            said = Some(copy(ui, &row_json(s, row), Some(tr("Row copied as JSON.", "Ligne copiée en JSON."))));
        }
        painter.text(pos2(pos_x, by + 10.0), Align2::LEFT_CENTER, tr(format!("Row {} · {} of {}", row + 1, at + 1, order.len()), format!("Ligne {} · {} sur {}", row + 1, at + 1, order.len())), sans(12.0, 400), p.text_dim);
        let head_b = by + 20.0 + 6.0;
        painter.hline(view.x_range(), head_b + 0.5, Stroke::new(1.0, p.border));
        if ui.rect_contains_pointer(view) {
            let (down, up) = ui.input(|i| (i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::J), i.key_pressed(egui::Key::ArrowUp) || i.key_pressed(egui::Key::K)));
            if down && at + 1 < order.len() {
                step = Some(1);
            } else if up && at > 0 {
                step = Some(-1);
            }
        }

        // `.smp-card-body`: a field a row, the name and type in a column of
        // 34 % (at least 120), the value beside it.
        let body = Rect::from_min_max(pos2(view.left(), head_b + 1.0), view.max);
        let bp = painter.with_clip_rect(body.intersect(painter.clip_rect()));
        let key_w = (0.34 * (view.width() - 28.0)).max(120.0);
        let val_x = view.left() + 14.0 + key_w + 12.0;
        let val_w = view.right() - 14.0 - val_x;
        let cut: Vec<usize> = s.cut.iter().filter(|[r, _]| *r == row).map(|[_, j]| *j).collect();
        let mut y = body.top() + 4.0 - self.card_scroll;
        for (j, c) in s.columns.iter().enumerate() {
            let key = wrapped(&bp, col_name(&c.name, case), sans(12.0, 400), p.text_dim, key_w, LINE);
            let mut key_h = key.size().y;
            bp.galley(pos2(view.left() + 14.0, y + 5.0), key, p.text_dim);
            if !c.r#type.is_empty() {
                bp.text(pos2(view.left() + 14.0, y + 5.0 + key_h + SMALL / 2.0), Align2::LEFT_CENTER, &c.r#type, sans(11.0, 400), p.text_faint);
                key_h += SMALL;
            }
            let v = s.rows[row].get(j).map_or("", String::as_str);
            let mut val_h = if v.is_empty() {
                let mut job = egui::text::LayoutJob::single_section("vide".into(), egui::TextFormat { font_id: sans(12.0, 400), color: p.text_faint, italics: true, line_height: Some(LINE), ..Default::default() });
                job.wrap.max_width = val_w;
                let g = bp.layout_job(job);
                let h = g.size().y;
                bp.galley(pos2(val_x, y + 5.0), g, p.text_faint);
                h
            } else {
                let g = wrapped(&bp, v.into(), mono(12.0, 400), p.text, val_w, LINE);
                let h = g.size().y;
                bp.galley(pos2(val_x, y + 5.0), g, p.text);
                h
            };
            if cut.contains(&j) {
                bp.text(pos2(val_x, y + 5.0 + val_h + 2.0 + SMALL / 2.0), Align2::LEFT_CENTER, tr("value cut for display", "valeur coupée à l'affichage"), sans(11.0, 400), p.text_faint);
                val_h += 2.0 + SMALL;
            }
            y += 5.0 + key_h.max(val_h) + 5.0 + 1.0;
            bp.hline(view.x_range(), y - 0.5, Stroke::new(1.0, p.border));
        }
        let content = y + self.card_scroll + 4.0 - body.top();
        if ui.rect_contains_pointer(body) {
            self.card_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.card_scroll = self.card_scroll.clamp(0.0, (content - body.height()).max(0.0));
        if let Some(by) = step {
            let next = order[(at as i32 + by) as usize];
            self.open_card(next);
        }
        said
    }

    fn table(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, view: Rect, s: &DataSample, case: &str) -> Option<Hit> {
        let n = s.rows.len();
        let cw = painter.layout_no_wrap("0".into(), mono(12.0, 400), p.text).size().x;
        let names: Vec<String> = s
            .columns
            .iter()
            .enumerate()
            .map(|(j, c)| {
                let arrow = match self.shown_sort() {
                    Some((k, asc)) if k == j => if asc { " ↑" } else { " ↓" },
                    _ => "",
                };
                col_name(&c.name, case) + arrow
            })
            .collect();
        let figs: Vec<Option<String>> = (0..s.columns.len()).map(|j| s.profiles.get(j).filter(|_| n > 0).map(|pr| figure(pr, n))).collect();
        let lines_of = |v: &str| v.split('\n').count().max(1);

        // Each column as wide as its widest content, the header's included,
        // at least 72 and a cell at most 360, with 10 px either side.
        let widths: Vec<f32> = s
            .columns
            .iter()
            .enumerate()
            .map(|(j, c)| {
                let text_w = |t: &str, f: egui::FontId| painter.layout_no_wrap(t.into(), f, p.text).size().x;
                let mut cw_max = text_w(&names[j], sans(12.0, 550)).max(72.0);
                if !c.r#type.is_empty() {
                    cw_max = cw_max.max(text_w(&c.r#type, sans(11.0, 450)));
                }
                if let Some(f) = &figs[j] {
                    // `tabular-nums`: every digit as wide as the widest.
                    cw_max = cw_max.max(text_w(&f.replace(|c: char| c.is_ascii_digit(), "0"), sans(11.0, 450)));
                }
                let widest = s.rows.iter().map(|r| r.get(j).map_or(0, |v| v.split('\n').map(|l| l.chars().count()).max().unwrap_or(0))).max().unwrap_or(0);
                cw_max.max((widest as f32 * cw).min(CELL_MAX)) + 20.0
            })
            .collect();
        let num_w = painter.layout_no_wrap(n.max(1).to_string(), sans(11.0, 400), p.text).size().x + 20.0;
        let header_h = 4.0 + LINE + if s.columns.iter().any(|c| !c.r#type.is_empty()) { SMALL } else { 0.0 } + if figs.iter().any(Option::is_some) { 4.0 + 14.0 + 2.0 + SMALL } else { 0.0 } + 4.0 + 1.0;
        let heights: Vec<f32> = s.rows.iter().map(|r| 8.0 + LINE * r.iter().map(|v| lines_of(v)).max().unwrap_or(1) as f32 + 1.0).collect();
        let content = vec2(num_w + widths.iter().sum::<f32>(), header_h + heights.iter().sum::<f32>());

        if ui.rect_contains_pointer(view) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta);
        }
        self.scroll.x = self.scroll.x.clamp(0.0, (content.x - view.width()).max(0.0));
        self.scroll.y = self.scroll.y.clamp(0.0, (content.y - view.height()).max(0.0));
        let (sx, sy) = (self.scroll.x, self.scroll.y);
        // Under a menu the table is not hovered: the menu's layer is above.
        let press = ui.interact(view, ui.make_persistent_id("smp-table"), Sense::click());
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|_| press.hovered());
        let pressed = press.clicked().then(|| press.interact_pointer_pos()).flatten();
        let mut hit = None;
        if hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let body = Rect::from_min_max(pos2(view.left() + num_w, view.top() + header_h), view.max);
        let cells = painter.with_clip_rect(body.intersect(painter.clip_rect()));
        let nums = painter.with_clip_rect(Rect::from_min_max(pos2(view.left(), body.top()), pos2(view.left() + num_w, view.bottom())).intersect(painter.clip_rect()));
        let heads = painter.with_clip_rect(Rect::from_min_max(pos2(body.left(), view.top()), pos2(view.right(), body.top())).intersect(painter.clip_rect()));
        let cut: std::collections::HashSet<[usize; 2]> = s.cut.iter().copied().collect();
        // `pinOffset`: a pinned column keeps its place until it would pass
        // under the numbers, then sticks there over what scrolls; it is
        // drawn last, and pressed first.
        let pin = s.columns.iter().position(|c| !self.pin.is_empty() && c.name == self.pin);
        let mut xs: Vec<f32> = widths.iter().scan(body.left() - sx, |x, w| Some(std::mem::replace(x, *x + w))).collect();
        if let Some(k) = pin {
            xs[k] = xs[k].max(body.left());
        }
        let cols: Vec<usize> = (0..s.columns.len()).filter(|&j| Some(j) != pin).chain(pin).collect();

        // The rows, then the numbers over their left, then the header over
        // their top: each stays while the rest passes under it.
        nums.rect_filled(nums.clip_rect(), 0.0, p.bg_panel);
        let mut y = body.top() - sy;
        for i in self.order(s) {
            let (r, h) = (&s.rows[i], &heights[i]);
            let row = Rect::from_min_size(pos2(view.left(), y), vec2(content.x.max(view.width()), *h));
            y += h;
            if row.bottom() < body.top() || row.top() > body.bottom() {
                continue;
            }
            for &j in &cols {
                let c = &s.columns[j];
                let cell = Rect::from_min_size(pos2(xs[j], row.top()), vec2(widths[j], *h));
                if cell.right() < body.left() || cell.left() > body.right() {
                    continue;
                }
                if Some(j) == pin {
                    cells.rect_filled(cell, 0.0, p.bg_panel);
                    cells.vline(cell.right() + 0.5, cell.y_range(), Stroke::new(1.0, p.border_strong));
                }
                let v = r.get(j).map_or("", String::as_str);
                if pressed.is_some_and(|at| cell.contains(at) && body.contains(at)) {
                    hit = Some(Hit::Cell(i, j));
                }
                if hover.is_some_and(|at| cell.contains(at) && body.contains(at)) {
                    cells.rect_filled(cell, 0.0, p.bg_hover);
                } else if v.is_empty() {
                    cells.rect_filled(cell, 0.0, p.text_faint.gamma_multiply(0.07));
                }
                cells.hline(cell.x_range(), cell.bottom() - 0.5, Stroke::new(1.0, p.border));
                let ink = if cut.contains(&[i, j]) { p.text_dim } else { p.text };
                for (k, line) in v.split('\n').enumerate() {
                    let line = clip_chars(line, (CELL_MAX / cw) as usize);
                    let ly = cell.top() + 4.0 + k as f32 * LINE + LINE / 2.0;
                    if c.numeric {
                        cells.text(pos2(cell.right() - 10.0, ly), Align2::RIGHT_CENTER, line, mono(12.0, 400), ink);
                    } else {
                        cells.text(pos2(cell.left() + 10.0, ly), Align2::LEFT_CENTER, line, mono(12.0, 400), ink);
                    }
                }
            }
            let nr = Rect::from_min_size(row.min, vec2(num_w, *h));
            nums.hline(nr.x_range(), nr.bottom() - 0.5, Stroke::new(1.0, p.border));
            let on = hover.is_some_and(|at| nr.contains(at) && at.y >= body.top());
            if pressed.is_some_and(|at| nr.contains(at) && at.y >= body.top()) {
                hit = Some(Hit::Number(i));
            }
            nums.text(pos2(nr.right() - 10.0, nr.top() + 4.0 + SMALL / 2.0), Align2::RIGHT_CENTER, (i + 1).to_string(), sans(11.0, 400), if on { kit::accent_hover(p) } else { p.text_faint });
        }

        let header = Rect::from_min_size(view.min, vec2(view.width(), header_h));
        heads.rect_filled(header, 0.0, p.bg_elevated);
        for &j in &cols {
            let c = &s.columns[j];
            let th = Rect::from_min_size(pos2(xs[j], view.top()), vec2(widths[j], header_h));
            if th.right() < body.left() || th.left() > view.right() {
                continue;
            }
            if Some(j) == pin {
                heads.rect_filled(th, 0.0, p.bg_elevated);
                heads.vline(th.right() + 0.5, th.y_range(), Stroke::new(1.0, p.border_strong));
            }
            if hover.is_some_and(|at| th.contains(at) && at.x >= body.left()) {
                heads.rect_filled(th, 0.0, p.bg_hover);
            }
            if pressed.is_some_and(|at| th.contains(at) && at.x >= body.left()) {
                hit = Some(Hit::Head(j));
            }
            heads.hline(th.x_range(), th.bottom() - 0.5, Stroke::new(1.0, p.border));
            let (ax, align) = if c.numeric { (th.right() - 10.0, Align2::RIGHT_CENTER) } else { (th.left() + 10.0, Align2::LEFT_CENTER) };
            let mut ty = th.top() + 4.0;
            let sorted = self.shown_sort().is_some_and(|(k, _)| k == j);
            heads.text(pos2(ax, ty + LINE / 2.0), align, &names[j], sans(12.0, 550), if sorted { kit::accent_hover(p) } else { p.text });
            ty += LINE;
            if !c.r#type.is_empty() {
                heads.text(pos2(ax, ty + SMALL / 2.0), align, &c.r#type, sans(11.0, 450), p.text_faint);
                ty += SMALL;
            }
            if let (Some(fig), Some(pr)) = (&figs[j], s.profiles.get(j)) {
                ty += 4.0;
                let gx = if c.numeric { ax - 48.0 } else { ax };
                if pr.empty < n {
                    graph(&heads, p, pos2(gx, ty), pr, n);
                }
                ty += 14.0 + 2.0;
                heads.text(pos2(ax, ty + SMALL / 2.0), align, fig, sans(11.0, 450), p.text_faint);
            }
        }
        let corner = Rect::from_min_size(view.min, vec2(num_w, header_h));
        painter.rect_filled(corner, 0.0, p.bg_elevated);
        painter.hline(corner.x_range(), corner.bottom() - 0.5, Stroke::new(1.0, p.border));
        hit
    }
}

/// `columnItems` for rows that are read again by running, not filtered.
#[allow(clippy::too_many_arguments)]
fn column_menu(s: &DataSample, j: usize, sort: Option<(usize, bool)>, offer: Offer, pinned: &str, case: &str, at: Pos2) -> (Pos2, Vec<Entry>, Vec<Pick>) {
    let c = &s.columns[j];
    let on = sort.filter(|(k, _)| *k == j).map(|(_, asc)| asc);
    let (up, down) = if c.numeric { (tr("from smallest to largest", "du plus petit au plus grand"), tr("from largest to smallest", "du plus grand au plus petit")) } else { (tr("from A to Z", "de A à Z"), tr("from Z to A", "de Z à A")) };
    let check = |b: bool| if b { "✓".to_string() } else { String::new() };
    let head = col_name(&c.name, case) + &if c.r#type.is_empty() { String::new() } else { format!(" · {}", c.r#type) };
    let mut entries = vec![Entry::Head(head)];
    let mut picks = vec![Pick::None];
    let mut add = |e: Entry, p: Pick| {
        entries.push(e);
        picks.push(p);
    };
    if offer.server_sort {
        // Sorted by the database, over the whole dataset: the first rows of
        // that order, not the rows already read rearranged.
        add(Entry::Item { label: tr(format!("Sort the whole dataset {up}"), format!("Trier tout le dataset {up}")), hint: check(on == Some(true)), disabled: false }, Pick::Ask(Said::ServerSort(Some((c.name.clone(), false)))));
        add(Entry::Item { label: tr(format!("Sort the whole dataset {down}"), format!("Trier tout le dataset {down}")), hint: check(on == Some(false)), disabled: false }, Pick::Ask(Said::ServerSort(Some((c.name.clone(), true)))));
        if sort.is_some() {
            add(Entry::item(tr("Reading order", "Ordre de lecture")), Pick::Ask(Said::ServerSort(None)));
        }
    } else {
        add(Entry::Item { label: tr(format!("Sort the rows read {up}"), format!("Trier les lignes lues {up}")), hint: check(on == Some(true)), disabled: false }, Pick::Sort(Some((j, true))));
        add(Entry::Item { label: tr(format!("Sort the rows read {down}"), format!("Trier les lignes lues {down}")), hint: check(on == Some(false)), disabled: false }, Pick::Sort(Some((j, false))));
        if sort.is_some() {
            add(Entry::item(tr("Reading order", "Ordre de lecture")), Pick::Sort(None));
        }
    }
    if offer.pin || offer.hide {
        add(Entry::Sep, Pick::None);
    }
    if offer.pin {
        if pinned == c.name {
            add(Entry::item(tr("Unpin", "Ne plus épingler")), Pick::Ask(Said::Pin(String::new())));
        } else {
            add(Entry::item(tr("Pin to the left", "Épingler à gauche")), Pick::Ask(Said::Pin(c.name.clone())));
        }
    }
    if offer.hide {
        add(Entry::Item { label: tr("Hide this column", "Masquer cette colonne").into(), hint: String::new(), disabled: s.columns.len() < 2 }, Pick::Ask(Said::Hide(c.name.clone())));
    }
    if offer.filter {
        // The most frequent values are at most three, so the menu stays
        // short; their counts are about the rows read, and the heading says so.
        let p = s.profiles.get(j);
        add(Entry::Sep, Pick::None);
        add(Entry::Head(tr(format!("Filter · frequencies over {} rows read", s.rows.len()), format!("Filtrer · fréquences sur {} lignes lues", s.rows.len()))), Pick::None);
        for t in p.map_or(&[][..], |p| p.top.as_slice()) {
            add(Entry::Item { label: format!("= {}", short(&t.value)), hint: t.count.to_string(), disabled: false }, Pick::Ask(Said::Filter(term(&c.name, "eq", &t.value))));
        }
        if let Some(p) = p.filter(|p| p.empty > 0) {
            add(Entry::Item { label: tr("is empty", "est vide").into(), hint: p.empty.to_string(), disabled: false }, Pick::Ask(Said::Filter(term(&c.name, "empty", ""))));
        }
        add(Entry::item(tr("Other filter on this column…", "Autre filtre sur cette colonne…")), Pick::Ask(Said::Compose(c.name.clone())));
    }
    (at, entries, picks)
}

fn term(column: &str, op: &str, value: &str) -> FilterTerm {
    FilterTerm { column: column.into(), op: op.into(), value: value.into(), ..Default::default() }
}

/// `cellItems`, the same way: the value copied, its row as a card.
fn cell_menu(s: &DataSample, i: usize, j: usize, offer: Offer, case: &str, at: Pos2) -> (Pos2, Vec<Entry>, Vec<Pick>) {
    let c = &s.columns[j];
    let v = s.rows[i].get(j).map_or("", String::as_str);
    let cut = s.cut.contains(&[i, j]);
    let start = v.strip_suffix('…').unwrap_or(v);
    let mut entries = vec![Entry::Head(format!("{} · {} {}", col_name(&c.name, case), tr("row", "ligne"), i + 1))];
    let mut picks = vec![Pick::None];
    let mut add = |e: Entry, p: Pick| {
        entries.push(e);
        picks.push(p);
    };
    if offer.filter {
        let f = |op: &str, value: &str| Pick::Ask(Said::Filter(term(&c.name, op, value)));
        if v.is_empty() {
            add(Entry::item(tr("Filter: is empty", "Filtrer : est vide")), f("empty", ""));
            add(Entry::item(tr("Exclude: is not empty", "Exclure : n'est pas vide")), f("nonempty", ""));
        } else if cut {
            // What is on screen is not the value: = would look for another
            // one. The beginning shown is exact, and « starts with » says
            // only that.
            add(Entry::item(tr(format!("Starts with « {} »", short(start)), format!("Commence par « {} »", short(start)))), f("starts", start));
        } else {
            add(Entry::item(format!("= {}", short(v))), f("eq", v));
            add(Entry::item(format!("≠ {}", short(v))), f("ne", v));
            if c.numeric {
                add(Entry::item(format!("≥ {}", short(v))), f("ge", v));
                add(Entry::item(format!("≤ {}", short(v))), f("le", v));
            }
        }
        add(Entry::Sep, Pick::None);
    }
    add(Entry::Item { label: if cut { tr("Copy the start shown", "Copier le début affiché") } else { tr("Copy the value", "Copier la valeur") }.into(), hint: String::new(), disabled: v.is_empty() }, Pick::Copy(if cut { start } else { v }.into()));
    add(Entry::item(tr("See the row as a card", "Voir la ligne en fiche")), Pick::Card(i));
    (at, entries, picks)
}

/// The row as `JSON.stringify(obj, null, 2)` writes it: a name met twice
/// keeps its first place and its last value.
fn row_json(s: &DataSample, row: usize) -> String {
    let mut fields: Vec<(&str, &str)> = vec![];
    for (j, c) in s.columns.iter().enumerate() {
        let v = s.rows[row].get(j).map_or("", String::as_str);
        match fields.iter_mut().find(|(k, _)| *k == c.name) {
            Some(f) => f.1 = v,
            None => fields.push((&c.name, v)),
        }
    }
    if fields.is_empty() {
        return "{}".into();
    }
    let q = |t: &str| serde_json::to_string(t).unwrap_or_default();
    let body: Vec<String> = fields.iter().map(|(k, v)| format!("  {}: {}", q(k), q(v))).collect();
    format!("{{\n{}\n}}", body.join(",\n"))
}

/// `copy`: to the clipboard, and what is said of it.
fn copy(ui: &egui::Ui, text: &str, said: Option<&str>) -> String {
    ui.ctx().copy_text(text.into());
    said.map_or_else(|| tr(format!("Copied: {}", short(text)), format!("Copié : {}", short(text))), str::to_string)
}

fn short(v: &str) -> String {
    if v.chars().count() > 40 { v.chars().take(39).chain(['…']).collect() } else { v.into() }
}

/// `profileHTML`'s figure: the one that matters most about the column.
fn figure(pr: &ColumnProfile, n: usize) -> String {
    let plural = |k: usize| if k > 1 { "s" } else { "" };
    let mut fig = if pr.empty == n {
        tr("always empty", "toujours vide").to_string()
    } else if !pr.bins.is_empty() {
        format!("{} … {}", pr.min, pr.max)
    } else if pr.unique {
        tr("all different", "toutes différentes").into()
    } else {
        tr(format!("{} value{}", pr.distinct, plural(pr.distinct)), format!("{} valeur{}", pr.distinct, plural(pr.distinct)))
    };
    if pr.empty > 0 && pr.empty < n {
        fig += &tr(format!(" · {} empty", pr.empty), format!(" · {} vide{}", pr.empty, plural(pr.empty)));
    }
    fig
}

/// `.smp-hist` for a number, 48 by 14; `.smp-bar` otherwise, the share of
/// the most frequent values then of the empty ones, in a 5 px pill.
fn graph(painter: &egui::Painter, p: &Palette, at: egui::Pos2, pr: &ColumnProfile, n: usize) {
    if !pr.bins.is_empty() {
        let peak = pr.bins.iter().copied().max().unwrap_or(1).max(1) as f32;
        let k = pr.bins.len() as f32;
        let bw = (48.0 - (k - 1.0)) / k;
        for (i, b) in pr.bins.iter().enumerate() {
            if *b == 0 {
                continue;
            }
            let h = 14.0 * (((*b as f32 / peak) * 100.0).round().max(8.0) / 100.0);
            let r = Rect::from_min_max(pos2(at.x + i as f32 * (bw + 1.0), at.y + 14.0 - h), pos2(at.x + i as f32 * (bw + 1.0) + bw, at.y + 14.0));
            painter.rect_filled(r, egui::CornerRadius { nw: 1, ne: 1, sw: 0, se: 0 }, p.accent.gamma_multiply(0.7));
        }
        return;
    }
    let bar = Rect::from_min_size(at + vec2(0.0, 5.0), vec2(48.0, 5.0));
    painter.rect_filled(bar, 2.5, p.bg_active);
    let shades = [1.0, 0.65, 0.4];
    let mut x = bar.left();
    let mut parts: Vec<(f32, f32, Color32)> = vec![];
    for (k, t) in pr.top.iter().enumerate() {
        let w = 48.0 * t.count as f32 / n as f32;
        parts.push((x, w, p.accent.gamma_multiply(shades[k.min(2)])));
        x += w;
    }
    if pr.empty > 0 {
        let w = 48.0 * pr.empty as f32 / n as f32;
        parts.push((bar.right() - w, w, p.text_faint));
    }
    for (x, w, c) in parts {
        let r = Rect::from_min_size(pos2(x, bar.top()), vec2(w, 5.0));
        // The pill's rounding, where a part reaches its ends.
        painter.rect_filled(r, rounding(r, bar), c);
    }
}

fn rounding(r: Rect, bar: Rect) -> egui::CornerRadius {
    let (l, rt) = ((r.left() - bar.left()).abs() < 0.5, (r.right() - bar.right()).abs() < 0.5);
    let c = |on: bool| if on { 3 } else { 0 };
    egui::CornerRadius { nw: c(l), sw: c(l), ne: c(rt), se: c(rt) }
}

/// A cell's text cut where its 360 px end, as `text-overflow: ellipsis`.
pub(crate) fn clip_chars(t: &str, max: usize) -> String {
    if t.chars().count() <= max {
        return t.into();
    }
    t.chars().take(max.saturating_sub(1)).chain(['…']).collect()
}

pub fn wrapped(painter: &egui::Painter, text: String, font: egui::FontId, color: Color32, w: f32, line: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&text), egui::TextFormat { font_id: font, color, line_height: Some(line), extra_letter_spacing: kit::TRACK, ..Default::default() });
    job.wrap.max_width = w;
    painter.layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_copies_as_json_stringify_writes_it() {
        use crate::dss::data::SampleColumn;
        let col = |n: &str| SampleColumn { name: n.into(), ..Default::default() };
        let s = DataSample { columns: vec![col("a"), col("b"), col("a")], rows: vec![vec!["1".into(), "x\"y".into(), "3".into()]], ..Default::default() };
        assert_eq!(row_json(&s, 0), "{\n  \"a\": \"3\",\n  \"b\": \"x\\\"y\"\n}");
    }

    #[test]
    fn names_take_the_case_unless_quoted() {
        assert_eq!(col_name("code_Tarif", "upper"), "CODE_TARIF");
        assert_eq!(col_name("\"Code\"", "lower"), "\"Code\"");
        assert_eq!(col_name("Code", ""), "Code");
    }
}
