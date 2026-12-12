//! Reading SQL text without parsing SQL.
//!
//! Every function here answers one question about a string — where is the top
//! level, what is an identifier, where does this bracket close — and they are
//! apart from `sqlcols` because they are the part that has to be exactly right.
//! A `SELECT` inside a subquery mistaken for the outer one, or a comma inside
//! `COALESCE(a, b)` mistaken for a column separator, and everything built on
//! top is confidently wrong.
//!
//! "Top level" means: not inside brackets, not inside a quoted identifier, not
//! inside a string. Every scan tracks those three together, because they are
//! the three ways a character can look like syntax and not be.
//!
//! Positions are byte offsets, as in the Go client. Every cut is made at an
//! ASCII character, so slices always fall on a UTF-8 boundary; comparisons that
//! look at an arbitrary offset go through bytes. Lowercasing is ASCII-only for
//! the same reason: a Unicode lowercase can change a string's length and shift
//! every offset after it.

use std::collections::HashSet;

use super::sqlcols::{ColumnRef, FromRef};
use super::sqlexpr::scan_expression;

/// Walks a string once, tracking what the current character is inside of.
pub(crate) struct Scanner<'a> {
    pub s: &'a [u8],
    pub i: usize,
    pub depth: i32,
    /// The two kinds of quoting SQL has: '…' is a value, "…" is a name.
    /// Neither's contents are syntax.
    pub in_string: bool,
    pub in_quoted: bool,
}

impl<'a> Scanner<'a> {
    pub fn new(s: &'a str) -> Self {
        Scanner { s: s.as_bytes(), i: 0, depth: 0, in_string: false, in_quoted: false }
    }

    /// Advances one byte and reports it, and whether the position just left is
    /// at the top level.
    pub fn step(&mut self) -> (u8, bool) {
        let ch = self.s[self.i];
        let next_is = |c: u8| self.i + 1 < self.s.len() && self.s[self.i + 1] == c;
        if self.in_string {
            if ch == b'\'' {
                // '' inside a string is an escaped quote, not its end.
                if next_is(b'\'') {
                    self.i += 1;
                } else {
                    self.in_string = false;
                }
            }
        } else if self.in_quoted {
            if ch == b'"' {
                if next_is(b'"') {
                    self.i += 1;
                } else {
                    self.in_quoted = false;
                }
            }
        } else {
            match ch {
                b'\'' => self.in_string = true,
                b'"' => self.in_quoted = true,
                b'(' => self.depth += 1,
                b')' => self.depth -= 1,
                _ => {}
            }
        }
        let top = self.at_top();
        self.i += 1;
        (ch, top)
    }

    pub fn at_top(&self) -> bool {
        !self.in_string && !self.in_quoted && self.depth == 0
    }

    pub fn done(&self) -> bool {
        self.i >= self.s.len()
    }
}

/// Removes -- to end of line and /* … */.
pub fn strip_comments(sql: &str) -> String {
    strip_comments_at(sql, false).0
}

