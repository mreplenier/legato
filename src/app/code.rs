//! The code field: the editor's text, drawn as the page's `.editor-code`
//! draws it — JetBrains Mono 13 px on 1.55 lines, the gutter's numbers, the
//! tokens' colours — and edited in place. Only the lines in sight are laid
//! out; the font's fixed advance turns a column into a pixel and back.

use std::ops::Range;

use eframe::egui::{self, Align2, Color32, Event, Key, Pos2, Rect, Sense, Stroke, pos2};

use super::highlight::{self, Class, Token};

mod multi;
use super::theme::{Palette, mono};

const SIZE: f32 = 13.0;
/// A line at `--fs-code`, the editor's; a field of another size has its
/// own (`CodeField::size`).
pub const LINE: f32 = SIZE * 1.55;
const PAD_TOP: f32 = 12.0;
const PAD_RIGHT: f32 = 14.0;
const TAB: usize = 4;

pub struct CodeField {
    pub text: String,
    /// The caret and the other end of the selection, as byte offsets.
    caret: usize,
    anchor: usize,
    /// The column the caret goes back to on the lines it crosses.
    want_col: Option<usize>,
    scroll: egui::Vec2,
    undo: Vec<(String, usize, usize)>,
    redo: Vec<(String, usize, usize)>,
    steps: u64,
    /// When the last typing happened, to group it into one undo step.
    typed_at: f64,
    tokens: Option<(u64, Vec<Token>)>,
    pub read_only: bool,
    /// The font's size: `--fs-code`, or `--fs-xs` in a `.cp-code-wrap`.
    pub size: f32,
    /// The caret moved or the text changed: scroll it into sight.
    follow: bool,
    /// Give the field the focus on its next frame, as the editor does on open.
    pub focus: bool,
    /// The lint's remarks on the text as it is.
    pub marks: Vec<Mark>,
    /// Where the text was drawn last: the code's left edge, a column's
    /// width, the field's top.
    geo: (f32, f32, f32),
    /// Where the pointer has rested since when, for the lint's card.
    hover: Option<(Pos2, f64)>,
    /// Since when the lint's card has been up: it fades in as it appears,
    /// not as it moves from one remark to the next.
    tip_since: Option<f64>,
    /// What the find bar found, and which of it is current.
    pub found: (Vec<Range<usize>>, Option<usize>),
    /// Bring this byte into sight as find.js and multicaret.js do: a third
    /// down when it is out of sight or within 24 px of an edge.
    reveal_at: Option<usize>,
    /// The carets besides the primary (multi.rs).
    extra: Vec<multi::Sel>,
    /// Where an Alt+Maj drag started, as a line and a column.
    column_from: Option<(usize, usize)>,
    /// When the carets last moved or the text changed: their blink starts
    /// over from there, as a text area's does.
    blink_since: f64,
    /// This frame's time, for what edits outside of `ui`'s arguments.
    now: f64,
}

/// A lint remark on some words: byte offsets, its level (0 info, 1 warn,
/// 2 error) and what the card says of it.
#[derive(Clone)]
pub struct Mark {
    pub from: usize,
    pub to: usize,
    pub level: u8,
    /// Trailing blanks: shown as a ground, not underlined.
    pub blank: bool,
    pub rule: String,
    pub message: String,
}

/// UTF-16 units of `text` to a byte offset, as the lint counts them.
pub fn byte_of_utf16(text: &str, units: usize) -> usize {
    let mut n = 0;
    for (i, ch) in text.char_indices() {
        if n >= units {
            return i;
        }
        n += ch.len_utf16();
    }
    text.len()
}

/// The keys the focused field `id` keeps from egui's focus moves: Tab and
/// the arrows always; Escape only when something over the field closes on
/// it (`escape`) — else egui lets the focus go on it, and the panel
/// around closes.
fn hold_focus(ui: &egui::Ui, id: egui::Id, escape: bool) {
    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape }));
}

/// What the field did this frame.
#[derive(Default)]
pub struct Outcome {
    pub changed: bool,
    pub focused: bool,
    /// What was typed, when typing is what changed the text.
    pub typed: Option<String>,
    /// A character was deleted backwards.
    pub erased: bool,
    /// The caret was put somewhere by the mouse, or moved by a key.
    pub moved: bool,
}

impl CodeField {
    pub fn new(text: String, read_only: bool) -> CodeField {
        CodeField { text, caret: 0, anchor: 0, want_col: None, scroll: egui::Vec2::ZERO, undo: vec![], redo: vec![], steps: 0, typed_at: 0.0, tokens: None, read_only, size: SIZE, follow: false, focus: true, marks: vec![], hover: None, tip_since: None, geo: (0.0, 1.0, 0.0), found: (vec![], None), reveal_at: None, extra: vec![], column_from: None, blink_since: 0.0, now: 0.0 }
    }

    fn line_starts(&self) -> Vec<usize> {
        std::iter::once(0).chain(self.text.match_indices('\n').map(|(i, _)| i + 1)).collect()
    }

    fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    /// How many undo steps were ever taken: it moves with every edit that is
    /// not typing.
    pub fn edits(&self) -> u64 {
        self.steps
    }

    pub fn selected(&self) -> Range<usize> {
        self.selection()
    }

    /// Selects `r` and brings it into sight, the focus left where it is.
    pub fn reveal(&mut self, r: Range<usize>) {
        (self.anchor, self.caret) = (r.start, r.end);
        self.want_col = None;
        self.extra.clear();
        self.reveal_at = Some(r.start);
    }

    /// The line holding byte `at`, and its start.
    fn line_of(starts: &[usize], at: usize) -> usize {
        starts.partition_point(|&s| s <= at) - 1
    }

    fn line_end(&self, starts: &[usize], line: usize) -> usize {
        starts.get(line + 1).map_or(self.text.len(), |s| s - 1)
    }

    /// The column a byte of a line sits at, tabs expanded.
    fn col_of(line: &str, byte: usize) -> usize {
        line[..byte.min(line.len())].chars().fold(0, |c, ch| if ch == '\t' { (c / TAB + 1) * TAB } else { c + 1 })
    }

    /// The byte of a line nearest to a column.
    fn byte_at(line: &str, col: usize) -> usize {
        let mut c = 0;
        for (i, ch) in line.char_indices() {
            let next = if ch == '\t' { (c / TAB + 1) * TAB } else { c + 1 };
            if col < next && col - c < next - col {
                return i;
            }
            if col < next {
                return i + ch.len_utf8();
            }
            c = next;
        }
        line.len()
    }

