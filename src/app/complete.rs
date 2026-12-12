//! What can be typed at the caret — a query's columns and
//! tables, the aliases and CTEs, the project's variables — asked of the
//! scope the moment a word is being typed, after `:` or `::`, after a
//! keyword and a space, or on Ctrl+Space.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, pos2, vec2};

use super::fuzzy::{self, Tier};
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::dss::completion::InputSchema;
use crate::dss::scope::{Scope, ScopeAsk, ScopeTable, scope_at};
use crate::dss::variables::VarRow;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Column,
    Table,
    Variable,
}

#[derive(Clone)]
pub struct Item {
    pub kind: Kind,
    pub label: String,
    /// `(target)` after an alias.
    pub tail: String,
    /// What goes in place of the word, when it is not the label.
    pub insert: String,
    pub group: String,
    /// On the right of the line.
    pub side: String,
    /// The footer's line about it: plain text, then the part in bold.
    pub about: Vec<(String, bool)>,
    pub alias: bool,
}

/// The list open at the caret.
pub struct Completion {
    pub items: Vec<Item>,
    pub notes: Vec<String>,
    pub cursor: usize,
    /// The bytes the chosen item replaces.
    pub span: (usize, usize),
    pub typed: String,
}

/// `SCOPES`: in French, what follows « variable ».
fn scope_word(s: &str) -> &str {
    match s {
        "local" => tr("project-local", "locale au projet"),
        "standard" => tr("project standard", "standard du projet"),
        "instance" => tr("instance", "de l'instance"),
        "declared" => tr("declared in the settings", "déclarée dans les réglages"),
        "builtin" => tr("provided by DSS", "fournie par DSS"),
        other => other,
    }
}

/// `open`: what to offer at `caret` (a byte), or nothing. `hint` is
/// "tables" or "columns" after a keyword, "all" on Ctrl+Space.
pub fn open(text: &str, caret: usize, hint: Option<&str>, recipe_type: &str, inputs: &[InputSchema], vars: &[VarRow], names: &str) -> Option<Completion> {
    let before = &text[..caret];
    let sql = crate::ui::editor::is_sql_type(recipe_type);
    let as_vars = || vars.iter().map(var_item).collect::<Vec<_>>();
    // `${` and a name: the variables.
    if let Some(v) = before.rfind("${").filter(|&v| before[v + 2..].chars().all(|c| c.is_alphanumeric() || "_.-".contains(c))) {
        let word = &before[v + 2..];
        return show(rank(as_vars(), word), (caret - word.len(), caret), word, true, vec![], false);
    }
    // `:` for columns, `::` for tables, at the start of a word.
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let word_len = before.chars().rev().take_while(|c| ident(*c)).map(char::len_utf8).sum::<usize>();
    let mut word = &before[before.len() - word_len..];
    if word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        word = "";
    }
    let lead = &before[..before.len() - word.len()];
    let colons = lead.len() - lead.trim_end_matches(':').len();
    let k = (1..=2).contains(&colons) && lead[..lead.len() - colons].chars().last().is_none_or(|c| c.is_whitespace() || c == '(' || c == ',');
    let (ask, span) = if k {
        (if colons == 2 { "tables" } else { "columns" }, (caret - colons - word.len(), caret))
    } else {
        // `alias.` or `"alias".`, a word, or what a keyword asked for.
        let qual = lead.ends_with('.') && lead[..lead.len() - 1].chars().last().is_some_and(|c| ident(c) || c == '"');
        if word.is_empty() && !qual && hint.is_none() {
            return None;
        }
        if !sql && inputs.is_empty() && vars.is_empty() {
            return None;
        }
        (match hint {
            Some(h @ ("tables" | "columns")) => h,
            _ => "",
        }, (caret - word.len(), caret))
    };
    let utf16 = before.encode_utf16().count();
    let mut scope = scope_at(&ScopeAsk { text: text.to_string(), caret: utf16, ask: ask.to_string(), sql, inputs: inputs.to_vec() });
    scope.recase(crate::dss::sqlformat::KeywordCase::parse(names));
    offer(&scope, span, word, k, ask.is_empty() && !k, hint, as_vars)
}

