//! Find and replace in the code field: Ctrl+F, Ctrl+H, a
//! bar in the field's top right corner, every match lit behind the text.
//! Replacing is an edit of the field like any other: Ctrl+Z takes it back,
//! and "All" is one edit, so one Ctrl+Z.
//!
//! The regular expressions are the `regex` crate's, not JavaScript's: no
//! look-around nor back-references, which say "Expression invalide".

use crate::i18n::tr;
use std::ops::Range;

use eframe::egui::{self, Align2, Color32, Event, Key, Modifiers, Rect, Sense, Stroke, pos2, vec2};
use regex::{Regex, RegexBuilder};

use super::code::CodeField;
use super::kit;
use super::theme::{Palette, mono, sans};

/// Past this, the search stops counting.
const MAX_COUNTED: usize = 20000;

/// `OPTIONS`: the label, and the Alt key that turns it on and off.
const OPTIONS: [(&str, Key); 3] = [("Aa", Key::C), ("ab", Key::W), (".*", Key::R)];

/// The choices and the last query are the same in every field: who searches
/// with the case on in the editor wants it on in the next one.
#[derive(Clone, Default)]
struct Shared {
    /// Match case, whole word, regular expression.
    opts: [bool; 3],
    last: String,
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    replacing: bool,
    query: String,
    with: String,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    error: bool,
    /// "n replaced", in place of the count until the next search.
    said: Option<String>,
    /// What the matches were found in: the text, the query and the options.
    searched: u64,
    /// The input to give the focus to, its text selected: 0 the query, 1 the
    /// replacement.
    focus: Option<usize>,
    /// When the bar last opened: `lint-tip-in` fades it in.
    opened_at: f64,
}

fn shared(ctx: &egui::Context) -> Shared {
    ctx.data(|d| d.get_temp::<Shared>(egui::Id::unique("find")).unwrap_or_default())
}

/// Takes the first press of `key` whose modifiers `ok` accepts.
fn take(i: &mut egui::InputState, key: Key, ok: impl Fn(Modifiers) -> bool) -> Option<Modifiers> {
    let at = i.events.iter().position(|e| matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && ok(*modifiers)))?;
    match i.events.remove(at) {
        Event::Key { modifiers, .. } => Some(modifiers),
        _ => None,
    }
}

impl Find {
    fn pattern(&self, opts: [bool; 3]) -> Option<Result<Regex, regex::Error>> {
        if self.query.is_empty() {
            return None;
        }
        let src = if opts[2] { self.query.clone() } else { regex::escape(&self.query) };
        Some(RegexBuilder::new(&src).multi_line(true).case_insensitive(!opts[0]).build())
    }

    /// Finds every match and makes current the first at or after `from`.
    fn search(&mut self, text: &str, from: usize, opts: [bool; 3]) {
        self.matches.clear();
        self.error = false;
        self.said = None;
        match self.pattern(opts) {
            Some(Ok(re)) => {
                // A word is what Ctrl and an arrow step over: letters, digits
                // and underscores.
                let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                let mut at = 0;
                while at <= text.len() {
                    let Some(m) = re.find_at(text, at) else { break };
                    let whole = !opts[1] || (!word(text[..m.start()].chars().next_back()) && !word(text[m.end()..].chars().next()));
                    // A match of nothing (^, a*) lights nothing and would
                    // never move on.
                    if m.is_empty() || !whole {
                        at = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
                        continue;
                    }
                    self.matches.push(m.range());
                    at = m.end();
                    if self.matches.len() > MAX_COUNTED {
                        break;
                    }
                }
            }
            Some(Err(_)) => self.error = true,
            None => {}
        }
        self.current = (!self.matches.is_empty()).then(|| self.matches.iter().position(|m| m.start >= from).unwrap_or(0));
    }