    fn token_list(&mut self, recipe_type: &str) -> &[Token] {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.text.hash(&mut h);
        recipe_type.hash(&mut h);
        let key = h.finish();
        if self.tokens.as_ref().is_none_or(|(k, _)| *k != key) {
            self.tokens = Some((key, highlight::tokens(&self.text, recipe_type)));
        }
        &self.tokens.as_ref().unwrap().1
    }

    fn snapshot(&mut self) {
        self.undo.push((self.text.clone(), self.caret, self.anchor));
        self.steps += 1;
        if self.undo.len() > 500 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Replaces the selection with `s`. Typing within a second is one undo
    /// step; anything else is its own.
    fn insert(&mut self, s: &str, now: f64, typing: bool) {
        if self.read_only {
            return;
        }
        if !typing || now - self.typed_at > 1.0 || self.undo.is_empty() {
            self.snapshot();
        }
        self.typed_at = if typing { now } else { 0.0 };
        let r = self.selection();
        let before = self.text.clone();
        self.text.replace_range(r.clone(), s);
        self.marks = self::shift(&self.marks, &before, &self.text);
        self.extra.clear();
        self.caret = r.start + s.len();
        self.anchor = self.caret;
        self.want_col = None;
        self.follow = true;
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The caret is alone, with no selection.
    pub fn collapsed(&self) -> bool {
        self.caret == self.anchor
    }

    /// Replaces `range` with `text`, as one step undo takes back, the caret
    /// after it.
    pub fn replace(&mut self, range: (usize, usize), text: &str) {
        self.put(range.0..range.1, text, 0.0, false, None);
    }

    /// Replaces `range` with `s`, then selects `select` if given.
    fn put(&mut self, range: Range<usize>, s: &str, now: f64, typing: bool, select: Option<(usize, usize)>) {
        (self.anchor, self.caret) = (range.start, range.end);
        self.insert(s, now, typing);
        if let Some(sel) = select {
            (self.anchor, self.caret) = sel;
        }
    }

    /// codekeys.js on one typed character: a bracket or a quote closed as it
    /// is opened, a selection wrapped rather than replaced, a closer typed
    /// over when it is already there, a closing bracket alone on its line put
    /// back under the line that opened it. Answers whether the text changed,
    /// or None when the character is typed as is.
    fn type_char(&mut self, c: char, now: f64) -> Option<bool> {
        let Range { start: s, end } = self.selection();
        let at = self.text[s..].chars().next();
        let quote = c == '\'' || c == '"';
        if let Some(close) = pair(c) {
            if s != end {
                let wrapped = format!("{c}{}{close}", &self.text[s..end]);
                self.put(s..end, &wrapped, now, true, Some((s + 1, end + 1)));
                return Some(true);
            }
            if quote && at == Some(c) {
                self.move_to(s + 1, false);
                return Some(false);
            }
            // A quote is closed only where a string can start: the apostrophe
            // of "l'année" in a comment is not one. In front of a word the
            // pair would land around nothing the person meant.
            if quote && self.text[..s].ends_with(|b: char| b.is_ascii_alphanumeric() || "_'\"".contains(b)) {
                return None;
            }
            if at.is_some_and(|a| a.is_ascii_alphanumeric() || a == '_' || a == '$') {
                return None;
            }
            self.put(s..s, &format!("{c}{close}"), now, true, Some((s + 1, s + 1)));
            return Some(true);
        }
        if s != end || !")]}".contains(c) {
            return None;
        }
        let line_start = self.text[..s].rfind('\n').map_or(0, |i| i + 1);
        let lead = &self.text[line_start..s];
        if let Some(open) = open_at(&self.text, s)
            && open < line_start
            && pair(self.text.as_bytes()[open] as char) == Some(c)
            && lead.bytes().all(|b| b == b' ' || b == b'\t')
        {
            let indent = indent_of(&self.text, open);
            if lead != indent {
                let over = if at == Some(c) { s + 1 } else { s };
                self.put(line_start..over, &format!("{indent}{c}"), now, true, None);
                return Some(true);
            }
        }
        if at == Some(c) {
            self.move_to(s + 1, false);
            return Some(false);
        }
        None
    }

    /// Enter keeps the line's indentation, and the brackets' depth: after an
    /// opening bracket the next line is one step in, and a closing bracket
    /// that ends up at the start of a line goes back to the line that opened
    /// it. The blanks on either side of the caret would end one line and
    /// start the other: they go.
    fn enter(&mut self, now: f64) {
        let Range { start: s, end } = self.selection();
        let t = &self.text;
        let blank = |b: u8| b == b' ' || b == b'\t';
        let line_start = t[..s].rfind('\n').map_or(0, |i| i + 1);
        let own = t[line_start..s].bytes().take_while(|&b| blank(b)).count();
        let own = t[line_start..line_start + own].to_string();
        let from = s - t[line_start..s].bytes().rev().take_while(|&b| blank(b)).count();
        let to = end + t[end..].bytes().take_while(|&b| blank(b)).count();
        let open = open_at(t, from);
        let base = open.map_or_else(|| own.clone(), |o| indent_of(t, o));
        let closes = open.is_some_and(|o| t[to..].chars().next() == pair(t.as_bytes()[o] as char));
        let start = if from == line_start { s } else { from };
        if open.is_some_and(|o| o + 1 == from) {
            let inner = format!("{base}{INDENT}");
            if closes {
                let at = start + 1 + inner.len();
                self.put(start..to, &format!("\n{inner}\n{base}"), now, false, Some((at, at)));
            } else {
                self.put(start..to, &format!("\n{inner}"), now, false, None);
            }
        } else {
            self.put(start..to, &format!("\n{}", if closes { &base } else { &own }), now, false, None);
        }
    }

    /// Tab (`dir` 1) and Maj+Tab (-1). A caret alone gets four spaces; a
    /// selection moves every line it touches, and Maj+Tab the caret's line.
    /// A selection that ends at the very start of a line does not touch that
    /// line. Answers whether the text changed.
    fn shift_indent(&mut self, dir: isize, now: f64) -> bool {
        let Range { start: s, end } = self.selection();
        if dir > 0 && s == end {
            self.insert(INDENT, now, false);
            return true;
        }
        let t = &self.text;
        let from = t[..s].rfind('\n').map_or(0, |i| i + 1);
        let to = if end > s && t[..end].ends_with('\n') { end - 1 } else { end };
        let stop = t[to..].find('\n').map_or(t.len(), |i| to + i);
        let lines: Vec<&str> = t[from..stop].split('\n').collect();
        let moved: Vec<String> = lines
            .iter()
            .map(|l| match dir {
                1 if !l.is_empty() => format!("{INDENT}{l}"),
                1 => String::new(),
                _ => {
                    let spaces = l.bytes().take(4).take_while(|&b| b == b' ').count();
                    l[if spaces > 0 { spaces } else { usize::from(l.starts_with('\t')) }..].to_string()
                }
            })
            .collect();
        let block = moved.join("\n");
        if block == t[from..stop] {
            return false;
        }
        // The selection goes back on the same text: its start moves with the
        // first line, its end with the whole block.
        let grow = |by: isize, at: usize| (at as isize + by) as usize;
        let start = if s == from { from } else { from.max(grow(moved[0].len() as isize - lines[0].len() as isize, s)) };
        let new_end = if s == end { start } else { grow(block.len() as isize - (stop - from) as isize, end) };
        self.put(from..stop, &block, now, false, Some((start, new_end)));
        true
    }

    /// Where byte `at` is drawn: the bottom-left of its line.
    pub fn screen_pos(&self, at: usize) -> Pos2 {
        let lh = self.size * 1.55;
        let (left, cw, top) = self.geo;
        let starts = self.line_starts();
        let line = Self::line_of(&starts, at);
        let end = self.line_end(&starts, line);
        let col = Self::col_of(&self.text[starts[line]..end], at - starts[line]);
        pos2(left + col as f32 * cw - self.scroll.x, top + PAD_TOP + (line + 1) as f32 * lh - self.scroll.y)
    }

    /// Replaces the whole text, as one step undo takes back.
    pub fn replace_all(&mut self, text: String) {
        self.snapshot();
        self.marks = shift(&self.marks, &self.text, &text);
        self.text = text;
        self.extra.clear();
        self.caret = self.caret.min(self.text.len());
        while !self.text.is_char_boundary(self.caret) {
            self.caret -= 1;
        }
        self.anchor = self.caret;
        self.follow = true;
    }

    fn prev_char(&self, at: usize) -> usize {
        self.text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next_char(&self, at: usize) -> usize {
        self.text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
    }

    /// The run of one kind a double click takes: the word, the blanks or the
    /// punctuation under the pointer.
    fn word_at(&self, at: usize) -> Range<usize> {
        let (t, a) = (&self.text, &self.text[at..]);
        let Some(k) = a.chars().next().filter(|&c| c != '\n').or_else(|| t[..at].chars().next_back()).map(kind) else { return at..at };
        let start = at - t[..at].chars().rev().take_while(|&c| kind(c) == k).map(char::len_utf8).sum::<usize>();
        let end = at + a.chars().take_while(|&c| kind(c) == k).map(char::len_utf8).sum::<usize>();
        start..end
    }

    fn move_to(&mut self, at: usize, extend: bool) {
        self.caret = at;
        if !extend {
            self.anchor = at;
        }
        self.follow = true;
    }

    /// Called after `ui` on the same `ui`: the next Escape is for what is
    /// open over the field — a list, the find bar, several carets — and the
    /// field keeps its focus through it, as the page's capture keeps it.
    pub fn hold_escape(&self, ui: &egui::Ui) {
        hold_focus(ui, ui.make_persistent_id("code-field"), true);
    }

    /// Draws the field in `rect` and takes the keys while it has the focus.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, rect: Rect, recipe_type: &str) -> Outcome {
        let lh = self.size * 1.55;
        let id = ui.make_persistent_id("code-field");
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let focused = ui.memory(|m| m.has_focus(id));
        if resp.clicked() || resp.drag_started() || std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if focused {
            // Tab and the arrows are the field's, not focus moves.
            hold_focus(ui, id, false);
        }
        let painter = ui.painter_at(rect);
        let font = mono(self.size, 400);
        let cw = painter.layout_no_wrap("0".into(), font.clone(), p.text).size().x;
        let starts = self.line_starts();
        let digits = starts.len().to_string().len();
        let gut_w = digits as f32 * cw + 20.0;
        let code_left = rect.left() + digits as f32 * cw + 26.0;
        let now = ui.input(|i| i.time);
        self.now = now;
        self.geo = (code_left, cw, rect.top());
        let was = (self.caret, self.anchor, self.steps, self.extra.len(), self.text.len());
        let mut out = Outcome { focused, ..Default::default() };

        // The mouse: a click puts the caret, a drag selects, a double click
        // takes the word, Shift extends.
        let to_byte = |pos: Pos2, scroll: egui::Vec2, text: &str, starts: &[usize]| {
            let line = (((pos.y - rect.top() - PAD_TOP + scroll.y) / lh).floor().max(0.0) as usize).min(starts.len() - 1);
            let col = ((pos.x - code_left + scroll.x) / cw).round().max(0.0) as usize;
            let end = starts.get(line + 1).map_or(text.len(), |s| s - 1);
            starts[line] + Self::byte_at(&text[starts[line]..end], col)
        };
        // Alt+clic adds a caret, Alt+Maj and a drag a column of them.
        let point = |pos: Pos2, scroll: egui::Vec2| {
            let row = ((pos.y - rect.top() - PAD_TOP + scroll.y) / lh).floor().max(0.0) as usize;
            (row, ((pos.x - code_left + scroll.x) / cw).round().max(0.0) as usize)
        };
        if !resp.dragged() {
            self.column_from = None;
        }
        if let Some(pos) = resp.interact_pointer_pos() {
            let m = ui.input(|i| i.modifiers);
            let shift = m.shift;
            let at = to_byte(pos, self.scroll, &self.text, &starts);
            let alt = m.alt && !m.command;
            if alt && shift && (resp.drag_started() || resp.clicked()) {
                let from = point(ui.input(|i| i.pointer.press_origin()).unwrap_or(pos), self.scroll);
                self.column_from = Some(from);
                self.column(from, point(pos, self.scroll));
            } else if let Some(from) = self.column_from.filter(|_| resp.dragged()) {
                self.column(from, point(pos, self.scroll));
            } else if alt && (resp.drag_started() || resp.clicked()) {
                self.alt_click(at);
                out.moved = true;
            } else if resp.double_clicked() {
                let w = self.word_at(at);
                (self.anchor, self.caret) = (w.start, w.end);
            } else if resp.drag_started() || resp.clicked() {
                self.extra.clear();
                self.move_to(at, shift);
                out.moved = true;
            } else if resp.dragged() {
                self.caret = at;
                self.follow = true;
            }
            self.want_col = None;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            let (dx, dy) = ui.input(|i| (i.smooth_scroll_delta.x, i.smooth_scroll_delta.y));
            self.scroll.x = (self.scroll.x - dx).max(0.0);
            self.scroll.y = (self.scroll.y - dy).max(0.0);
        }

        if focused {
            let caret = self.caret;
            self.keys(ui, now, &mut out);
            out.moved |= !out.changed && self.caret != caret;
        }
        if was != (self.caret, self.anchor, self.steps, self.extra.len(), self.text.len()) {
            self.blink_since = now;
        }
        // `mc-blink`: lit for the first half of 1.06 s, from the last change;
        // several carets stand lit under reduced motion (`animation: none`).
        let lit = (super::kit::still() && !self.extra.is_empty()) || ((now - self.blink_since) / 0.53) as u64 % 2 == 0;

        // Within the text's extent, and the caret in sight after a move.
        let starts = self.line_starts();
        let view_h = rect.height() - PAD_TOP;
        let max_y = (starts.len() as f32 * lh + PAD_TOP * 2.0 - rect.height()).max(0.0);
        if self.follow {
            let line = Self::line_of(&starts, self.caret);
            let y = line as f32 * lh;
            if y < self.scroll.y {
                self.scroll.y = y;
            } else if y + lh > self.scroll.y + view_h - PAD_TOP {
                self.scroll.y = y + lh - view_h + PAD_TOP;
            }
            let end = self.line_end(&starts, line);
            let x = Self::col_of(&self.text[starts[line]..end], self.caret - starts[line]) as f32 * cw;
            let view_w = rect.right() - code_left - PAD_RIGHT;
            if x < self.scroll.x {
                self.scroll.x = (x - view_w / 3.0).max(0.0);
            } else if x > self.scroll.x + view_w {
                self.scroll.x = x - view_w * 2.0 / 3.0;
            }
            self.follow = false;
        }
        if let Some(start) = self.reveal_at.take() {
            let start = start.min(self.text.len());
            let line = Self::line_of(&starts, start);
            let end = self.line_end(&starts, line);
            let top = PAD_TOP + line as f32 * lh;
            let view_w = rect.right() - code_left;
            if top < self.scroll.y + 24.0 || top + lh > self.scroll.y + rect.height() - 24.0 {
                self.scroll.y = (top - rect.height() / 3.0).max(0.0);
            }
            let left = Self::col_of(&self.text[starts[line]..end], start - starts[line]) as f32 * cw;
            // A match is kept whole in sight; a caret is a point.
            let sel = self.selection();
            let width = if sel.start == start { (sel.end.min(end) - start) as f32 * cw } else { 0.0 };
            if left < self.scroll.x + 24.0 || left + width > self.scroll.x + view_w - 24.0 {
                self.scroll.x = (left - view_w / 3.0).max(0.0);
            }
        }
        self.scroll.y = self.scroll.y.clamp(0.0, max_y);
        // Sideways no further than the widest line, as a text area's
        // `scrollWidth` has it (its right padding left out).
        let widest = (0..starts.len()).map(|l| Self::col_of(&self.text[starts[l]..self.line_end(&starts, l)], usize::MAX)).max().unwrap_or(0);
        self.scroll.x = self.scroll.x.clamp(0.0, (widest as f32 * cw - (rect.right() - code_left)).max(0.0));

        // What is in sight, line by line.
        let first = (self.scroll.y / lh).floor() as usize;
        let shown = (rect.height() / lh).ceil() as usize + 1;
        let caret_line = Self::line_of(&starts, self.caret);
        // The current match, once selected, is shown by its ring alone, as
        // the page does while the find bar has the focus.
        let sel = Some(self.selection()).filter(|r| self.found.1.is_none_or(|c| self.found.0.get(c) != Some(r))).unwrap_or(0..0);
        let tokens = self.token_list(recipe_type).to_vec();
        let code_clip = painter.with_clip_rect(Rect::from_min_max(pos2(code_left, rect.top()), rect.max));
        let mut tk = tokens.partition_point(|t| t.end <= starts.get(first).copied().unwrap_or(0));
        for line in first..(first + shown).min(starts.len()) {
            let (ls, le) = (starts[line], self.line_end(&starts, line));
            let y = rect.top() + PAD_TOP + line as f32 * lh - self.scroll.y;
            // The gutter: numbers right-aligned 8 px from its edge.
            // `.lint-*`: the line's worst remark colours its number.
            let worst = self.marks.iter().filter(|m| m.from < le.max(ls + 1) && m.to >= ls).map(|m| m.level).max();
            let num_color = match worst {
                Some(2) => p.danger,
                Some(1) => p.warn,
                Some(_) => p.text_dim,
                // `markActive` runs on every `syncGutter`, focused or not.
                None if line == caret_line => p.text,
                None => p.text_faint,
            };
            painter.text(pos2(rect.left() + gut_w - 8.0, y + lh / 2.0), Align2::RIGHT_CENTER, (line + 1).to_string(), font.clone(), num_color);
            let text = &self.text[ls..le];
            // The selection on this line.
            if sel.start < sel.end && sel.start <= le && sel.end >= ls {
                let a = Self::col_of(text, sel.start.max(ls) - ls) as f32;
                let b = Self::col_of(text, sel.end.min(le) - ls) as f32 + if sel.end > le { 0.6 } else { 0.0 };
                let r = Rect::from_min_max(pos2(code_left + a * cw - self.scroll.x, y), pos2(code_left + b * cw - self.scroll.x, y + lh));
                code_clip.rect_filled(r, 0.0, p.accent.gamma_multiply(if p.dark { 0.34 } else { 0.24 }));
            }
            // `.editor-carets .sel`: the other carets' selections, a line end
            // drawn as one space.
            for r in &self.extra {
                let (a, b) = (r.a.min(r.h), r.a.max(r.h));
                if a < b && a <= le && b >= ls {
                    let x0 = Self::col_of(text, a.max(ls) - ls) as f32;
                    let x1 = Self::col_of(text, b.min(le) - ls) as f32 + if b > le { 1.0 } else { 0.0 };
                    let r = Rect::from_min_max(pos2(code_left + x0 * cw - self.scroll.x, y), pos2(code_left + x1 * cw - self.scroll.x, y + lh));
                    code_clip.rect_filled(r, 0.0, p.accent.gamma_multiply(if p.dark { 0.34 } else { 0.24 }));
                }
            }
            // The line's tokens, tabs expanded.
            let mut job = egui::text::LayoutJob::default();
            while tk < tokens.len() && tokens[tk].start < le {
                let t = tokens[tk];
                let (a, b) = (t.start.max(ls), t.end.min(le));
                if a < b {
                    let piece = self.text[a..b].replace('\t', &" ".repeat(TAB));
                    append_token(&mut job, &piece, t.class, p, self.size);
                }
                if t.end > le {
                    break;
                }
                tk += 1;
            }
            let galley = painter.layout_job(job);
            let base = y + (lh - galley.size().y) / 2.0;
            // `.editor-find .fm`: the matches on this line, amber, the
            // current one stronger and ringed, as tall as the glyphs.
            let (found, current) = &self.found;
            let first_found = found.partition_point(|m| m.end < ls);
            for (k, m) in found.iter().enumerate().skip(first_found).take_while(|(_, m)| m.start <= le) {
                let a = code_left + Self::col_of(text, m.start.max(ls) - ls) as f32 * cw - self.scroll.x;
                let b = code_left + Self::col_of(text, m.end.min(le) - ls) as f32 * cw - self.scroll.x;
                let r = Rect::from_min_max(pos2(a, base), pos2(b, base + galley.size().y));
                if Some(k) == *current {
                    code_clip.rect(r, 2.0, p.warn.gamma_multiply(0.5), Stroke::new(1.0, p.warn), egui::StrokeKind::Outside);
                } else {
                    code_clip.rect_filled(r, 2.0, p.warn.gamma_multiply(0.24));
                }
            }
            // `.editor-lint`: the remarks' words, wavy, 3 px under the text.
            for m in self.marks.iter().filter(|m| m.from < le && m.to > ls) {
                let a = code_left + Self::col_of(text, m.from.max(ls) - ls) as f32 * cw - self.scroll.x;
                let b = code_left + Self::col_of(text, m.to.min(le) - ls) as f32 * cw - self.scroll.x;
                if m.blank {
                    code_clip.rect_filled(Rect::from_min_max(pos2(a, y + 1.0), pos2(b, y + lh - 1.0)), 0.0, p.text_dim.gamma_multiply(0.22));
                    continue;
                }
                let (color, width) = match m.level {
                    2 => (p.danger, 1.5),
                    1 => (p.warn, 1.0),
                    _ => (p.text_dim, 1.0),
                };
                let uy = base + galley.size().y - 2.0 + 3.0;
                let pts: Vec<Pos2> = (0..=((b - a) / 2.0).ceil() as usize).map(|k| pos2(a + k as f32 * 2.0, uy + if k % 2 == 0 { 0.0 } else { 1.5 })).collect();
                code_clip.add(egui::Shape::line(pts, Stroke::new(width, color)));
            }
            let glyph_h = galley.size().y;
            code_clip.galley(pos2(code_left - self.scroll.x, base), galley, p.text);
            // The caret, accent, blinking while the field has the focus.
            // With several, `.editor-carets .mc`: 2 px each, as tall as the
            // glyphs, all on one clock.
            if focused && lit {
                if self.extra.is_empty() {
                    if line == caret_line {
                        let x = code_left + Self::col_of(text, self.caret - ls) as f32 * cw - self.scroll.x;
                        code_clip.vline(x, (y + 2.0)..=(y + lh - 2.0), Stroke::new(1.5, p.accent));
                    }
                } else {
                    for h in std::iter::once(self.caret).chain(self.extra.iter().map(|r| r.h)).filter(|h| (ls..=le).contains(h)) {
                        let x = code_left + Self::col_of(text, h - ls) as f32 * cw - self.scroll.x;
                        code_clip.rect_filled(Rect::from_min_max(pos2(x - 1.0, base), pos2(x + 1.0, base + glyph_h)), 0.0, p.accent);
                    }
                }
            }
        }
        if !self.card(ui, p, rect, code_left, cw, &starts, focused, now) {
            self.tip_since = None;
        }
        if focused {
            let left = 0.53 - (now - self.blink_since).rem_euclid(0.53);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        out
    }

    /// `.lint-tip`: what the remarks under the pointer, resting 280 ms, or
    /// under the caret after half a second without typing, say.
    /// Answers whether it is up.
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, ui: &egui::Ui, p: &Palette, rect: Rect, code_left: f32, cw: f32, starts: &[usize], focused: bool, now: f64) -> bool {
        let lh = self.size * 1.55;
        if self.marks.is_empty() {
            return false;
        }
        let byte_at = |pos: Pos2| {
            let line = ((pos.y - rect.top() - PAD_TOP + self.scroll.y) / lh).floor();
            if line < 0.0 || line as usize >= starts.len() {
                return None;
            }
            let line = line as usize;
            let end = starts.get(line + 1).map_or(self.text.len(), |s| s - 1);
            let col = ((pos.x - code_left + self.scroll.x) / cw).floor().max(0.0) as usize;
            Some(starts[line] + Self::byte_at(&self.text[starts[line]..end], col))
        };
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        self.hover = match (pointer, self.hover) {
            (Some(at), Some((was, since))) if at.distance(was) < 2.0 => Some((was, since)),
            (Some(at), _) => Some((at, now)),
            (None, _) => None,
        };
        let under_pointer = self.hover.filter(|(_, since)| now - since >= 0.28).and_then(|(at, _)| byte_at(at));
        let at = match under_pointer {
            Some(b) if self.marks.iter().any(|m| m.from <= b && b < m.to) => b,
            _ if focused && self.caret == self.anchor && now - self.typed_at >= 0.5 => self.caret,
            _ => {
                if self.hover.is_some() {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                }
                return false;
            }
        };
        let mut on: Vec<&Mark> = self.marks.iter().filter(|m| m.from <= at && at <= m.to).collect();
        if on.is_empty() {
            return false;
        }
        on.sort_by_key(|m| std::cmp::Reverse(m.level));
        // Under the marked words, from where they start.
        let from = on.iter().map(|m| m.from).min().unwrap_or(at);
        let line = Self::line_of(starts, from);
        let end = self.line_end(starts, line);
        let x = code_left + Self::col_of(&self.text[starts[line]..end], from - starts[line]) as f32 * cw - self.scroll.x;
        let anchor = pos2(x, rect.top() + PAD_TOP + line as f32 * lh - self.scroll.y + lh);
        let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("lint-tip"));
        let mut painter = ui.ctx().layer_painter(layer);
        // `lint-tip-in`.
        let since = *self.tip_since.get_or_insert(now);
        painter.multiply_opacity(super::kit::progress(ui, now, since, 0.0, super::kit::DUR, super::kit::ease));
        let max_w = 420.0f32.min(ui.ctx().content_rect().width() - 16.0) - 8.0 - 14.0;
        let items: Vec<(std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>)> = on
            .iter()
            .map(|m| {
                let rc = match m.level {
                    2 => p.danger,
                    1 => p.warn,
                    _ => p.text_faint,
                };
                (painter.layout(m.rule.clone(), mono(11.0, 400), rc, max_w), painter.layout(m.message.clone(), super::theme::sans(12.0, 400), p.text_dim, max_w))
            })
            .collect();
        let w = items.iter().map(|(r, m)| r.size().x.max(m.size().x)).fold(0.0, f32::max) + 14.0 + 8.0;
        let h: f32 = items.iter().map(|(r, m)| 4.0 + r.size().y + 1.0 + m.size().y + 4.0).sum::<f32>() + 8.0 + (items.len() - 1) as f32;
        let screen = ui.ctx().content_rect();
        let left = anchor.x.clamp(8.0, screen.right() - w - 8.0);
        let top = if anchor.y + 6.0 + h > screen.bottom() - 8.0 { anchor.y - lh - h - 6.0 } else { anchor.y + 6.0 };
        let card = Rect::from_min_size(pos2(left, top), egui::vec2(w, h));
        super::kit::surface(&painter, card, super::kit::RADIUS, p);
        painter.rect_filled(card.shrink(1.0), super::kit::RADIUS - 1.0, p.bg_elevated);
        painter.rect_stroke(card, super::kit::RADIUS, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let mut y = card.top() + 4.0;
        for (k, (rule, msg)) in items.into_iter().enumerate() {
            if k > 0 {
                painter.hline(card.x_range(), y, Stroke::new(1.0, p.border));
                y += 1.0;
            }
            y += 4.0;
            let rh = rule.size().y;
            painter.galley(pos2(card.left() + 4.0 + 7.0, y), rule, p.text_faint);
            y += rh + 1.0;
            let mh = msg.size().y;
            painter.galley(pos2(card.left() + 4.0 + 7.0, y), msg, p.text_dim);
            y += mh + 4.0;
        }
        true
    }

    /// The keys of a focused field. Answers whether the text changed.
    fn keys(&mut self, ui: &mut egui::Ui, now: f64, out: &mut Outcome) {
        let events = ui.input(|i| i.events.clone());
        let mut changed = false;
        // Alt+U and Alt+L also type their letter on some systems.
        let mut case_letter = None;
        for e in events {
            match e {
                Event::Text(t) if case_letter.take().is_some_and(|l: &str| t.eq_ignore_ascii_case(l)) => {}
                // With several carets, their keys are multi.rs's.
                Event::Text(t) if !t.is_empty() && self.multi() => {
                    if !self.read_only {
                        self.type_text(&t);
                        changed = true;
                    }
                }
                Event::Paste(t) if self.multi() => {
                    if !self.read_only {
                        self.paste(&t.replace("\r\n", "\n"));
                        changed = true;
                    }
                }
                Event::Copy | Event::Cut if self.multi() => {
                    if let Some(t) = self.copied() {
                        ui.ctx().copy_text(t);
                        if matches!(e, Event::Cut) && !self.read_only {
                            self.cut();
                            changed = true;
                        }
                    }
                }
                Event::Key { key, pressed: true, modifiers: m, .. } if let Some(c) = self.multi_key(key, m) => {
                    changed |= c;
                    // Esc goes back to one caret, and to nothing else.
                    if key == Key::Escape {
                        ui.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { key: Key::Escape, .. })));
                    }
                }
                Event::Text(t) if !t.is_empty() => {
                    let mut one = t.chars();
                    match (one.next(), one.next()) {
                        (Some(c), None) if !self.read_only => match self.type_char(c, now) {
                            Some(c) => changed |= c,
                            None => {
                                self.insert(&t, now, true);
                                changed = true;
                            }
                        },
                        _ => {
                            self.insert(&t, now, true);
                            changed = true;
                        }
                    }
                    out.typed = Some(t);
                }
                Event::Paste(t) => {
                    self.insert(&t.replace("\r\n", "\n"), now, false);
                    changed = true;
                }
                Event::Copy | Event::Cut => {
                    let r = self.selection();
                    if !r.is_empty() {
                        ui.ctx().copy_text(self.text[r].to_string());
                        if matches!(e, Event::Cut) {
                            self.insert("", now, false);
                            changed = true;
                        }
                    }
                }
                Event::Key { key, pressed: true, modifiers: m, .. } => {
                    let c = self.key(key, m, now);
                    if c && m.alt && matches!(key, Key::U | Key::L) {
                        case_letter = Some(if key == Key::U { "u" } else { "l" });
                    }
                    if c {
                        out.typed = None;
                        out.erased = key == Key::Backspace;
                    }
                    changed |= c;
                }
                _ => {}
            }
        }
        out.changed |= changed;
    }

    fn key(&mut self, key: Key, m: egui::Modifiers, now: f64) -> bool {
        let starts = self.line_starts();
        let line = Self::line_of(&starts, self.caret);
        let (ls, le) = (starts[line], self.line_end(&starts, line));
        let shift = m.shift;
        let vertical = |s: &mut Self, to: isize| {
            let col = s.want_col.unwrap_or_else(|| Self::col_of(&s.text[ls..le], s.caret - ls));
            let target = (line as isize + to).clamp(0, starts.len() as isize - 1) as usize;
            let end = s.line_end(&starts, target);
            let at = starts[target] + Self::byte_at(&s.text[starts[target]..end], col);
            s.move_to(at, shift);
            s.want_col = Some(col);
        };
        match key {
            Key::ArrowLeft => {
                let sel = self.selection();
                // Ctrl only: on a Mac, Cmd and an arrow go to the line's start.
                let at = if m.ctrl && !m.alt {
                    word_edge(&self.text, self.caret, false, true)
                } else if m.mac_cmd {
                    ls
                } else if !shift && !sel.is_empty() {
                    sel.start
                } else {
                    self.prev_char(self.caret)
                };
                self.move_to(at, shift);
                self.want_col = None;
            }
            Key::ArrowRight => {
                let sel = self.selection();
                let at = if m.ctrl && !m.alt {
                    word_edge(&self.text, self.caret, true, true)
                } else if m.mac_cmd {
                    le
                } else if !shift && !sel.is_empty() {
                    sel.end
                } else {
                    self.next_char(self.caret)
                };
                self.move_to(at, shift);
                self.want_col = None;
            }
            Key::ArrowUp => vertical(self, -1),
            Key::ArrowDown => vertical(self, 1),
            Key::PageUp => vertical(self, -30),
            Key::PageDown => vertical(self, 30),
            Key::Home => {
                // To the line's first non-blank, then to its very start.
                let indent = ls + self.text[ls..le].len() - self.text[ls..le].trim_start().len();
                let at = if m.command { 0 } else if self.caret == indent { ls } else { indent };
                self.move_to(at, shift);
                self.want_col = None;
            }
            Key::End => {
                let at = if m.command { self.text.len() } else { le };
                self.move_to(at, shift);
                self.want_col = None;
            }
            Key::A if m.command => {
                self.anchor = 0;
                self.caret = self.text.len();
            }
            Key::Z if m.command && !shift => {
                if let Some((t, c, a)) = self.undo.pop() {
                    let before = std::mem::replace(&mut self.text, t);
                    self.marks = self::shift(&self.marks, &before, &self.text);
                    self.redo.push((before, self.caret, self.anchor));
                    self.extra.clear();
                    (self.caret, self.anchor) = (c, a);
                    self.follow = true;
                    return true;
                }
            }
            Key::Y | Key::Z if m.command => {
                if let Some((t, c, a)) = self.redo.pop() {
                    let before = std::mem::replace(&mut self.text, t);
                    self.marks = self::shift(&self.marks, &before, &self.text);
                    self.undo.push((before, self.caret, self.anchor));
                    self.extra.clear();
                    (self.caret, self.anchor) = (c, a);
                    self.follow = true;
                    return true;
                }
            }
            _ if self.read_only => {}
            Key::Backspace | Key::Delete => {
                let forward = key == Key::Delete;
                let c = self.caret;
                if self.selection().is_empty() {
                    let (before, after) = (self.text[..c].chars().next_back(), self.text[c..].chars().next());
                    self.anchor = if m.ctrl && !shift {
                        word_edge(&self.text, c, forward, false)
                    } else if forward {
                        self.next_char(c)
                    } else if !m.command && !m.alt && before.and_then(pair).is_some_and(|p| Some(p) == after) {
                        // Between an empty pair, both halves go.
                        self.caret = self.next_char(c);
                        self.prev_char(c)
                    } else {
                        self.prev_char(c)
                    };
                    if self.anchor == self.caret {
                        return false;
                    }
                }
                self.insert("", now, true);
                return true;
            }
            Key::Enter if !m.command && !m.alt => {
                if shift {
                    self.insert("\n", now, false);
                } else {
                    self.enter(now);
                }
                return true;
            }
            Key::Tab if !m.command && !m.alt => return self.shift_indent(if shift { -1 } else { 1 }, now),
            // The selection's case, Ctrl+Maj+U / Ctrl+Maj+L as in the editors
            // people come from, or Alt+U / Alt+L (IBus takes Ctrl+Maj+U for
            // Unicode entry). It stays selected, so the two can be tried in turn.
            Key::U | Key::L if ((m.command && shift && !m.alt) || (m.alt && !m.command && !shift)) && !self.selection().is_empty() => {
                let r = self.selection();
                let t = if key == Key::U { self.text[r.clone()].to_uppercase() } else { self.text[r.clone()].to_lowercase() };
                self.put(r.clone(), &t, now, false, Some((r.start, r.start + t.len())));
                return true;
            }
            _ => {}
        }
        false
    }
}

