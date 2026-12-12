//! Several carets in the code field: Alt+clic
//! adds one, Alt+Maj and an arrow one on the line above or below, Alt+Maj
//! and a drag a column of them, Ctrl+D the word and then each next
//! occurrence of it, and the find bar's Alt+Enter every match. Typing,
//! deleting, pasting and moving then happen at every one; Esc goes back to
//! the primary.
//!
//! The primary stays the field's own caret and anchor, so whatever reads
//! them (the gutter, the lint card, the completion) is unchanged; the others
//! are a list beside it. Every edit at several places is one replace over
//! the stretch from the first to the last, so one Ctrl+Z gives it back. Any
//! other edit (an undo, a completion, a format, a replacement) drops them.

use eframe::egui::{Key, Modifiers};

use super::{CodeField, INDENT, pair, word_edge};

/// A selection: its anchor, its head, and the column it goes back to when it
/// moves up or down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sel {
    pub a: usize,
    pub h: usize,
    pub g: Option<usize>,
    pub p: bool,
}

fn lo(r: &Sel) -> usize {
    r.a.min(r.h)
}

fn hi(r: &Sel) -> usize {
    r.a.max(r.h)
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The column `p` is drawn at, tabs counted as tab-size does.
fn col(v: &str, p: usize) -> usize {
    let start = v[..p].rfind('\n').map_or(0, |i| i + 1);
    v[start..p].chars().fold(0, |c, ch| if ch == '\t' { (c / 4 + 1) * 4 } else { c + 1 })
}

/// The position on the line starting at `start` drawn at column `goal`, or
/// the line's end when it is shorter.
fn pos_at(v: &str, start: usize, goal: usize) -> usize {
    let mut c = 0;
    for (i, ch) in v[start..].char_indices() {
        if ch == '\n' {
            return start + i;
        }
        let next = if ch == '\t' { (c / 4 + 1) * 4 } else { c + 1 };
        if next > goal {
            return start + i;
        }
        c = next;
    }
    v.len()
}

/// Where a caret lands one line up (`dir` -1) or down at its goal column;
/// the first line's up is its start and the last line's down its end.
fn line_step(v: &str, p: usize, dir: isize, goal: usize) -> usize {
    let start = v[..p].rfind('\n').map_or(0, |i| i + 1);
    if dir < 0 {
        if start == 0 {
            return 0;
        }
        return pos_at(v, v[..start - 1].rfind('\n').map_or(0, |i| i + 1), goal);
    }
    match v[p..].find('\n') {
        Some(k) => pos_at(v, p + k + 1, goal),
        None => v.len(),
    }
}

fn back(v: &str, p: usize) -> usize {
    v[..p].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn fwd(v: &str, p: usize) -> usize {
    v[p..].chars().next().map_or(p, |c| p + c.len_utf8())
}

fn line_start(v: &str, p: usize) -> usize {
    v[..p].rfind('\n').map_or(0, |i| i + 1)
}

/// What an operation does at one caret: the stretch it replaces, the text,
/// and where the selection lands in that text (its end when not given).
struct Edit {
    from: usize,
    to: usize,
    text: String,
    a: Option<usize>,
    h: Option<usize>,
}

fn put(from: usize, to: usize, text: impl Into<String>) -> Edit {
    Edit { from, to, text: text.into(), a: None, h: None }
}

impl CodeField {
    /// There are carets besides the primary.
    pub fn multi(&self) -> bool {
        !self.extra.is_empty()
    }

    fn primary(&self) -> Sel {
        Sel { a: self.anchor, h: self.caret, g: self.want_col, p: true }
    }

    pub(super) fn all(&self) -> Vec<Sel> {
        std::iter::once(self.primary()).chain(self.extra.iter().copied()).collect()
    }

    /// Makes these the carets: sorted, the ones that touch merged, the
    /// primary the field's. Without a primary, the last one is.
    pub(super) fn set_carets(&mut self, mut rs: Vec<Sel>, reveal: bool) {
        if rs.is_empty() {
            return;
        }
        rs.sort_by_key(|r| (lo(r), hi(r)));
        let mut out: Vec<Sel> = vec![];
        for r in rs {
            if let Some(last) = out.last_mut()
                && (lo(&r) < hi(last) || lo(&r) == lo(last) || (lo(&r) == hi(last) && (r.a == r.h || last.a == last.h)))
            {
                let (a, b) = (lo(last).min(lo(&r)), hi(last).max(hi(&r)));
                let backward = last.h < last.a;
                *last = Sel { a: if backward { b } else { a }, h: if backward { a } else { b }, p: last.p || r.p, g: last.g };
                continue;
            }
            out.push(r);
        }
        let main = out.iter().position(|r| r.p).unwrap_or(out.len() - 1);
        let p = out.remove(main);
        self.extra = out.into_iter().map(|r| Sel { p: false, ..r }).collect();
        (self.anchor, self.caret, self.want_col) = (p.a, p.h, p.g);
        self.blink_since = self.now;
        if reveal {
            self.reveal_at = Some(p.h);
        }
    }

    /// The find bar's matches as selections, the first after the caret the
    /// primary.
    pub fn select_all(&mut self, matches: &[std::ops::Range<usize>]) {
        let caret = self.caret.min(self.anchor);
        let main = matches.iter().position(|m| m.start >= caret).unwrap_or(0);
        self.set_carets(matches.iter().enumerate().map(|(i, m)| Sel { a: m.start, h: m.end, g: None, p: i == main }).collect(), true);
        self.focus = true;
    }

    /// Puts the edits in, sorted and apart and in the old text's offsets, as
    /// one replace, and makes `ranges`, in the new text's, the carets. The
    /// scroll stays: the primary is revealed, not the last edit.
    fn commit(&mut self, edits: Vec<Edit>, ranges: Vec<Sel>, typing: bool) {
        let live: Vec<&Edit> = edits.iter().filter(|e| e.from != e.to || !e.text.is_empty()).collect();
        if let (Some(first), Some(last)) = (live.first(), live.last()) {
            let (first, last) = (first.from, last.to);
            let mut rep = String::new();
            let mut at = first;
            for e in &live {
                rep.push_str(&self.text[at..e.from]);
                rep.push_str(&e.text);
                at = e.to;
            }
            if rep != self.text[first..last] {
                let scroll = self.scroll;
                (self.anchor, self.caret) = (first, last);
                self.insert(&rep, self.now, typing);
                self.scroll = scroll;
                self.follow = false;
            }
        }
        self.set_carets(ranges, true);
    }

    /// Runs `op` at every caret; two carets that eat into each other share
    /// the stretch.
    fn each(&mut self, typing: bool, op: impl Fn(&Sel, &str) -> Edit) {
        let mut rs = self.all();
        rs.sort_by_key(lo);
        let (mut edits, mut ranges) = (vec![], vec![]);
        let (mut d, mut at) = (0isize, 0usize);
        for r in &rs {
            let e = op(r, &self.text);
            let from = e.from.max(at);
            let to = e.to.max(from);
            let base = (from as isize + d) as usize;
            let len = e.text.len();
            ranges.push(Sel { a: base + e.a.unwrap_or(len), h: base + e.h.or(e.a).unwrap_or(len), g: None, p: r.p });
            d += len as isize - (to - from) as isize;
            at = to;
            edits.push(Edit { from, to, ..e });
        }
        self.commit(edits, ranges, typing);
    }

    /// Moves every caret, the text as it is: `to` gives the new head, and
    /// the goal column when it is a move up or down.
    fn move_all(&mut self, extend: bool, to: impl Fn(&Sel, &str) -> (usize, Option<usize>)) {
        let rs = self
            .all()
            .iter()
            .map(|r| {
                let (h, g) = to(r, &self.text);
                Sel { a: if extend { r.a } else { h }, h, g, p: r.p }
            })
            .collect();
        self.set_carets(rs, true);
    }

    /// Tab and Maj+Tab over selections: every line any of them touches moves
    /// once, however many carets are on it.
    fn shift_lines(&mut self, dir: isize) {
        let v = &self.text;
        let rs = self.all();
        let mut starts = std::collections::BTreeSet::new();
        for r in &rs {
            let end = if hi(r) > lo(r) && v[..hi(r)].ends_with('\n') { hi(r) - 1 } else { hi(r) };
            let mut s = line_start(v, lo(r));
            loop {
                starts.insert(s);
                match v[s..].find('\n') {
                    Some(k) if s + k < end => s = s + k + 1,
                    _ => break,
                }
            }
        }
        let mut edits = vec![];
        for s in starts {
            if dir > 0 {
                if s < v.len() && !v[s..].starts_with('\n') {
                    edits.push(put(s, s, INDENT));
                }
            } else {
                let spaces = v[s..].bytes().take(4).take_while(|&b| b == b' ').count();
                let n = if spaces > 0 { spaces } else { usize::from(v[s..].starts_with('\t')) };
                if n > 0 {
                    edits.push(put(s, s + n, ""));
                }
            }
        }
        if edits.is_empty() {
            return;
        }
        let map = |p: usize| {
            let mut d = 0isize;
            for e in &edits {
                if e.from > p {
                    break;
                }
                if e.to <= p {
                    d += e.text.len() as isize - (e.to - e.from) as isize;
                } else {
                    return (e.from as isize + d) as usize;
                }
            }
            (p as isize + d) as usize
        };
        let ranges = rs.iter().map(|r| Sel { a: map(r.a), h: map(r.h), g: None, p: r.p }).collect();
        self.commit(edits, ranges, false);
    }

    /// One character at every caret, with what one caret does with it: a
    /// pair closed, a closer stepped over, a selection wrapped.
    fn typed(&mut self, ch: char) {
        self.each(true, |r, v| {
            let (s, e) = (lo(r), hi(r));
            let next = v[s..].chars().next();
            let quote = ch == '\'' || ch == '"';
            let n = ch.len_utf8();
            if let Some(close) = pair(ch) {
                if s != e {
                    return Edit { from: s, to: e, text: format!("{ch}{}{close}", &v[s..e]), a: Some(n), h: Some(n + e - s) };
                }
                if quote && next == Some(ch) {
                    return Edit { a: Some(n), h: Some(n), ..put(s, s, "") };
                }
                let opens = !v[..s].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || "_'\"".contains(c));
                if !(quote && !opens) && !next.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
                    return Edit { a: Some(n), h: Some(n), ..put(s, s, format!("{ch}{close}")) };
                }
            }
            if ")]}'\"".contains(ch) && s == e && next == Some(ch) {
                return Edit { a: Some(n), h: Some(n), ..put(s, s, "") };
            }
            put(s, e, ch)
        });
    }

    fn erase(&mut self, dir: isize, by_word: bool) {
        self.each(true, |r, v| {
            let (s, e) = (lo(r), hi(r));
            if s != e {
                return put(s, e, "");
            }
            if by_word {
                let to = word_edge(v, s, dir > 0, false);
                return put(s.min(to), s.max(to), "");
            }
            if dir < 0 {
                let (before, after) = (v[..s].chars().next_back(), v[s..].chars().next());
                if before.and_then(pair).is_some_and(|c| Some(c) == after) {
                    return put(back(v, s), fwd(v, s), "");
                }
                return put(back(v, s), s, "");
            }
            put(s, fwd(v, s), "")
        });
    }

    /// Ctrl+D: the word under each caret first, then the next place the same
    /// text is, after the last one added, round to the start. A word is
    /// looked for whole, so `id` does not land inside `client_id`.
    fn add_next(&mut self) {
        let v = self.text.clone();
        let p = self.primary();
        if lo(&p) == hi(&p) {
            let rs = self
                .all()
                .into_iter()
                .map(|r| {
                    if lo(&r) != hi(&r) {
                        return r;
                    }
                    let s = r.h - v[..r.h].chars().rev().take_while(|&c| word(c)).map(char::len_utf8).sum::<usize>();
                    let e = r.h + v[r.h..].chars().take_while(|&c| word(c)).map(char::len_utf8).sum::<usize>();
                    Sel { a: s, h: e, g: None, p: r.p }
                })
                .collect();
            self.set_carets(rs, false);
            return;
        }
        let needle = &v[lo(&p)..hi(&p)];
        let whole = needle.chars().all(word);
        let taken = self.all();
        let free = |i: usize| {
            !taken.iter().any(|r| i < hi(r) && i + needle.len() > lo(r))
                && (!whole || (!v[..i].chars().next_back().is_some_and(word) && !v[i + needle.len()..].chars().next().is_some_and(word)))
        };
        let step = needle.chars().next().map_or(1, char::len_utf8);
        let next = |from: usize| {
            let mut at = from;
            while let Some(k) = v.get(at..).and_then(|rest| rest.find(needle)) {
                let i = at + k;
                if free(i) {
                    return Some(i);
                }
                at = i + step;
            }
            None
        };
        let Some(i) = next(hi(&p)).or_else(|| next(0)) else { return };
        let mut rs: Vec<Sel> = taken.iter().map(|r| Sel { p: false, ..*r }).collect();
        rs.push(Sel { a: i, h: i + needle.len(), g: None, p: true });
        self.set_carets(rs, true);
    }

    /// Alt+Maj and an arrow: a caret on the line past the furthest one that
    /// way, at the column the primary was going for.
    fn add_line(&mut self, dir: isize) {
        let v = &self.text;
        let rs = self.all();
        let edge = if dir < 0 { rs.iter().min_by_key(|r| r.h) } else { rs.iter().max_by_key(|r| r.h) };
        let Some(edge) = edge.copied() else { return };
        let goal = edge.g.unwrap_or_else(|| col(v, edge.h));
        let at = line_step(v, edge.h, dir, goal);
        if line_start(v, at) == line_start(v, edge.h) {
            return;
        }
        let mut rs: Vec<Sel> = rs.iter().map(|r| Sel { p: false, ..*r }).collect();
        rs.push(Sel { a: at, h: at, g: Some(goal), p: true });
        self.set_carets(rs, true);
    }

    /// Alt+clic at `at`: a caret added there, the others kept; a click on
    /// one of them takes it away instead.
    pub(super) fn alt_click(&mut self, at: usize) {
        let mut before: Vec<Sel> = self.all().iter().map(|r| Sel { p: false, ..*r }).collect();
        if let Some(hit) = before.iter().position(|r| r.a == r.h && r.h == at)
            && before.len() > 1
        {
            before.remove(hit);
            self.set_carets(before, false);
            return;
        }
        before.push(Sel { a: at, h: at, g: None, p: true });
        self.set_carets(before, false);
    }

    /// Alt+Maj and a drag: a caret or a selection on each line from the
    /// press to the pointer, at those columns. A line too short to reach a
    /// box is left out, unless the box is a column of carets, which goes to
    /// each line's end.
    pub(super) fn column(&mut self, from: (usize, usize), to: (usize, usize)) {
        let v = &self.text;
        let starts = self.line_starts();
        let last = starts.len() - 1;
        let (top, bottom) = (from.0.min(to.0).min(last), from.0.max(to.0).min(last));
        let mut rs = vec![];
        for row in top..=bottom {
            let (a, h) = (pos_at(v, starts[row], from.1), pos_at(v, starts[row], to.1));
            if from.1 != to.1 && a == h && col(v, a) < from.1.min(to.1) {
                continue;
            }
            rs.push(Sel { a, h, g: Some(to.1), p: row == to.0 });
        }
        self.set_carets(rs, false);
    }

    /// What every caret holds, in order, a line each: the copy of a column.
    pub(super) fn copied(&self) -> Option<String> {
        let mut rs = self.all();
        if rs.iter().all(|r| r.a == r.h) {
            return None;
        }
        rs.sort_by_key(lo);
        Some(rs.iter().map(|r| &self.text[lo(r)..hi(r)]).collect::<Vec<_>>().join("\n"))
    }

    pub(super) fn cut(&mut self) {
        self.each(false, |r, _| put(lo(r), hi(r), ""));
    }

    /// As many lines as carets: one at each, which is how a column copied
    /// with them goes back. Otherwise the whole text at every one.
    pub(super) fn paste(&mut self, text: &str) {
        let n = self.extra.len() + 1;
        let lines: Vec<&str> = text.strip_suffix('\n').unwrap_or(text).split('\n').collect();
        let k = std::cell::Cell::new(0);
        self.each(false, |r, _| {
            let t = if lines.len() == n { lines[k.replace(k.get() + 1)] } else { text };
            put(lo(r), hi(r), t)
        });
    }

    /// Text typed while there are several carets.
    pub(super) fn type_text(&mut self, t: &str) {
        let mut one = t.chars();
        match (one.next(), one.next()) {
            (Some(c), None) => self.typed(c),
            _ => self.each(true, |r, _| put(lo(r), hi(r), t)),
        }
    }

    /// The keys that make carets, and the keys of several: answers whether
    /// the key was taken, and whether the text changed.
    pub(super) fn multi_key(&mut self, key: Key, m: Modifiers) -> Option<bool> {
        let shift = m.shift;
        // Alt+Maj and an arrow, as VS Code has it on Linux: GNOME keeps
        // Ctrl+Alt and an arrow for the workspaces. Ctrl+Alt still works
        // where nothing takes it first.
        let line_key = (m.alt && shift && !m.command) || (m.command && m.alt && !shift);
        if line_key && matches!(key, Key::ArrowUp | Key::ArrowDown) {
            self.add_line(if key == Key::ArrowUp { -1 } else { 1 });
            return Some(false);
        }
        if m.command && !m.alt && !shift && key == Key::D {
            self.add_next();
            return Some(false);
        }
        if !self.multi() {
            return None;
        }
        if key == Key::Escape && !m.command && !m.alt {
            self.extra.clear();
            return Some(false);
        }
        if (m.command && key == Key::A) || matches!(key, Key::PageUp | Key::PageDown) || (m.command && matches!(key, Key::Home | Key::End)) {
            self.extra.clear();
            return None;
        }
        let ctrl = m.ctrl && !m.mac_cmd && !m.alt;
        match key {
            Key::ArrowLeft | Key::ArrowRight if !m.alt && (ctrl || !m.command) => {
                let dir = if key == Key::ArrowRight { 1 } else { -1 };
                self.move_all(shift, |r, v| {
                    let h = if !shift && !ctrl && r.a != r.h {
                        if dir > 0 { hi(r) } else { lo(r) }
                    } else if ctrl {
                        word_edge(v, r.h, dir > 0, true)
                    } else if dir > 0 {
                        fwd(v, r.h)
                    } else {
                        back(v, r.h)
                    };
                    (h, None)
                });
                Some(false)
            }
            Key::ArrowUp | Key::ArrowDown if !m.command && !m.alt => {
                let dir = if key == Key::ArrowDown { 1 } else { -1 };
                self.move_all(shift, |r, v| {
                    let g = r.g.unwrap_or_else(|| col(v, r.h));
                    (line_step(v, r.h, dir, g), Some(g))
                });
                Some(false)
            }
            Key::Home | Key::End if !m.command && !m.alt => {
                self.move_all(shift, |r, v| {
                    let start = line_start(v, r.h);
                    if key == Key::End {
                        return (v[r.h..].find('\n').map_or(v.len(), |k| r.h + k), None);
                    }
                    // To the first character that is not a blank, then to
                    // the very start.
                    let text = start + v[start..].bytes().take_while(|&b| b == b' ' || b == b'\t').count();
                    (if r.h == text { start } else { text }, None)
                });
                Some(false)
            }
            _ if self.read_only => None,
            Key::Backspace | Key::Delete if ctrl && !shift => {
                self.erase(if key == Key::Delete { 1 } else { -1 }, true);
                Some(true)
            }
            _ if m.command || m.alt => None,
            Key::Backspace | Key::Delete => {
                self.erase(if key == Key::Delete { 1 } else { -1 }, false);
                Some(true)
            }
            Key::Enter => {
                self.each(false, |r, v| {
                    let start = line_start(v, lo(r));
                    let own: String = v[start..lo(r)].chars().take_while(|&c| c == ' ' || c == '\t').collect();
                    put(lo(r), hi(r), format!("\n{own}"))
                });
                Some(true)
            }
            Key::Tab => {
                if !shift && self.all().iter().all(|r| r.a == r.h) {
                    self.each(false, |r, _| put(r.h, r.h, INDENT));
                } else {
                    self.shift_lines(if shift { -1 } else { 1 });
                }
                Some(true)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with every caret as `|` and every selection in `[` … `]`.
    fn shown(f: &CodeField) -> String {
        let mut marks: Vec<(usize, char)> = vec![];
        for r in f.all() {
            if r.a == r.h {
                marks.push((r.h, '|'));
            } else {
                marks.push((lo(&r), '['));
                marks.push((hi(&r), ']'));
            }
        }
        marks.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut t = f.text.clone();
        for (at, c) in marks {
            t.insert(at, c);
        }
        t
    }

    fn field(text: &str, carets: &[usize]) -> CodeField {
        let mut f = CodeField::new(text.into(), false);
        f.set_carets(carets.iter().enumerate().map(|(i, &c)| Sel { a: c, h: c, g: None, p: i == 0 }).collect(), false);
        f
    }

    #[test]
    fn typing_and_erasing_happen_at_every_caret_as_one_edit() {
        let mut f = field("a\nb\nc", &[1, 3, 5]);
        f.typed('x');
        assert_eq!(shown(&f), "ax|\nbx|\ncx|");
        f.typed('(');
        assert_eq!(shown(&f), "ax(|)\nbx(|)\ncx(|)");
        f.erase(-1, false);
        assert_eq!(shown(&f), "ax|\nbx|\ncx|");
        // The typing at every caret is undone as typing is: in one step,
        // and the carets go with it.
        f.key(Key::Z, Modifiers::COMMAND, 0.0);
        assert_eq!(f.text, "a\nb\nc");
        assert!(!f.multi());
    }

    #[test]
    fn carets_that_meet_are_merged() {
        let mut f = field("abc", &[1, 2]);
        f.erase(-1, false);
        f.erase(-1, false);
        assert_eq!(shown(&f), "|c");
        assert!(!f.multi());
    }

    #[test]
    fn ctrl_d_takes_the_word_then_its_next_whole_occurrences() {
        let mut f = field("id, client_id, id", &[1]);
        f.add_next();
        assert_eq!(shown(&f), "[id], client_id, id");
        f.add_next();
        assert_eq!(shown(&f), "[id], client_id, [id]");
        f.add_next();
        assert_eq!(shown(&f), "[id], client_id, [id]");
    }

    #[test]
    fn alt_shift_and_an_arrow_add_a_caret_a_line_down_at_the_column() {
        let mut f = field("abcd\nab\nabcd", &[3]);
        f.add_line(1);
        f.add_line(1);
        assert_eq!(shown(&f), "abc|d\nab|\nabc|d");
        f.paste("1\n2\n3");
        assert_eq!(f.text, "abc1d\nab2\nabc3d");
    }

    #[test]
    fn a_column_and_tab_over_several_lines() {
        let mut f = field("ab\nab\nab", &[0]);
        f.column((0, 1), (2, 2));
        assert_eq!(shown(&f), "a[b]\na[b]\na[b]");
        assert_eq!(f.copied().as_deref(), Some("b\nb\nb"));
        f.shift_lines(1);
        assert_eq!(shown(&f), "    a[b]\n    a[b]\n    a[b]");
    }
}