    fn key(&self, text: &str, opts: [bool; 3]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, &self.query, opts).hash(&mut h);
        h.finish()
    }

    /// Ctrl+F, Ctrl+H: a selection on one line is what to look for, as in
    /// every editor; one over several lines is not a query anyone means.
    fn show(&mut self, ctx: &egui::Context, field: &CodeField, replace: bool) {
        let sh = shared(ctx);
        let sel = field.selected();
        let picked = &field.text[sel.clone()];
        if !picked.is_empty() && !picked.contains('\n') {
            self.query = if sh.opts[2] { regex::escape(picked) } else { picked.to_string() };
        } else if self.query.is_empty() {
            self.query = sh.last.clone();
        }
        self.replacing = replace || (self.replacing && self.open);
        if !self.open {
            self.opened_at = ctx.input(|i| i.time);
        }
        self.open = true;
        self.search(&field.text, sel.start, sh.opts);
        self.searched = self.key(&field.text, sh.opts);
        self.focus = Some(if replace && !self.query.is_empty() { 1 } else { 0 });
    }

    fn close(&mut self, field: &mut CodeField) {
        self.open = false;
        self.matches.clear();
        self.current = None;
        field.focus = true;
    }

    /// Steps to the next or previous match, and selects it in the field.
    fn go(&mut self, field: &mut CodeField, dir: isize) {
        let n = self.matches.len() as isize;
        if let Some(c) = self.current {
            let c = (c as isize + dir).rem_euclid(n) as usize;
            self.current = Some(c);
            field.reveal(self.matches[c].clone());
        }
    }

    /// What a match becomes: the text typed, or with $1, $<nom>, $& and $$
    /// read as a regular expression's replace reads them.
    fn replacement(&self, text: &str, m: &Range<usize>, opts: [bool; 3]) -> String {
        let Some(Ok(re)) = self.pattern(opts).filter(|_| opts[2]) else { return self.with.clone() };
        let Some(caps) = re.captures_at(text, m.start).filter(|c| c.get(0).is_some_and(|g| g.range() == *m)) else { return self.with.clone() };
        let refs = Regex::new(r"\$(\$|&|\d{1,2}|<([^>]*)>)").unwrap();
        refs.replace_all(&self.with, |r: &regex::Captures| {
            let what = &r[1];
            if what == "$" {
                return "$".to_string();
            }
            if what == "&" {
                return caps[0].to_string();
            }
            if let Some(name) = r.get(2) {
                return caps.name(name.as_str()).map_or("", |g| g.as_str()).to_string();
            }
            let k: usize = what.parse().unwrap_or(0);
            if k > 0 && k < caps.len() { caps.get(k).map_or("", |g| g.as_str()).to_string() } else { r[0].to_string() }
        })
        .into_owned()
    }

    fn replace_one(&mut self, field: &mut CodeField, opts: [bool; 3]) {
        let Some(m) = self.current.map(|c| self.matches[c].clone()) else { return };
        if field.read_only {
            return;
        }
        let text = self.replacement(&field.text, &m, opts);
        field.replace((m.start, m.end), &text);
        self.search(&field.text, m.start + text.len(), opts);
        self.searched = self.key(&field.text, opts);
        if let Some(c) = self.current {
            field.reveal(self.matches[c].clone());
        }
    }

    /// One edit over the stretch from the first match to the last: one
    /// Ctrl+Z gives it all back, and the text around is not retyped.
    fn replace_all(&mut self, field: &mut CodeField, opts: [bool; 3]) {
        if field.read_only || self.matches.is_empty() {
            return;
        }
        let (first, last) = (self.matches[0].start, self.matches[self.matches.len() - 1].end);
        let mut out = String::new();
        let mut at = first;
        for m in &self.matches {
            out.push_str(&field.text[at..m.start]);
            out.push_str(&self.replacement(&field.text, m, opts));
            at = m.end;
        }
        let n = self.matches.len();
        field.replace((first, last), &out);
        self.search(&field.text, first, opts);
        self.searched = self.key(&field.text, opts);
        self.said = Some(tr(format!("{n} replaced"), format!("{n} remplacé{}", if n > 1 { "s" } else { "" })));
    }

    /// The keys, the bar over the field's `area`, and the matches handed to
    /// the field to light. `typing` is whether the field has the focus.
    /// Answers whether a replacement changed the text.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, field: &mut CodeField, area: Rect, typing: bool) -> bool {
        let undo = field.edits();
        let ctx = ui.ctx().clone();
        let mut sh = shared(&ctx);
        let ids = [ui.make_persistent_id("find-q"), ui.make_persistent_id("find-r")];
        let in_bar = if self.open { ui.memory(|m| ids.iter().position(|id| m.has_focus(*id))) } else { None };
        if typing {
            let plain = |m: Modifiers| m.command && !m.alt && !m.shift;
            if let Some(k) = ui.input_mut(|i| take(i, Key::F, plain).map(|_| false).or_else(|| take(i, Key::H, plain).map(|_| true))) {
                self.show(&ctx, field, k);
            } else if self.open && let Some(m) = ui.input_mut(|i| take(i, Key::F3, |_| true)) {
                self.go(field, if m.shift { -1 } else { 1 });
            } else if self.open && ui.input_mut(|i| take(i, Key::Escape, |_| true)).is_some() {
                // The bar is what was opened last over the field: it goes first.
                self.close(field);
            }
        }
        if !self.open {
            field.found = (vec![], None);
            return false;
        }
        // The bar's keys are its own, taken before its inputs see them.
        if let Some(which) = in_bar {
            let mod_ = |m: Modifiers| m.command;
            if ui.input_mut(|i| take(i, Key::Escape, |_| true)).is_some() {
                self.close(field);
                field.found = (vec![], None);
                return field.edits() != undo;
            } else if ui.input_mut(|i| take(i, Key::Enter, |m| mod_(m) && m.alt)).is_some() {
                self.replace_all(field, sh.opts);
            } else if ui.input_mut(|i| take(i, Key::Enter, |m| m.alt)).is_some() {
                // Alt+Enter: the matches as selections of their own.
                if !self.matches.is_empty() {
                    let picked: Vec<Range<usize>> = self.matches.iter().take(MAX_COUNTED).cloned().collect();
                    self.close(field);
                    field.select_all(&picked);
                    field.found = (vec![], None);
                    return field.edits() != undo;
                }
            } else if which == 1 && ui.input_mut(|i| take(i, Key::Enter, |_| true)).is_some() {
                self.replace_one(field, sh.opts);
            } else if let Some(m) = ui.input_mut(|i| take(i, Key::Enter, |_| true).or_else(|| take(i, Key::F3, |_| true))) {
                self.go(field, if m.shift { -1 } else { 1 });
            } else if let Some(h) = ui.input_mut(|i| take(i, Key::F, |m| mod_(m) && !m.alt).map(|_| false).or_else(|| take(i, Key::H, |m| mod_(m) && !m.alt).map(|_| true))) {
                self.show(&ctx, field, h);
            } else {
                for (k, (_, key)) in OPTIONS.iter().enumerate() {
                    if ui.input_mut(|i| take(i, *key, |m| m.alt && !m.command)).is_some() {
                        // Some systems also type the letter.
                        let letter = format!("{key:?}").to_lowercase();
                        ui.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(t) if t.eq_ignore_ascii_case(&letter))));
                        sh.opts[k] = !sh.opts[k];
                    }
                }
            }
        }
        if !self.open {
            return field.edits() != undo;
        }

        // 6 px under the field's top, 18 from its right, fading
        // in as it opens.
        let now = ui.input(|i| i.time);
        let shown = kit::progress(ui, now, self.opened_at, 0.0, kit::DUR, kit::ease);
        let mut painter = ui.painter_at(area);
        painter.multiply_opacity(shown);
        let opacity = ui.opacity();
        ui.multiply_opacity(shown);
        let tw = |t: &str, f: egui::FontId| painter.layout_no_wrap(t.to_string(), f, Color32::WHITE).size().x;
        let n = self.matches.len();
        let count = if self.error {
            tr("Invalid expression", "Expression invalide").to_string()
        } else if let Some(s) = &self.said {
            s.clone()
        } else if self.query.is_empty() {
            String::new()
        } else if n == 0 {
            tr("No results", "Aucun résultat").into()
        } else if n > MAX_COUNTED {
            let at = self.current.unwrap_or(0) + 1;
            tr(format!("{at} of more than {MAX_COUNTED}"), format!("{at} sur plus de {MAX_COUNTED}"))
        } else {
            let at = self.current.unwrap_or(0) + 1;
            tr(format!("{at} of {n}"), format!("{at} sur {n}"))
        };
        let opt_w: Vec<f32> = OPTIONS.iter().map(|(l, _)| (tw(l, mono(11.0, 400)) + 8.0 + 2.0).max(22.0)).collect();
        let count_w = (tw(&count, sans(11.0, 400)) + 8.0).max(64.0);
        let tiny = |t: &str| 1.0 + 7.0 + tw(t, sans(12.0, 450)) + 7.0 + 1.0;
        let row1_fixed = opt_w.iter().sum::<f32>() + count_w + 3.0 * 24.0 + 7.0 * 2.0;
        let (replace, all_label) = (tr("Replace", "Remplacer"), tr("All", "Tout"));
        let row2_fixed = tiny(replace) + tiny(all_label) + 2.0 * 2.0;
        let fixed = if self.replacing { row1_fixed.max(row2_fixed) } else { row1_fixed };
        let natural = (row1_fixed + 180.0).max(if self.replacing { row2_fixed + 180.0 } else { 0.0 });
        let chrome = 1.0 + 3.0 + 24.0 + 2.0 + 3.0 + 1.0;
        let rows_w = natural.min(area.width() - 36.0 - chrome).max(fixed + 60.0);
        let h = 1.0 + 3.0 + 24.0 + if self.replacing { 3.0 + 24.0 } else { 0.0 } + 3.0 + 1.0;
        let bar = Rect::from_min_size(pos2(area.right() - 18.0 - chrome - rows_w, area.top() + 6.0), vec2(chrome + rows_w, h));
        let _ = ui.interact(bar, ui.scope_id().with("find-bar"), Sense::click());
        kit::surface(&painter, bar, kit::RADIUS, p);
        painter.rect_filled(bar.shrink(1.0), kit::RADIUS - 1.0, p.bg_elevated);
        painter.rect_stroke(bar, kit::RADIUS, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let inner = bar.shrink(4.0);
        let none = n == 0;
        // The hover's ground and ink come in over
        // `DUR`; disabled, they are at 0.4 and nothing happens.
        let clicked = |ui: &mut egui::Ui, r: Rect, id: &str, off: bool| {
            let id = ui.scope_id().with(("find", id));
            let resp = ui.interact(r, id, Sense::click());
            let hover = kit::fade(ui, id, resp.hovered() && !off);
            painter.rect_filled(r, kit::RADIUS_SM, p.bg_hover.gamma_multiply(hover));
            if resp.hovered() && !off {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let c = if off { p.text_dim.gamma_multiply(0.4) } else { kit::mix(p.text_dim, p.text, hover) };
            (c, resp.clicked() && !off)
        };
        // The 12 px chevrons, turned by `turn` degrees about their middle.
        let chevron = |c: Color32, at: egui::Pos2, pts: [(f32, f32); 3], turn: f32| {
            let (sin, cos) = turn.to_radians().sin_cos();
            let pts = pts.iter().map(|(x, y)| at + vec2((x - 6.0) * cos - (y - 6.0) * sin, (x - 6.0) * sin + (y - 6.0) * cos)).collect();
            painter.add(egui::Shape::line(pts, Stroke::new(1.4, c)));
        };

        // The chevron turns down while the replace row shows.
        let more = Rect::from_min_size(inner.min, vec2(24.0, 24.0));
        let (c, more_clicked) = clicked(ui, more, "more", false);
        let turn = kit::fade(ui, ui.scope_id().with("find-more-turn"), self.replacing) * 90.0;
        chevron(c, more.center(), [(4.5, 2.5), (8.0, 6.0), (4.5, 9.5)], turn);

        let x0 = more.right() + 2.0;
        let input_w = rows_w - row1_fixed;
        let mut x = x0;
        let row = |top: f32| top + 12.0;
        let input = |ui: &mut egui::Ui, r: Rect, k: usize, text: &mut String, hint: &str, focus: &mut Option<usize>| {
            // 7 px in.
            let resp = kit::input(ui, &painter, p, r, ids[k], text, hint, mono(12.0, 400), vec2(8.0, 0.0), true, None);
            if *focus == Some(k) {
                *focus = None;
                resp.request_focus();
                let mut st = egui::TextEdit::load_state(ui.ctx(), ids[k]).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
                st.store(ui.ctx(), ids[k]);
            }
            resp.changed()
        };
        let top1 = inner.top();
        let q_rect = Rect::from_min_size(pos2(x, top1), vec2(input_w, 24.0));
        let typed = input(ui, q_rect, 0, &mut self.query, tr("Find", "Rechercher"), &mut self.focus);
        x = q_rect.right() + 2.0;
        let mut toggled = false;
        for (k, (label, _)) in OPTIONS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, row(top1) - 11.0), vec2(opt_w[k], 22.0));
            let id = ui.scope_id().with(("find-opt", k));
            let resp = ui.interact(r, id, Sense::click());
            // Ground and ink move over `DUR`, to the hover's and to the
            // pressed one's, which wins; the border does not.
            let hover = kit::fade(ui, id.with("hover"), resp.hovered());
            let pressed = kit::fade(ui, id.with("pressed"), sh.opts[k]);
            let fill = kit::mix(p.bg_hover.gamma_multiply(hover), p.accent_soft, pressed);
            let c = kit::mix(kit::mix(p.text_faint, p.text, hover), p.accent, pressed);
            let edge = if sh.opts[k] { p.accent.gamma_multiply(0.4) } else { Color32::TRANSPARENT };
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            painter.rect(r, kit::RADIUS_SM, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
            painter.text(r.center(), Align2::CENTER_CENTER, *label, mono(11.0, 400), c);
            if resp.clicked() {
                sh.opts[k] = !sh.opts[k];
                toggled = true;
                self.focus = Some(0);
            }
            x = r.right() + 2.0;
        }
        let count_color = if !self.query.is_empty() && none && self.said.is_none() { p.warn } else { p.text_faint };
        painter.text(pos2(x + count_w / 2.0, row(top1)), Align2::CENTER_CENTER, &count, sans(11.0, 400), count_color);
        x += count_w + 2.0;
        let prev = Rect::from_min_size(pos2(x, top1), vec2(24.0, 24.0));
        let (c, go_prev) = clicked(ui, prev, "prev", none);
        chevron(c, prev.center(), [(2.5, 7.5), (6.0, 4.0), (9.5, 7.5)], 0.0);
        let next = prev.translate(vec2(26.0, 0.0));
        let (c, go_next) = clicked(ui, next, "next", none);
        chevron(c, next.center(), [(2.5, 4.5), (6.0, 8.0), (9.5, 4.5)], 0.0);
        let shut = next.translate(vec2(26.0, 0.0));
        let (c, close) = clicked(ui, shut, "close", false);
        painter.text(shut.center(), Align2::CENTER_CENTER, "×", sans(14.0, 400), c);

        let (mut one, mut all) = (false, false);
        if self.replacing {
            let top2 = top1 + 24.0 + 3.0;
            let r_rect = Rect::from_min_size(pos2(x0, top2), vec2(rows_w - row2_fixed, 24.0));
            input(ui, r_rect, 1, &mut self.with, tr("Replace with", "Remplacer par"), &mut self.focus);
            let mut bx = r_rect.right() + 2.0;
            for (label, hit) in [(replace, &mut one), (all_label, &mut all)] {
                let r = Rect::from_min_size(pos2(bx, row(top2) - 10.0), vec2(tiny(label), 20.0));
                let (c, yes) = clicked(ui, r, label, none);
                painter.text(r.center(), Align2::CENTER_CENTER, label, sans(12.0, 450), c);
                *hit = yes;
                bx = r.right() + 2.0;
            }
        }

        ui.set_opacity(opacity);

        if typed {
            sh.last = self.query.clone();
            self.search(&field.text, field.selected().start, sh.opts);
            if let Some(c) = self.current {
                field.reveal(self.matches[c].clone());
            }
        } else if toggled || self.searched != self.key(&field.text, sh.opts) {
            // The options changed, or the code under the matches: typed,
            // formatted, replaced, undone.
            let from = self.current.map_or(field.selected().start, |c| self.matches[c].start);
            self.search(&field.text, from, sh.opts);
        }
        self.searched = self.key(&field.text, sh.opts);
        if go_prev || go_next {
            self.go(field, if go_prev { -1 } else { 1 });
        }
        if one {
            self.replace_one(field, sh.opts);
        }
        if all {
            self.replace_all(field, sh.opts);
        }
        if more_clicked {
            self.replacing = !self.replacing;
            self.focus = Some(usize::from(self.replacing));
        }
        if close {
            self.close(field);
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("find"), sh));
        field.found = if self.open { (self.matches.clone(), self.current) } else { (vec![], None) };
        field.edits() != undo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, query: &str, opts: [bool; 3]) -> Vec<&'a str> {
        let mut f = Find { query: query.into(), ..Default::default() };
        f.search(text, 0, opts);
        f.matches.iter().map(|m| &text[m.clone()]).collect()
    }

    #[test]
    fn the_options_narrow_what_is_found() {
        let t = "select a.Col, col_x, col FROM t";
        assert_eq!(found(t, "col", [false; 3]), ["Col", "col", "col"]);
        assert_eq!(found(t, "col", [true, false, false]), ["col", "col"]);
        assert_eq!(found(t, "col", [false, true, false]), ["Col", "col"]);
        assert_eq!(found(t, r"c\w+", [true, false, true]), ["ct", "col_x", "col"]);
        // Dots are dots unless it is an expression; nothing matched is skipped.
        assert_eq!(found("a.b ab", "a.b", [false; 3]), ["a.b"]);
        assert_eq!(found("ab", "x*", [false, false, true]), Vec::<&str>::new());
        let mut f = Find { query: "(".into(), ..Default::default() };
        f.search("(", 0, [false, false, true]);
        assert!(f.error);
    }

    #[test]
    fn a_replacement_reads_the_groups() {
        let mut f = Find { query: r"(?<t>\w+)\.(\w+)".into(), with: "$2 de $<t> ($&, $$, $9)".into(), ..Default::default() };
        let opts = [false, false, true];
        let text = "x a.b y";
        f.search(text, 0, opts);
        assert_eq!(f.replacement(text, &f.matches[0], opts), "b de a (a.b, $, $9)");
        // Without the expression, the text typed, as typed.
        f.query = "a.b".into();
        f.search(text, 0, [false; 3]);
        assert_eq!(f.replacement(text, &f.matches[0], [false; 3]), "$2 de $<t> ($&, $$, $9)");
    }

    #[test]
    fn replacing_all_is_one_edit() {
        let mut field = CodeField::new("a x a x a".into(), false);
        let mut f = Find { query: "a".into(), with: "bb".into(), ..Default::default() };
        f.search(&field.text.clone(), 0, [false; 3]);
        f.replace_all(&mut field, [false; 3]);
        assert_eq!(field.text, "bb x bb x bb");
        assert_eq!(f.said.as_deref(), Some("3 remplacés"));
        f.query = "x".into();
        f.search(&field.text.clone(), 0, [false; 3]);
        f.replace_one(&mut field, [false; 3]);
        assert_eq!(field.text, "bb bb bb x bb");
        assert_eq!(f.current, Some(0));
    }
}