const INDENT: &str = "    ";

fn pair(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '\'' | '"' => Some(c),
        _ => None,
    }
}

/// codekeys.js's `wordEdge`: where Ctrl and an arrow land from `at`, past
/// the blanks and the line ends, then past one run of the same kind, so
/// that a.col_name is three stops. `lines` false stops at a line end, for
/// the deletions: Ctrl+Backspace at the start of a line takes the
/// line end alone, and in the indentation only the indentation.
fn word_edge(t: &str, at: usize, forward: bool, lines: bool) -> usize {
    let next = |i: usize| if forward { t[i..].chars().next() } else { t[..i].chars().next_back() };
    let step = |i: usize, c: char| if forward { i + c.len_utf8() } else { i - c.len_utf8() };
    let mut i = at;
    if !lines && next(i) == Some('\n') {
        return step(i, '\n');
    }
    while let Some(c) = next(i).filter(|&c| kind(c) == ' ' || (lines && c == '\n')) {
        i = step(i, c);
    }
    let Some(k) = next(i).filter(|&c| c != '\n').map(kind) else { return i };
    while let Some(c) = next(i).filter(|&c| kind(c) == k) {
        i = step(i, c);
    }
    i
}

/// What a character is to Ctrl and an arrow: a blank, a line end, a name's
/// letters, digits and underscores, or punctuation.
fn kind(c: char) -> char {
    match c {
        ' ' | '\t' => ' ',
        '\n' => '\n',
        _ if c.is_alphanumeric() || c == '_' => 'w',
        _ => 'p',
    }
}