fn offer(scope: &Scope, span: (usize, usize), word: &str, k: bool, plain: bool, hint: Option<&str>, as_vars: impl Fn() -> Vec<Item>) -> Option<Completion> {
    if scope.want == "none" {
        return None;
    }
    let tables: Vec<Item> = if k { aliased(scope) } else { scope.tables.iter().map(table_item).collect() };
    let columns: Vec<Item> = scope
        .relations
        .iter()
        .flat_map(|rel| {
            rel.columns.iter().map(move |c| {
                let kind_about = if !c.r#type.is_empty() {
                    vec![(c.r#type.clone(), true)]
                } else if c.derived {
                    vec![]
                } else {
                    vec![("type inconnu".to_string(), true)]
                };
                let mut about = kind_about;
                for part in [rel.label.clone(), c.via.clone(), c.comment.clone()].into_iter().filter(|s| !s.is_empty()) {
                    if !about.is_empty() {
                        about.push((" · ".into(), false));
                    }
                    about.push((part, false));
                }
                Item {
                    kind: Kind::Column,
                    label: c.name.clone(),
                    tail: String::new(),
                    insert: if rel.prefix.is_empty() { c.name.clone() } else { format!("{}.{}", rel.prefix, c.name) },
                    group: format!("{} · {}", tr("Columns", "Colonnes"), rel.label),
                    side: if !c.r#type.is_empty() { c.r#type.clone() } else if c.derived { tr("computed", "calculée").into() } else { String::new() },
                    about,
                    alias: false,
                }
            })
        })
        .collect();
    let mut found = match scope.want.as_str() {
        "tables" => rank_groups(tables, word),
        "columns" => rank_groups(columns, word),
        _ => [rank_groups(columns, word), rank_groups(tables, word)].concat(),
    };
    if plain && (!word.is_empty() || hint == Some("all")) {
        found.extend(rank(as_vars(), word));
    }
    show(found, span, word, k, scope.notes.clone(), k || hint.is_some())
}

/// `show`: nothing when there is nothing, or only the word already typed.
fn show(found: Vec<Item>, span: (usize, usize), word: &str, in_var: bool, notes: Vec<String>, explicit: bool) -> Option<Completion> {
    let mut seen = std::collections::HashSet::new();
    let items: Vec<Item> = found.into_iter().filter(|it| seen.insert((it.kind as u8, it.group.clone(), it.label.clone()))).collect();
    let silent = items.is_empty() || (items.len() == 1 && items[0].label == word && !in_var);
    if silent && !(explicit && !notes.is_empty() && items.is_empty()) {
        return None;
    }
    Some(Completion { items, notes, cursor: 0, span, typed: word.to_string() })
}

fn table_item(t: &ScopeTable) -> Item {
    if t.kind == "cte" {
        return Item {
            kind: Kind::Table,
            label: t.name.clone(),
            tail: String::new(),
            insert: String::new(),
            group: "CTE".into(),
            side: "CTE".into(),
            about: vec![("CTE ".into(), false), (t.name.clone(), true), (tr(" declared earlier in this query", " déclarée plus haut dans cette requête").into(), false)],
            alias: false,
        };
    }
    let reads = !t.table.is_empty();
    Item {
        kind: Kind::Table,
        label: t.name.clone(),
        tail: String::new(),
        insert: String::new(),
        group: "Tables".into(),
        side: if reads { t.dataset.clone() } else { "dataset".into() },
        about: if reads {
            vec![(tr("table of dataset ", "table du dataset ").into(), false), (t.dataset.clone(), true)]
        } else {
            vec![("dataset ".into(), false), (t.dataset.clone(), true), (tr(": no readable table name", " : aucun nom de table lisible").into(), false)]
        },
        alias: false,
    }
}

/// `aliased`: after `::`, each table under the aliases that name it.
fn aliased(scope: &Scope) -> Vec<Item> {
    let last = |n: &str| n.trim_end_matches('"').rsplit('.').next().unwrap_or(n).trim_start_matches('"').to_string();
    let ctes: std::collections::HashSet<String> = scope.tables.iter().filter(|t| t.kind == "cte").map(|t| t.name.to_lowercase()).collect();
    let mut used = vec![false; scope.aliases.len()];
    let mut out = vec![];
    for t in &scope.tables {
        let mut mine = vec![];
        for (i, a) in scope.aliases.iter().enumerate() {
            let target = a.target.to_lowercase();
            let is = if t.kind != "cte" && ctes.contains(&target) {
                false
            } else if t.kind == "cte" {
                t.name.to_lowercase() == target
            } else {
                !target.is_empty() && (last(&t.name).to_lowercase() == target || t.dataset.to_lowercase() == target)
            };
            if is {
                used[i] = true;
                mine.push(a);
            }
        }
        if mine.is_empty() {
            out.push(table_item(t));
        }
        for a in mine {
            let mut it = table_item(t);
            it.label = a.name.clone();
            it.tail = a.target.clone();
            it.alias = true;
            it.insert = format!("{}.", a.name);
            it.about = alias_about(&a.target, t.kind == "cte");
            out.push(it);
        }
    }
    for a in scope.aliases.iter().zip(&used).filter(|(_, u)| !**u).map(|(a, _)| a) {
        out.push(Item {
            kind: Kind::Table,
            label: a.name.clone(),
            tail: a.target.clone(),
            insert: format!("{}.", a.name),
            group: tr("Subqueries", "Sous-requêtes").into(),
            side: a.label.clone(),
            about: alias_about(&a.target, false),
            alias: true,
        });
    }
    out
}

fn alias_about(target: &str, cte: bool) -> Vec<(String, bool)> {
    let mut v = vec![("alias".to_string(), false)];
    if !target.is_empty() {
        v.push((tr(" of ", " de ").into(), false));
        v.push((target.to_string(), true));
    }
    if cte {
        v.push((" · CTE".into(), false));
    }
    v
}

fn var_item(r: &VarRow) -> Item {
    let scope = scope_word(&r.scope);
    let mut about = vec![("= ".to_string(), false), (r.value.clone(), true), (tr(format!(" · {scope} variable"), format!(" · variable {scope}")), false)];
    if !r.shadows.is_empty() {
        let hidden = r.shadows.iter().map(|s| scope_word(&s.scope)).collect::<Vec<_>>().join(", ");
        about.push((tr(format!(" · hides {hidden}"), format!(" · masque {hidden}")), false));
    }
    Item { kind: Kind::Variable, label: r.name.clone(), tail: String::new(), insert: String::new(), group: "Variables".into(), side: r.value.clone(), about, alias: false }
}

/// `rank`: the matches, best first; letters scattered about only from three
/// typed.
fn rank(pool: Vec<Item>, word: &str) -> Vec<Item> {
    let w = word.to_lowercase();
    let mut scored: Vec<(f32, Item)> = pool
        .into_iter()
        .filter_map(|it| {
            let m = fuzzy::matches(&it.label, &w);
            (m.score > 0.0 && (m.tier != Some(Tier::Scattered) || w.chars().count() >= 3)).then_some((m.score, it))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(_, it)| it).collect()
}

/// Ranked within each group, the groups in order.
fn rank_groups(pool: Vec<Item>, word: &str) -> Vec<Item> {
    let mut groups: Vec<(String, Vec<Item>)> = vec![];
    for it in pool {
        match groups.iter_mut().find(|(g, _)| *g == it.group) {
            Some((_, v)) => v.push(it),
            None => groups.push((it.group.clone(), vec![it])),
        }
    }
    groups.into_iter().flat_map(|(_, g)| rank(g, word)).collect()
}

impl Completion {
    /// `accept`: the text that replaces the span, and the span itself.
    pub fn insertion(&self, text: &str, i: usize) -> Option<((usize, usize), String)> {
        let it = self.items.get(i)?;
        let (a, mut b) = self.span;
        let mut s = if it.insert.is_empty() { it.label.clone() } else { it.insert.clone() };
        if it.kind == Kind::Variable {
            if a >= 2 && &text[a - 2..a] == "${" {
                s.push('}');
                if text[b..].starts_with('}') {
                    b += 1;
                }
            } else {
                s = format!("${{{}}}", it.label);
            }
        }
        Some(((a, b), s))
    }

    /// The completion's list under the word at `at`; answers the item clicked.
    pub fn ui(&self, ui: &egui::Ui, p: &Palette, at: Pos2, area: Rect, line: f32) -> Option<usize> {
        let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("cmp"));
        let painter = ui.ctx().layer_painter(layer);
        let w = 280.0f32.max(self.natural_width(&painter, p)).min(520.0).min(area.width() * 0.92);
        // The list, 244 at most, then the notes and the footer.
        let mut rows: Vec<(Option<&str>, Option<usize>)> = vec![];
        let mut group = "";
        for (i, it) in self.items.iter().enumerate() {
            if it.group != group {
                group = &it.group;
                rows.push((Some(&it.group), None));
            }
            rows.push((None, Some(i)));
        }
        let row_h = |r: &(Option<&str>, Option<usize>), first: bool| if r.0.is_some() { if first { 3.0 + 15.0 + 3.0 } else { 7.0 + 15.0 + 3.0 } } else { 3.0 + 18.0 + 3.0 };
        let list_full: f32 = 6.0 + rows.iter().enumerate().map(|(k, r)| row_h(r, k == 0)).sum::<f32>();
        let mut list_h = if self.items.is_empty() { 0.0 } else { list_full.min(244.0) };
        let notes_h = if self.notes.is_empty() { 0.0 } else { 1.0 + 8.0 + self.notes.len() as f32 * 15.4 };
        let foot_h = 1.0 + 10.0 + 17.4;
        let rest = notes_h + foot_h + 2.0;
        // Under the line, or over it when there is no room under it.
        // Where the code has room on neither side — a short
        // console — never over the line being typed: on the side with more
        // room, past the code if need be, the list shortened to fit.
        let (under, over) = (at.y + 2.0, at.y - line - 4.0);
        let fits = |room: f32| list_h + rest <= room;
        let up = if fits(area.bottom() - under) {
            false
        } else if fits(over - area.top() - 4.0) {
            true
        } else {
            let screen = ui.ctx().content_rect();
            let (down_room, up_room) = (screen.bottom() - 4.0 - under, over - screen.top() - 4.0);
            list_h = list_h.min(down_room.max(up_room) - rest).max(0.0);
            up_room > down_room
        };
        let h = list_h + rest;
        let y = if up { over - h } else { under };
        let x = at.x.clamp(area.left() + 4.0, area.right() - w - 8.0).max(area.left() + 4.0);
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        kit::surface(&painter, r, kit::RADIUS, p);
        painter.rect_filled(r.shrink(1.0), kit::RADIUS - 1.0, p.bg_elevated);
        painter.rect_stroke(r, kit::RADIUS, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let _ = ui.interact(r, ui.scope_id().with("cmp-box"), Sense::click());

        // Scrolled to keep the highlighted item in sight.
        let list = Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(w - 2.0, list_h));
        let clip = painter.with_clip_rect(list);
        let mut tops = vec![];
        let mut yy = 3.0;
        for (k, row) in rows.iter().enumerate() {
            tops.push(yy);
            yy += row_h(row, k == 0);
        }
        // Nothing listed — only the notes saying why — scrolls nothing.
        let cur_row = rows.iter().position(|r| r.1 == Some(self.cursor)).unwrap_or(0);
        let scroll = tops.get(cur_row).map_or(0.0, |t| (t + 23.4 - list_h + 3.0).max(0.0));
        let mut clicked = None;
        for (k, row) in rows.iter().enumerate() {
            let ry = list.top() + tops[k] - scroll;
            if ry > list.bottom() || ry + 30.0 < list.top() {
                continue;
            }
            match row {
                (Some(g), _) => {
                    let gy = ry + if k == 0 { 3.0 } else { 7.0 };
                    clip.text(pos2(list.left() + 3.0 + 7.0, gy + 7.5), Align2::LEFT_CENTER, *g, sans(11.0, 400), p.text_faint);
                }
                (None, Some(i)) => {
                    let it = &self.items[*i];
                    let rr = Rect::from_min_size(pos2(list.left() + 3.0, ry), vec2(list.width() - 6.0, 23.4));
                    let resp = ui.interact(rr.intersect(list), ui.scope_id().with(("cmp-item", *i)), Sense::click());
                    if *i == self.cursor {
                        clip.rect_filled(rr, kit::RADIUS_SM, p.accent_soft);
                    } else if resp.hovered() {
                        clip.rect_filled(rr, kit::RADIUS_SM, p.bg_hover);
                    }
                    if resp.clicked() {
                        clicked = Some(*i);
                    }
                    let (chip, c) = match it.kind {
                        Kind::Column => ("C", p.syn_func),
                        Kind::Table => ("T", p.syn_string),
                        Kind::Variable => ("$", p.accent),
                    };
                    let cr = Rect::from_min_size(pos2(rr.left() + 5.0, rr.center().y - 8.0), vec2(16.0, 16.0));
                    clip.rect_filled(cr, 4.0, if it.kind == Kind::Variable { p.accent_soft } else { c.gamma_multiply(0.16) });
                    clip.text(cr.center(), Align2::CENTER_CENTER, chip, mono(10.0, 600), c);
                    let side = clip.layout_no_wrap(it.side.clone(), sans(11.0, 400), p.text_faint);
                    let side_w = side.size().x.min(rr.width() * 0.45);
                    let label_color = match it.kind {
                        Kind::Table => p.syn_string,
                        Kind::Variable => p.accent,
                        Kind::Column => p.text,
                    };
                    let mut job = egui::text::LayoutJob::default();
                    let span = if self.typed.is_empty() { None } else { fuzzy::matches(&it.label, &self.typed.to_lowercase()).span };
                    let chars: Vec<char> = it.label.chars().collect();
                    let f = egui::TextFormat { font_id: mono(12.0, 400), color: label_color, ..Default::default() };
                    match span.filter(|(a, b)| a < b && *b <= chars.len()) {
                        Some((a, b)) => {
                            job.append(&chars[..a].iter().collect::<String>(), 0.0, f.clone());
                            job.append(&chars[a..b].iter().collect::<String>(), 0.0, egui::TextFormat { font_id: mono(12.0, 700), underline: Stroke::new(1.0, p.accent), ..f.clone() });
                            job.append(&chars[b..].iter().collect::<String>(), 0.0, f.clone());
                        }
                        None => job.append(&it.label, 0.0, f.clone()),
                    }
                    if !it.tail.is_empty() {
                        job.append(&format!(" ({})", it.tail), 0.0, egui::TextFormat { color: p.text_faint, ..f });
                    }
                    let label_x = cr.right() + 8.0;
                    let room = rr.right() - 7.0 - side_w - 8.0 - label_x;
                    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
                    let g = clip.layout_job(job);
                    clip.galley(pos2(label_x, rr.center().y - g.size().y / 2.0), g, label_color);
                    let side = clip.layout(it.side.clone(), sans(11.0, 400), p.text_faint, side_w);
                    clip.galley(pos2(rr.right() - 7.0 - side.size().x.min(side_w), rr.center().y - side.size().y / 2.0), side, p.text_faint);
                }
                _ => {}
            }
        }

        // The notes, then the foot.
        let mut fy = list.bottom();
        if !self.notes.is_empty() {
            painter.hline(r.x_range(), fy, Stroke::new(1.0, p.border));
            let mut ny = fy + 1.0 + 4.0;
            for n in &self.notes {
                painter.text(pos2(r.left() + 9.0, ny + 7.7), Align2::LEFT_CENTER, "≈", sans(11.0, 400), p.warn);
                painter.text(pos2(r.left() + 9.0 + 10.0, ny + 7.7), Align2::LEFT_CENTER, n, sans(11.0, 400), p.text_dim);
                ny += 15.4;
            }
            fy += notes_h;
        }
        painter.hline(r.x_range(), fy, Stroke::new(1.0, p.border));
        let mid = fy + 1.0 + 5.0 + 8.7;
        let keys = if self.items.is_empty() { tr("esc close", "esc fermer") } else { tr("↵ insert · esc close", "↵ insérer · esc fermer") };
        let kg = painter.layout_no_wrap(keys.into(), sans(11.0, 400), p.text_faint);
        let kw = kg.size().x;
        painter.galley(pos2(r.right() - 9.0 - kw, mid - kg.size().y / 2.0), kg, p.text_faint);
        if let Some(it) = self.items.get(self.cursor) {
            let mut job = about_job(it, p);
            job.wrap = egui::text::TextWrapping::truncate_at_width(w - 18.0 - kw - 12.0);
            let g = painter.layout_job(job);
            painter.galley(pos2(r.left() + 9.0, mid - g.size().y / 2.0), g, p.text_dim);
        }
        clicked
    }

    fn natural_width(&self, painter: &egui::Painter, p: &Palette) -> f32 {
        self.items
            .iter()
            .take(50)
            .map(|it| {
                let l = painter.layout_no_wrap(format!("{}{}", it.label, if it.tail.is_empty() { String::new() } else { format!(" ({})", it.tail) }), mono(12.0, 400), p.text).size().x;
                let s = painter.layout_no_wrap(it.side.clone(), sans(11.0, 400), p.text).size().x;
                2.0 + 6.0 + 5.0 + 16.0 + 8.0 + l + 8.0 + s + 7.0
            })
            .chain(self.notes.iter().map(|n| 9.0 + painter.layout_no_wrap(format!("≈ {n}"), sans(11.0, 400), p.text).size().x + 9.0 + 2.0))
            // The footer, on one line: what the item is, then the keys.
            .chain(std::iter::once({
                let about = self.items.get(self.cursor).map_or(0.0, |it| painter.layout_job(about_job(it, p)).size().x);
                let keys = painter.layout_no_wrap(if self.items.is_empty() { tr("esc close", "esc fermer") } else { tr("↵ insert · esc close", "↵ insérer · esc fermer") }.into(), sans(11.0, 400), p.text).size().x;
                9.0 + about + 12.0 + keys + 9.0 + 2.0
            }))
            .fold(0.0, f32::max)
    }
}

/// Plain in the interface's face, the names in mono.
fn about_job(it: &Item, p: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (t, bold) in &it.about {
        let f = if *bold { egui::TextFormat { font_id: mono(12.0, 550), color: p.text, ..Default::default() } } else { egui::TextFormat { font_id: sans(12.0, 400), color: p.text_dim, ..Default::default() } };
        job.append(t, 0.0, f);
    }
    job
}