/// `strip_comments`, and with `track` the offset in sql of every byte it keeps:
/// what reads a database's error back onto the text typed goes through the very
/// same cut, rather than a copy of it that could drift.
pub fn strip_comments_at(sql: &str, track: bool) -> (String, Vec<usize>) {
    let b = sql.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut at = Vec::new();
    let keep = |out: &mut Vec<u8>, at: &mut Vec<usize>, i: usize| {
        out.push(b[i]);
        if track {
            at.push(i);
        }
    };
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\'' || b[i] == b'"' {
            let quote = b[i];
            keep(&mut out, &mut at, i);
            i += 1;
            while i < b.len() {
                keep(&mut out, &mut at, i);
                if b[i] == quote {
                    if i + 1 < b.len() && b[i + 1] == quote {
                        i += 1;
                        keep(&mut out, &mut at, i);
                    } else {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
        } else if b[i..].starts_with(b"--") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            let start = i;
            match find_bytes(&b[i + 2..], b"*/") {
                Some(end) => i += end + 4,
                None => i = b.len(),
            }
            out.push(b' ');
            if track {
                at.push(start);
            }
        } else {
            keep(&mut out, &mut at, i);
            i += 1;
        }
    }
    // Only whole comments and whole quoted runs are dropped or kept, so the
    // bytes left are valid UTF-8.
    (String::from_utf8(out).unwrap_or_default(), at)
}

pub(crate) fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The first occurrence of a keyword at the top level, as a whole word,
/// case-insensitively.
pub fn first_top_level(s: &str, word: &str) -> Option<usize> {
    find_word(s, word, false)
}

/// The same, from the end.
pub fn last_top_level(s: &str, word: &str) -> Option<usize> {
    find_word(s, word, true)
}

fn find_word(s: &str, word: &str, last: bool) -> Option<usize> {
    let lower = s.as_bytes().to_ascii_lowercase();
    let w = word.as_bytes();
    let mut sc = Scanner::new(s);
    let mut found = None;
    while !sc.done() {
        let at = sc.i;
        let top = sc.at_top();
        sc.step();
        if !top || !lower[at..].starts_with(w) || !bounded_at(&lower, at, w.len()) {
            continue;
        }
        if !last {
            return Some(at);
        }
        found = Some(at);
    }
    found
}

/// Whether the run of length n starting at i is a whole word.
pub fn bounded_at(s: &[u8], i: usize, n: usize) -> bool {
    if i > 0 && is_ident_byte(s[i - 1]) {
        return false;
    }
    let end = i + n;
    !(end < s.len() && is_ident_byte(s[end]))
}

pub fn is_ident_byte(c: u8) -> bool {
    c == b'_' || c == b'$' || c.is_ascii_alphanumeric()
}

/// Cuts on a separator that is at the top level.
pub fn split_top_level(s: &str, sep: u8) -> Vec<&str> {
    let mut out = Vec::new();
    let mut sc = Scanner::new(s);
    let mut start = 0;
    while !sc.done() {
        let at = sc.i;
        let top = sc.at_top();
        let (ch, _) = sc.step();
        if top && ch == sep {
            out.push(&s[start..at]);
            start = sc.i;
        }
    }
    out.push(&s[start..]);
    out
}

/// Splits on whitespace at the top level, so that `COALESCE(a, b) AS x` comes
/// back as three fields and not five.
pub fn split_top_level_fields(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut sc = Scanner::new(s);
    let mut start: Option<usize> = None;
    while !sc.done() {
        let at = sc.i;
        let top = sc.at_top();
        let (ch, _) = sc.step();
        if top && matches!(ch, b' ' | b'\t' | b'\n' | b'\r') {
            if let Some(st) = start.take() {
                out.push(&s[st..at]);
            }
            continue;
        }
        if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

/// Every way SQL spells "and now another table".
pub const JOIN_WORDS: [&str; 10] = [
    "left outer join",
    "right outer join",
    "full outer join",
    "cross join",
    "inner join",
    "left join",
    "right join",
    "full join",
    "natural join",
    "join",
];

/// Cuts a FROM clause into its tables.
pub fn split_joins(part: &str) -> Vec<&str> {
    let mut pieces = vec![part];
    for word in JOIN_WORDS {
        pieces = pieces.into_iter().flat_map(|p| split_on_word(p, word)).collect();
    }
    pieces
}

pub fn split_on_word<'a>(mut s: &'a str, word: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    loop {
        match first_top_level(s, word) {
            None => {
                out.push(s);
                return out;
            }
            Some(at) => {
                out.push(&s[..at]);
                s = &s[at + word.len()..];
            }
        }
    }
}

/// The words that make one query out of several. A query built with them has
/// as many output lists as it has branches, lined up by position.
pub const SET_OPS: [&str; 4] = ["union", "intersect", "except", "minus"];

/// Cuts a query into its branches at the top level, whole when there are none.
///
/// The leading ALL or DISTINCT of a branch is dropped with the keyword: it says
/// how the rows are merged, which a column's origin does not depend on.
pub fn split_set_ops(s: &str) -> Vec<&str> {
    let mut parts = vec![s];
    for word in SET_OPS {
        parts = parts.into_iter().flat_map(|p| split_on_word(p, word)).collect();
    }
    if parts.len() == 1 {
        return parts;
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let mut part = part.trim();
        for word in ["all", "distinct"] {
            if has_word_prefix(part, word) {
                part = part[word.len()..].trim();
            }
        }
        // A branch someone wrote in brackets is the same branch.
        if part.starts_with('(') && match_paren(part) == Some(part.len() - 1) {
            part = part[1..part.len() - 1].trim();
        }
        if !part.is_empty() {
            out.push(part);
        }
    }
    out
}

/// The index of the bracket closing the one at position 0.
pub fn match_paren(s: &str) -> Option<usize> {
    if !s.starts_with('(') {
        return None;
    }
    let b = s.as_bytes();
    let mut sc = Scanner::new(s);
    while !sc.done() {
        let at = sc.i;
        sc.step();
        if sc.depth == 0 && !sc.in_string && !sc.in_quoted && b[at] == b')' {
            return Some(at);
        }
    }
    None
}

/// Reads `a`, `"a"`, `a.b`, `"a"."b"` into its parts, and `None` for anything
/// that is not purely that — which is how a plain column reference is told
/// apart from an expression.
pub fn split_qualified(expr: &str) -> Option<Vec<String>> {
    let mut s = expr.trim();
    if s.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    loop {
        if let Some(rest) = s.strip_prefix('"') {
            let end = rest.find('"')?;
            parts.push(rest[..end].to_string());
            s = &rest[end + 1..];
        } else {
            let n = s.bytes().take_while(|&c| is_ident_byte(c)).count();
            if n == 0 {
                return None;
            }
            parts.push(s[..n].to_string());
            s = &s[n..];
        }
        s = s.trim();
        if s.is_empty() {
            return Some(parts);
        }
        // An operator, a bracket: not a plain reference.
        s = s.strip_prefix('.')?.trim();
    }
}

/// Every name in an expression that reads like a column. See
/// `scan_expression` for what it leaves out and why.
pub fn identifiers(expr: &str) -> Vec<ColumnRef> {
    dedupe_refs(scan_expression(expr).refs.into_iter().map(|r| r.r#ref).collect())
}

pub struct QualifiedPrefix {
    pub parts: Vec<String>,
    pub length: usize,
}

/// Reads a qualified name off the front of a string and says how many bytes it
/// took.
pub fn split_qualified_prefix(s: &str) -> QualifiedPrefix {
    let b = s.as_bytes();
    let mut out = QualifiedPrefix { parts: Vec::new(), length: 0 };
    let mut i = 0;
    loop {
        if i < b.len() && b[i] == b'"' {
            let Some(end) = s[i + 1..].find('"') else { return out };
            out.parts.push(s[i + 1..i + 1 + end].to_string());
            i += end + 2;
        } else {
            let j = i + b[i..].iter().take_while(|&&c| is_ident_byte(c)).count();
            if j == i {
                return out;
            }
            out.parts.push(s[i..j].to_string());
            i = j;
        }
        out.length = i;
        if i < b.len() && b[i] == b'.' {
            i += 1;
            continue;
        }
        return out;
    }
}

/// The words that can appear where a column would and are not one. Short on
/// purpose: anything missing costs a spurious source on a derived column, which
/// is a small and visible error rather than a silent one.
static KEYWORDS: std::sync::LazyLock<HashSet<&'static str>> = std::sync::LazyLock::new(|| {
    "and or not null is in between like ilike case when then else end as distinct over partition by \
     order asc desc interval date timestamp cast true false current_date current_timestamp select from \
     where group having on using join left right inner outer full cross union all rows range preceding \
     following unbounded current row nulls first last with exists any some window limit offset qualify"
        .split_whitespace()
        .collect()
});

/// Whether a word is a keyword rather than a name; exported for the demo's
/// test, which checks that no generated query claims a column named AND.
pub fn looks_like_keyword(word: &str) -> bool {
    is_keyword(word)
}

pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(word.trim_matches('"').to_ascii_lowercase().as_str())
}

/// A set of words from a whitespace-separated list.
pub fn word_set(words: &'static str) -> HashSet<&'static str> {
    words.split_whitespace().collect()
}

pub fn is_bare_ident(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if s.len() > 1 && s.starts_with('"') && s.ends_with('"') {
        return true;
    }
    if s.as_bytes()[0].is_ascii_digit() {
        return false;
    }
    s.bytes().all(is_ident_byte) && !is_keyword(s)
}

pub fn ends_with_operator(s: &str) -> bool {
    let s = s.trim();
    match s.as_bytes().last() {
        None => true,
        Some(b'+' | b'-' | b'*' | b'/' | b'%' | b'|' | b'&' | b'=' | b'<' | b'>' | b',' | b'(') => true,
        Some(_) => is_keyword(s),
    }
}

pub fn has_word_prefix(s: &str, word: &str) -> bool {
    let t = s.trim().as_bytes();
    let w = word.as_bytes();
    t.len() >= w.len() && t[..w.len()].eq_ignore_ascii_case(w) && bounded_at(t, 0, w.len())
}

pub fn unquote_ident(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        return s[1..s.len() - 1].replace("\"\"", "\"");
    }
    s.to_string()
}

/// The table out of `"ANALYTICS"."DKU"."CLIENTS"`, which is the part a dataset's
/// address can be matched against.
///
/// A `${…}` is not an identifier, so `split_qualified` gives up on
/// `${DB}.${SCHEMA}.${projectKey}_clients`. Falling back to the whole name kept
/// the database and the schema in it, and the table matched no dataset.
pub fn last_segment(name: &str) -> String {
    if let Some(parts) = split_qualified(name) {
        if let Some(last) = parts.last() {
            return last.clone();
        }
    }
    unquote_ident(super::scope::last_written(name))
}

pub fn dedupe_refs(input: Vec<ColumnRef>) -> Vec<ColumnRef> {
    let mut seen = HashSet::new();
    input
        .into_iter()
        .filter(|r| seen.insert((r.qualifier.to_ascii_lowercase(), r.column.to_ascii_lowercase())))
        .collect()
}

pub fn dedupe_from(input: Vec<FromRef>) -> Vec<FromRef> {
    let mut seen = HashSet::new();
    input.into_iter().filter(|f| seen.insert(format!("{}|{}", f.table, f.alias).to_ascii_lowercase())).collect()
}

pub fn non_empty(a: &str, b: &str) -> String {
    if a.is_empty() { b.to_string() } else { a.to_string() }
}

/// `strings.EqualFold` for the names this code compares: ASCII case only, which
/// is what SQL's unquoted names fold.
pub fn eq_fold(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (a.len() == b.len() && a.to_lowercase() == b.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_level_ignores_brackets_strings_and_names() {
        assert_eq!(split_top_level("a, f(b, c), 'x,y', \"p,q\"", b','), vec!["a", " f(b, c)", " 'x,y'", " \"p,q\""]);
        assert_eq!(first_top_level("select (select 1) from t", "select"), Some(0));
        assert_eq!(last_top_level("select (select 1) from t", "select"), Some(0));
        assert_eq!(first_top_level("selected from", "select"), None);
        assert_eq!(match_paren("(a (b) ')') x"), Some(10));
    }

    #[test]
    fn comments_go_and_strings_stay() {
        assert_eq!(strip_comments("a -- c\nb /* d */ '--x'"), "a \nb   '--x'");
        let (s, at) = strip_comments_at("é--x\nb", true);
        assert_eq!(s, "é\nb");
        assert_eq!(at, vec![0, 1, 5, 6]);
    }

    #[test]
    fn non_ascii_text_never_cuts_a_character() {
        assert_eq!(first_top_level("SÉLECT é from t", "from"), Some(11));
        assert_eq!(split_top_level_fields("état  AS  « x »"), vec!["état", "AS", "«", "x", "»"]);
        assert!(has_word_prefix("  WITH x", "with"));
        assert!(!has_word_prefix("é", "with"));
    }

    #[test]
    fn qualified_names_split_and_expressions_do_not() {
        assert_eq!(split_qualified("\"A\".b . c"), Some(vec!["A".into(), "b".into(), "c".into()]));
        assert_eq!(split_qualified("a + b"), None);
        assert_eq!(last_segment("\"ANALYTICS\".\"DKU\".\"CLIENTS\""), "CLIENTS");
    }
}

/// The first `n` bytes of `s`, moved back to the start of a character: a cut in
/// the middle of an é is a byte sequence that would be drawn as a replacement
/// character.
pub fn cut_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut n = n;
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

/// An expression on one line and at most ninety bytes, for a note.
pub fn shorten(expr: &str) -> String {
    let expr = expr.split_whitespace().collect::<Vec<_>>().join(" ");
    if expr.len() <= 90 {
        return expr;
    }
    format!("{}…", cut_bytes(&expr, 87))
}