/// Where the bracket still open at `pos` is. Brackets in a string or a
/// comment are not counted; the comments are SQL's, and Python's # is left
/// out because #temp is a table name in some engines.
fn open_at(v: &str, pos: usize) -> Option<usize> {
    let b = v.as_bytes();
    let mut stack = vec![];
    let mut i = 0;
    while i < pos {
        match b[i] {
            q @ (b'\'' | b'"' | b'`') => match v[i + 1..].find(q as char) {
                Some(k) if i + 1 + k < pos => i += 1 + k,
                _ => return stack.last().copied(),
            },
            b'-' if b.get(i + 1) == Some(&b'-') => match v[i..].find('\n') {
                Some(k) if i + k < pos => i += k,
                _ => break,
            },
            b'/' if b.get(i + 1) == Some(&b'*') => match v[i + 2..].find("*/") {
                Some(k) if i + 2 + k < pos => i += 2 + k + 1,
                _ => break,
            },
            b'(' | b'[' | b'{' => stack.push(i),
            c @ (b')' | b']' | b'}') if stack.last().is_some_and(|&o| pair(b[o] as char) == Some(c as char)) => {
                stack.pop();
            }
            _ => {}
        }
        i += 1;
    }
    stack.last().copied()
}

/// The indentation of the line holding `at`, tabs as four spaces.
fn indent_of(v: &str, at: usize) -> String {
    let start = v[..at].rfind('\n').map_or(0, |i| i + 1);
    v[start..at].chars().take_while(|&c| c == ' ' || c == '\t').map(|c| if c == '\t' { INDENT } else { " " }).collect()
}

/// A token's colour and weight, as `.tok-*` has them, the `${…}` in a SQL
/// string or name in the accent.
pub(crate) fn append_token(job: &mut egui::text::LayoutJob, text: &str, class: Class, p: &Palette, size: f32) {
    let fmt = |color: Color32, weight: u16, italics: bool| egui::TextFormat { font_id: mono(size, weight), color, italics, ..Default::default() };
    let f = match class {
        Class::Plain => fmt(p.text, 400, false),
        Class::Comment => fmt(p.syn_comment, 400, true),
        Class::String | Class::Ident => {
            // `VAR_INSIDE`, inside the string.
            let mut rest = text;
            while let Some(a) = rest.find("${") {
                match rest[a..].find('}').filter(|b| !rest[a + 2..a + b].contains(['{', '\n'])) {
                    Some(b) => {
                        job.append(&rest[..a], 0.0, fmt(p.syn_string, 400, false));
                        job.append(&rest[a..a + b + 1], 0.0, fmt(p.accent, 550, false));
                        rest = &rest[a + b + 1..];
                    }
                    None => break,
                }
            }
            job.append(rest, 0.0, fmt(p.syn_string, 400, false));
            return;
        }
        Class::Keyword => fmt(p.syn_keyword, 550, false),
        Class::Number => fmt(p.syn_number, 400, false),
        Class::Func | Class::Decorator => fmt(p.syn_func, 400, false),
        Class::Var => fmt(p.accent, 550, false),
        Class::Bracket(Some(0)) => fmt(p.text_dim, 400, false),
        Class::Bracket(Some(1)) => fmt(p.accent, 400, false),
        Class::Bracket(Some(_)) => fmt(p.syn_func, 400, false),
        Class::Bracket(None) => egui::TextFormat { underline: Stroke::new(1.0, p.danger), ..fmt(p.danger, 400, false) },
    };
    job.append(text, 0.0, f);
}

/// lint.js's `shift`: marks on `before` moved onto `after`. The edit is the
/// stretch between what the two share at their start and at their end; a
/// mark before it stays, one after it moves by what the edit added, and one
/// it touches goes — its words are not the ones that were read.
pub fn shift(marks: &[Mark], before: &str, after: &str) -> Vec<Mark> {
    let (b, a) = (before.as_bytes(), after.as_bytes());
    let max = b.len().min(a.len());
    let p = b.iter().zip(a).take_while(|(x, y)| x == y).count();
    let s = b.iter().rev().zip(a.iter().rev()).take(max - p).take_while(|(x, y)| x == y).count();
    let tail = b.len() - s;
    let moved = |n: usize| n + a.len() - b.len();
    marks
        .iter()
        .filter_map(|m| match () {
            _ if m.to <= p => Some(m.clone()),
            _ if m.from >= tail => Some(Mark { from: moved(m.from), to: moved(m.to), ..m.clone() }),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_the_edit_or_go_with_it() {
        let m = |from, to| Mark { from, to, level: 1, blank: false, rule: String::new(), message: String::new() };
        let marks = [m(0, 3), m(8, 11), m(4, 7)];
        // Typed inside "def": the first stays, the last moves, the one under
        // the edit goes.
        let got = shift(&marks, "abc def ghi", "abc dxxef ghi");
        assert_eq!(got.iter().map(|m| (m.from, m.to)).collect::<Vec<_>>(), vec![(0, 3), (10, 13)]);
    }

    /// A field on `text` whose selection is the `[` … `]` in it, or the caret
    /// at the `|`.
    fn field(text: &str) -> CodeField {
        let mut f = CodeField::new(text.replace(['|', '[', ']'], ""), false);
        let (a, c) = match (text.find('['), text.find(']'), text.find('|')) {
            (Some(a), Some(b), _) => (a, b - 1),
            (_, _, Some(c)) => (c, c),
            _ => (0, 0),
        };
        (f.anchor, f.caret) = (a, c);
        f
    }

    /// The text with the selection marked as `field` reads it.
    fn shown(f: &CodeField) -> String {
        let r = f.selection();
        let mut t = f.text.clone();
        if r.is_empty() {
            t.insert(r.start, '|');
        } else {
            t.insert(r.end, ']');
            t.insert(r.start, '[');
        }
        t
    }

    fn typed(text: &str, c: char) -> String {
        let mut f = field(text);
        if f.type_char(c, 0.0).is_none() {
            f.insert(&c.to_string(), 0.0, true);
        }
        shown(&f)
    }

    fn key(text: &str, key: Key, m: egui::Modifiers) -> String {
        let mut f = field(text);
        f.key(key, m, 0.0);
        shown(&f)
    }

    #[test]
    fn brackets_and_quotes_are_closed_typed_over_and_wrapped() {
        assert_eq!(typed("a |", '('), "a (|)");
        assert_eq!(typed("f(|)", ')'), "f()|");
        assert_eq!(typed("x = |", '\''), "x = '|'");
        assert_eq!(typed("'a|'", '\''), "'a'|");
        // Not inside a word, nor in front of one.
        assert_eq!(typed("-- l|", '\''), "-- l'|");
        assert_eq!(typed("|col", '('), "(|col");
        assert_eq!(typed("[a.b]", '('), "([a.b])");
        assert_eq!(key("f(|)", Key::Backspace, egui::Modifiers::NONE), "f|");
    }

    #[test]
    fn a_closing_bracket_alone_goes_back_under_its_opener() {
        assert_eq!(typed("  f(\n        |", ')'), "  f(\n  )|");
        assert_eq!(typed("  f(\n        |)", ')'), "  f(\n  )|");
        assert_eq!(typed("f(\n|", ')'), "f(\n)|");
    }

    #[test]
    fn enter_keeps_the_indentation_and_the_brackets_depth() {
        let m = egui::Modifiers::NONE;
        assert_eq!(key("  a|", Key::Enter, m), "  a\n  |");
        assert_eq!(key("  f(|)", Key::Enter, m), "  f(\n      |\n  )");
        assert_eq!(key("  f(|", Key::Enter, m), "  f(\n      |");
        assert_eq!(key("f(a, |  )", Key::Enter, m), "f(a,\n|)");
        // A bracket in a string or a comment does not count.
        assert_eq!(key("'(' -- (\nx|", Key::Enter, m), "'(' -- (\nx\n|");
    }

    #[test]
    fn tab_indents_and_dedents_the_lines_it_covers() {
        let (m, shift) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT);
        assert_eq!(key("a|b", Key::Tab, m), "a    |b");
        assert_eq!(key("[a\n\nb]", Key::Tab, m), "[    a\n\n    b]");
        assert_eq!(key("a[a\nb\n]c", Key::Tab, m), "    a[a\n    b\n]c");
        assert_eq!(key("      a|", Key::Tab, shift), "  a|");
        assert_eq!(key("\t[a\n  b]", Key::Tab, shift), "[a\nb]");
    }

    #[test]
    fn ctrl_and_an_arrow_step_over_names_and_punctuation() {
        let f = field("a.col_name  + 1\n  b");
        let stops: Vec<usize> = std::iter::successors(Some(0), |&i| Some(word_edge(&f.text, i, true, true)).filter(|&j| j != i)).collect();
        assert_eq!(stops, vec![0, 1, 2, 10, 13, 15, 19]);
        // Deleting from a line's start takes the line end alone.
        let f = field("ab\n  cd");
        assert_eq!(word_edge(&f.text, 5, false, false), 3);
        assert_eq!(word_edge(&f.text, 3, false, false), 2);
    }

    #[test]
    fn the_case_of_a_selection_changes_in_place() {
        let m = egui::Modifiers { ctrl: true, command: true, shift: true, ..Default::default() };
        assert_eq!(key("x [select] y", Key::U, m), "x [SELECT] y");
        assert_eq!(key("x [SELECT] y", Key::L, egui::Modifiers::ALT), "x [select] y");
    }
}
