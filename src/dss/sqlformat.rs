//! Tidying a SQL recipe.
//!
//! The formatter changes nothing a database could read differently. It works on
//! tokens — strings, quoted names, comments and DSS variables are passed
//! through untouched — and each of the things it does can be switched off
//! (`sqlrules`). SQL's words and unquoted names are case-insensitive
//! everywhere; a name in quotes is not, and is never touched. The clauses are
//! never re-flowed: that is where formatters change a query's meaning, and a
//! recipe is production code. The layout steps only add or take away blanks
//! around the tokens, and move a comma across them.

use std::collections::HashSet;
use std::sync::LazyLock;

use super::sqlrules::FormatOptions;
use super::sqltext::{is_ident_byte, word_set};

/// How the formatter writes SQL's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeywordCase {
    Upper,
    Lower,
    #[default]
    Keep,
}

impl KeywordCase {
    pub fn parse(s: &str) -> KeywordCase {
        match s {
            "upper" => KeywordCase::Upper,
            "lower" => KeywordCase::Lower,
            _ => KeywordCase::Keep,
        }
    }
}

/// The words whose case is the language's, not the author's. Reserved words
/// only: a word that is also a common column name — date, first, last, row,
/// range — is left as written, since the formatter does not parse.
pub static FORMAT_WORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "select from where group by order having join inner left right full outer cross on as and or not in \
         exists between like ilike is null case when then else end union all distinct limit offset with over \
         partition asc desc true false interval qualify using lateral intersect except nulls window filter within \
         insert into values update set delete merge create table view drop alter truncate rows unbounded preceding \
         following temporary transient recursive if natural rlike regexp for any some of to tablesample minus \
         current_date current_time current_timestamp localtime localtimestamp",
    )
});

/// The functions written in the keywords' case, when followed by a parenthesis.
pub static FORMAT_FUNCS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "count sum avg min max coalesce nullif cast round floor ceil abs upper lower trim ltrim rtrim length substr \
         substring concat replace row_number rank dense_rank lag lead first_value last_value nvl iff greatest least \
         date_trunc dateadd datediff to_date to_char to_number extract current_date current_timestamp try_cast",
    )
});

/// The names of data types. They are words of the language only after `::` or
/// `as`: elsewhere, text, date or number is as likely a column.
pub static TYPE_NAMES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "int integer bigint smallint tinyint byteint float float4 float8 double real decimal numeric number dec \
         varchar char character string text binary varbinary boolean bool date datetime time timestamp \
         timestamp_ntz timestamp_ltz timestamp_tz variant object array geography geometry",
    )
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokKind {
    Word,
    Str,
    Quoted,
    Comment,
    Var,
    Space,
    Newline,
    Other,
}

/// A piece of SQL text, with what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tok {
    pub kind: TokKind,
    pub text: String,
}

impl Tok {
    fn new(kind: TokKind, text: impl Into<String>) -> Tok {
        Tok { kind, text: text.into() }
    }
    fn is(&self, kind: TokKind, text: &str) -> bool {
        self.kind == kind && self.text == text
    }
}

/// Cuts SQL into tokens, exactly: joined back, they are the text.
pub fn lex_sql(s: &str) -> Vec<Tok> {
    lex_sql_opts(s, false)
}

/// `lex_sql`, and `slash_comments` reads // to the end of the line as a comment,
/// as Snowflake does. The formatter leaves it off: a // that is not a comment in
/// the engine at hand would have its words recased for nothing. The linter turns
/// it on, because reading a commented-out query as live is the worse mistake.
pub fn lex_sql_opts(s: &str, slash_comments: bool) -> Vec<Tok> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let mut j = i + 1;
        let next = b.get(j).copied();
        let find = |from: usize, pat: &[u8]| super::sqltext::find_bytes(&b[from..], pat);
        let kind = if c == b'\n' {
            TokKind::Newline
        } else if matches!(c, b' ' | b'\t' | b'\r') {
            while j < b.len() && matches!(b[j], b' ' | b'\t' | b'\r') {
                j += 1;
            }
            TokKind::Space
        } else if (c == b'-' && next == Some(b'-')) || (slash_comments && c == b'/' && next == Some(b'/')) {
            while j < b.len() && b[j] != b'\n' {
                j += 1;
            }
            TokKind::Comment
        } else if c == b'/' && next == Some(b'*') {
            j = find(i + 2, b"*/").map(|e| i + 2 + e + 2).unwrap_or(b.len());
            TokKind::Comment
        } else if c == b'$' && next == Some(b'{') {
            j = find(i, b"}").map(|e| i + e + 1).unwrap_or(b.len());
            TokKind::Var
        } else if c == b'$' && next == Some(b'$') {
            // Snowflake's dollar-quoted string: a body of JavaScript or Python
            // holds words that are nobody's SQL.
            j = find(i + 2, b"$$").map(|e| i + 2 + e + 2).unwrap_or(b.len());
            TokKind::Str
        } else if c == b'\'' || c == b'"' {
            while j < b.len() {
                if b[j] == c {
                    if j + 1 < b.len() && b[j + 1] == c {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            if c == b'"' { TokKind::Quoted } else { TokKind::Str }
        } else if is_ident_byte(c) || c >= 0x80 {
            // The bytes of a multi-byte letter belong to the word: année is one
            // name, not "ann" and two stray bytes that let "on" be read out of
            // the end of "éon".
            while j < b.len() && (is_ident_byte(b[j]) || b[j] >= 0x80) {
                j += 1;
            }
            TokKind::Word
        } else {
            TokKind::Other
        };
        out.push(Tok::new(kind, &s[i..j]));
        i = j;
    }
    out
}

/// Tidies a query and says how many changes it made.
pub fn format_sql(s: &str, opts: &FormatOptions) -> (String, usize) {
    let (body, mut changes) = format_tokens(s, opts);
    let (body, laid) = layout_sql(&body, opts);
    changes += laid;
    if !opts.on("final-newline") {
        return (body, changes);
    }
    let mut out = format!("{}\n", body.trim_end_matches('\n'));
    if out.trim().is_empty() {
        out.clear();
    }
    if out != body {
        changes += 1;
    }
    (out, changes)
}

/// The formatting itself, without the layout and the final newline: what it
/// counts are changes made inside the text.
pub fn format_tokens(s: &str, opts: &FormatOptions) -> (String, usize) {
    let toks = lex_sql(s);
    let mut changes = 0;
    let mut ctx = NameContext::default();
    let mut b = String::with_capacity(s.len());
    for (i, t) in toks.iter().enumerate() {
        let mut text = t.text.clone();
        match t.kind {
            TokKind::Word => text = format_word(&toks, i, &ctx, opts),
            TokKind::Space => {
                // Nothing at the end of a line, and spaces rather than tabs.
                if i + 1 == toks.len() || toks[i + 1].kind == TokKind::Newline {
                    if opts.on("trailing-space") {
                        text.clear();
                    }
                } else if opts.on("tabs") {
                    text = text.replace('\t', "    ");
                }
            }
            TokKind::Comment if opts.on("trailing-space") => {
                // A comment's own trailing blanks, on each of its lines.
                text = text.split('\n').map(|l| l.trim_end_matches([' ', '\t', '\r'])).collect::<Vec<_>>().join("\n");
            }
            _ => {}
        }
        ctx.advance(&toks, i);
        if text != t.text {
            changes += 1;
        }
        b.push_str(&text);
    }
    (b, changes)
}

/// What the formatter must not recase around a word: a name is
/// case-insensitive when unquoted, but these are not names.
///
/// - A path into semi-structured data (`col:Key.Sub[0]`): Snowflake reads its
///   keys with their case.
/// - A stage path (`@stage/Dir/File.csv`): files are as case-sensitive as the
///   storage under them.
/// - What sits in backticks or brackets: another engine's quoted name.
/// - The word after `::`, which is a type.
#[derive(Default)]
struct NameContext {
    json: bool,
    stage: bool,
    backtick: bool,
    brackets: i32,
    after_cast: bool,
}

impl NameContext {
    fn protects(&self, word: &str) -> bool {
        if self.json || self.stage || self.backtick || self.brackets > 0 {
            return true;
        }
        // 1E5, 0xFF: a number is not a name.
        word.as_bytes().first().is_some_and(u8::is_ascii_digit)
    }

    /// Moves the context past toks[i], for the token that follows.
    fn advance(&mut self, toks: &[Tok], i: usize) {
        let t = &toks[i];
        self.after_cast = false;
        match t.kind {
            // A path goes on through its keys.
            TokKind::Word | TokKind::Quoted => {}
            TokKind::Str | TokKind::Var => self.json = false,
            TokKind::Other => {
                match t.text.as_str() {
                    "`" => {
                        self.backtick = !self.backtick;
                        self.json = false;
                    }
                    "[" | "." => {}
                    "]" => {
                        if self.brackets > 0 {
                            self.brackets -= 1;
                        }
                    }
                    "@" => {
                        self.stage = true;
                        self.json = false;
                    }
                    ":" => {
                        let prev = i > 0 && toks[i - 1].is(TokKind::Other, ":");
                        let next = i + 1 < toks.len() && toks[i + 1].is(TokKind::Other, ":");
                        self.json = !prev && !next;
                        self.after_cast = prev;
                    }
                    "," | ";" | "(" | ")" => {
                        self.json = false;
                        self.stage = false;
                    }
                    _ => self.json = false,
                }
                if t.text == "[" {
                    self.brackets += 1;
                }
            }
            _ => {
                self.json = false;
                self.stage = false;
            }
        }
    }
}

/// A word as the formatter writes it: the language's own words in the chosen
/// case, the names of columns and tables in lower case, and everything it
/// cannot be sure of as it was written.
fn format_word(toks: &[Tok], i: usize, ctx: &NameContext, opts: &FormatOptions) -> String {
    let text = &toks[i].text;
    if ctx.protects(text) {
        return text.clone();
    }
    let lower = text.to_lowercase();
    if is_language_word(toks, i, &lower, ctx) {
        return match opts.keywords {
            KeywordCase::Upper => text.to_uppercase(),
            KeywordCase::Lower => lower,
            KeywordCase::Keep => text.clone(),
        };
    }
    // A call to a function the formatter does not know, or a type the person
    // invented: its case is theirs.
    if (i + 1 < toks.len() && toks[i + 1].text == "(") || ctx.after_cast {
        return text.clone();
    }
    if opts.on("lowercase-names") { lower } else { text.clone() }
}

/// Whether a word is SQL's own here rather than a name.
fn is_language_word(toks: &[Tok], i: usize, lower: &str, ctx: &NameContext) -> bool {
    if FORMAT_WORDS.contains(lower) {
        return true;
    }
    if FORMAT_FUNCS.contains(lower) && next_non_space(toks, i) == "(" {
        return true;
    }
    let prev = prev_word(toks, i);
    (TYPE_NAMES.contains(lower) && (ctx.after_cast || prev == "as"))
        || (lower == "replace" && prev == "or")
        || (lower == "matched" && (prev == "not" || prev == "when"))
        || (lower == "row" && prev == "current")
        || (lower == "current" && next_word(toks, i) == "row")
        || ((lower == "first" || lower == "last") && prev == "nulls")
}

fn is_code(t: &Tok) -> bool {
    !matches!(t.kind, TokKind::Space | TokKind::Newline | TokKind::Comment)
}

/// The neighbouring token that is not a blank or a comment, lower-cased.
pub(crate) fn prev_word(toks: &[Tok], i: usize) -> String {
    toks[..i].iter().rev().find(|t| is_code(t)).map(|t| t.text.to_lowercase()).unwrap_or_default()
}

pub(crate) fn next_word(toks: &[Tok], i: usize) -> String {
    next_code(toks, i).map(|j| toks[j].text.to_lowercase()).unwrap_or_default()
}

/// The index of the token after toks[i] that is not a blank or a comment.
pub(crate) fn next_code(toks: &[Tok], i: usize) -> Option<usize> {
    (i + 1..toks.len()).find(|&j| is_code(&toks[j]))
}

fn next_non_space(toks: &[Tok], i: usize) -> &str {
    toks[i + 1..].iter().find(|t| t.kind != TokKind::Space).map(|t| t.text.as_str()).unwrap_or("")
}

// ---- the layout steps ---------------------------------------------------------
//
// One argument per line in a call, commas at the start of a line, and the
// indentation of what parentheses hold. They only add or remove blanks around
// the tokens, and a comma moves across blanks and comments; a second run changes
// nothing.

/// How far an argument sits in from the line its call starts on.
const WRAP_INDENT: usize = 4;

/// Runs the layout steps that are on, and counts what they changed.
pub fn layout_sql(s: &str, opts: &FormatOptions) -> (String, usize) {
    let (wrap, commas, indent) = (opts.on("wrap-args"), opts.on("leading-commas"), opts.on("indent"));
    if !wrap && !commas && !indent {
        return (s.to_string(), 0);
    }
    let mut toks = lex_sql(s);
    let mut changes = 0;
    if commas {
        // The commas the text already has at the end of a line; the ones a
        // wrap writes are not a change of the person's text.
        changes = leading_commas(&toks).1;
    }
    if wrap {
        let (t, n) = wrap_calls(&toks, commas);
        toks = t;
        changes += n;
    }
    if commas {
        toks = leading_commas(&toks).0;
    }
    if indent {
        let (t, n) = reindent(&toks);
        toks = t;
        changes += n;
    }
    let out = join_tokens(&toks);
    if out == s {
        return (s.to_string(), 0);
    }
    (out, changes.max(1))
}

fn newline() -> Tok {
    Tok::new(TokKind::Newline, "\n")
}

fn blanks(n: usize) -> Tok {
    Tok::new(TokKind::Space, " ".repeat(n))
}

fn comma() -> Tok {
    Tok::new(TokKind::Other, ",")
}

/// The width of a run of blanks, a tab counting for four.
fn blank_width(s: &str) -> usize {
    s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn is_blank(t: &Tok) -> bool {
    matches!(t.kind, TokKind::Space | TokKind::Newline)
}

fn is_line_comment(t: &Tok) -> bool {
    t.kind == TokKind::Comment && t.text.starts_with("--")
}

pub(crate) fn join_tokens(toks: &[Tok]) -> String {
    toks.iter().map(|t| t.text.as_str()).collect()
}

/// One argument of a call: its tokens, and the line comments that sit on its
/// line and must stay there when the comma lands after it.
#[derive(Clone)]
struct CallArg {
    lo: usize,
    hi: usize,
    trail: Vec<Tok>,
}

/// Puts each argument of a call on its own line, from two arguments up, the
/// closing parenthesis on a line of its own. It counts the calls that were not
/// already so — judged as they will be written.
fn wrap_calls(toks: &[Tok], commas_lead: bool) -> (Vec<Tok>, usize) {
    let same = |a: &[Tok], b: &[Tok]| {
        if commas_lead {
            join_tokens(&leading_commas(a).0) == join_tokens(&leading_commas(b).0)
        } else {
            join_tokens(a) == join_tokens(b)
        }
    };
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len() + 16);
    let mut changes = 0;
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if !t.is(TokKind::Other, "(") {
            out.push(t.clone());
            i += 1;
            continue;
        }
        let Some((close_at, args)) = call_at(toks, i) else {
            out.push(t.clone());
            i += 1;
            continue;
        };
        let base = line_indent(&out);
        let start = out.len();
        out.push(t.clone());
        let inner = base + WRAP_INDENT;
        for (n, a) in args.iter().enumerate() {
            out.push(newline());
            out.push(blanks(inner));
            // Leading, a call's commas are written here, at the column its
            // first argument starts at: moved by `leading_commas` they would
            // hang one column left of the arguments, and read as the list's.
            if commas_lead && n > 0 {
                out.push(comma());
                out.push(blanks(1));
            }
            let body = relativize(&toks[a.lo..a.hi], column_at(toks, a.lo));
            let (body, c) = wrap_calls(&body, commas_lead);
            changes += c;
            out.extend(indent_lines(&body, inner));
            let last = n == args.len() - 1;
            if !last && !commas_lead {
                if is_line_comment(&toks[a.hi - 1]) {
                    out.push(newline());
                    out.push(blanks(inner));
                }
                out.push(comma());
            }
            for c in &a.trail {
                out.push(blanks(1));
                out.push(c.clone());
            }
        }
        out.push(newline());
        if base > 0 {
            out.push(blanks(base));
        }
        out.push(toks[close_at].clone());
        if !same(&out[start..], &toks[i..=close_at]) {
            changes += 1;
        }
        i = close_at + 1;
    }
    (out, changes)
}

/// Whether the "(" at toks[i] opens the arguments of a function call with at
/// least two of them, and where it closes and what they are.
///
/// Not calls: what a keyword opens (IN, VALUES, OVER, USING…), the size of a
/// type (number(38, 0)), the column list of a table or CTE, and a subquery.
fn call_at(toks: &[Tok], i: usize) -> Option<(usize, Vec<CallArg>)> {
    let mut k = i.checked_sub(1)?;
    if k > 0
        && toks[k].kind == TokKind::Space
        && toks[k - 1].kind == TokKind::Word
        && FORMAT_FUNCS.contains(toks[k - 1].text.to_lowercase().as_str())
    {
        k -= 1;
    }
    if toks[k].kind != TokKind::Word {
        return None;
    }
    let name = toks[k].text.to_lowercase();
    if FORMAT_WORDS.contains(name.as_str()) || TYPE_NAMES.contains(name.as_str()) {
        return None;
    }
    if matches!(prev_word(toks, k).as_str(), "into" | "table" | "view") {
        return None;
    }
    let mut depth = 0;
    let mut close_at = None;
    for (j, t) in toks.iter().enumerate().skip(i) {
        if t.kind != TokKind::Other {
            continue;
        }
        match t.text.as_str() {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    close_at = Some(j);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_at = close_at?;
    let first = next_word(toks, i);
    if first == "select" || first == "with" {
        return None;
    }
    // cte(a, b) as (…) names columns; it does not call anything.
    if let Some(a) = next_code(toks, close_at) {
        if toks[a].text.eq_ignore_ascii_case("as") && next_word(toks, a) == "(" {
            return None;
        }
    }
    let args = split_args(toks, i + 1, close_at)?;
    if args.len() < 2 {
        return None;
    }
    Some((close_at, args))
}

/// Cuts toks[lo..hi] at the commas that belong to it, and trims each piece. It
/// gives up on an empty argument, which is not worth guessing at.
fn split_args(toks: &[Tok], lo: usize, hi: usize) -> Option<Vec<CallArg>> {
    let mut cuts = Vec::new();
    let mut depth = 0;
    for (j, t) in toks.iter().enumerate().take(hi).skip(lo) {
        if t.kind != TokKind::Other {
            continue;
        }
        match t.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "," if depth == 0 => cuts.push(j),
            _ => {}
        }
    }
    let mut args: Vec<CallArg> = Vec::new();
    let mut from = lo;
    for n in 0..=cuts.len() {
        let to = if n < cuts.len() { cuts[n] } else { hi };
        let mut a = CallArg { lo: from, hi: to, trail: Vec::new() };
        if n > 0 {
            // What follows a comma on its line, and ends it, is said of the
            // argument before.
            let mut q = a.lo;
            let mut comments = Vec::new();
            while q < a.hi && toks[q].kind == TokKind::Space {
                q += 1;
            }
            while q < a.hi && toks[q].kind == TokKind::Comment {
                comments.push(toks[q].clone());
                q += 1;
                while q < a.hi && toks[q].kind == TokKind::Space {
                    q += 1;
                }
            }
            if !comments.is_empty() && (q >= a.hi || toks[q].kind == TokKind::Newline) {
                args[n - 1].trail.extend(comments);
                a.lo = q;
            }
        }
        while a.lo < a.hi && is_blank(&toks[a.lo]) {
            a.lo += 1;
        }
        while a.hi > a.lo && is_blank(&toks[a.hi - 1]) {
            a.hi -= 1;
        }
        // A line comment after the argument, on its line, would swallow the
        // comma that is about to follow.
        let q = a.hi;
        if q > a.lo && is_line_comment(&toks[q - 1]) {
            let mut p = q - 1;
            while p > a.lo && toks[p - 1].kind == TokKind::Space {
                p -= 1;
            }
            if p > a.lo && toks[p - 1].kind != TokKind::Newline {
                a.trail.insert(0, toks[q - 1].clone());
                a.hi = p;
                while a.hi > a.lo && is_blank(&toks[a.hi - 1]) {
                    a.hi -= 1;
                }
            }
        }
        if a.hi <= a.lo {
            return None;
        }
        args.push(a);
        from = to + 1;
    }
    Some(args)
}

/// How far in the line being written starts. A leading comma is not
/// indentation: the closing parenthesis goes back under the comma.
fn line_indent(out: &[Tok]) -> usize {
    let k = out.iter().rposition(|t| t.kind == TokKind::Newline).map(|j| j + 1).unwrap_or(0);
    match out.get(k) {
        Some(t) if t.kind == TokKind::Space => blank_width(&t.text),
        _ => 0,
    }
}

/// The column toks[idx] starts at.
fn column_at(toks: &[Tok], idx: usize) -> usize {
    let mut col = 0;
    for t in toks[..idx].iter().rev() {
        if t.kind == TokKind::Newline {
            return col;
        }
        if let Some(at) = t.text.rfind('\n') {
            return col + t.text[at + 1..].chars().count();
        }
        col += if t.kind == TokKind::Space { blank_width(&t.text) } else { t.text.chars().count() };
    }
    col
}

/// Measures the indentation of an argument's own lines from the column it
/// starts at, so that `end` stays under the `case` it closes wherever the
/// argument is put.
fn relativize(body: &[Tok], from: usize) -> Vec<Tok> {
    let mut out = Vec::with_capacity(body.len());
    let mut k = 0;
    while k < body.len() {
        out.push(body[k].clone());
        if body[k].kind == TokKind::Newline && k + 1 < body.len() && body[k + 1].kind == TokKind::Space {
            k += 1;
            let w = blank_width(&body[k].text);
            if w > from {
                out.push(blanks(w - from));
            }
        }
        k += 1;
    }
    out
}

/// Moves the lines of an argument in by n, the blank ones apart.
fn indent_lines(body: &[Tok], n: usize) -> Vec<Tok> {
    let mut out = Vec::with_capacity(body.len() + 4);
    let mut k = 0;
    while k < body.len() {
        out.push(body[k].clone());
        if body[k].kind == TokKind::Newline {
            let (mut w, mut at) = (0, k + 1);
            if at < body.len() && body[at].kind == TokKind::Space {
                w = blank_width(&body[at].text);
                at += 1;
            }
            if at < body.len() && body[at].kind != TokKind::Newline {
                out.push(blanks(w + n));
                k = at;
                continue;
            }
        }
        k += 1;
    }
    out
}

/// Moves a comma that ends a line to the start of the next line that holds
/// code, one column left of what is there, so that the arguments stay where
/// they were. It counts the commas it moved.
fn leading_commas(toks: &[Tok]) -> (Vec<Tok>, usize) {
    let mut moves = HashSet::new();
    let mut into = HashSet::new();
    for (c, t) in toks.iter().enumerate() {
        if !t.is(TokKind::Other, ",") {
            continue;
        }
        let mut q = c + 1;
        while q < toks.len() && matches!(toks[q].kind, TokKind::Space | TokKind::Comment) {
            q += 1;
        }
        if q >= toks.len() || toks[q].kind != TokKind::Newline {
            continue;
        }
        // The next line that holds code: blank lines and comments are crossed.
        let mut ls = q + 1;
        while ls < toks.len() {
            let mut first = None;
            let mut end = ls;
            while end < toks.len() && toks[end].kind != TokKind::Newline {
                if first.is_none() && !matches!(toks[end].kind, TokKind::Space | TokKind::Comment) {
                    first = Some(end);
                }
                end += 1;
            }
            if let Some(f) = first {
                let f = &toks[f];
                if !(f.kind == TokKind::Other && matches!(f.text.as_str(), "," | ")" | ";")) {
                    moves.insert(c);
                    into.insert(ls);
                }
                break;
            }
            ls = end + 1;
        }
    }
    if moves.is_empty() {
        return (toks.to_vec(), 0);
    }
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len() + moves.len());
    for (k, t) in toks.iter().enumerate() {
        if moves.contains(&k) {
            // The blank that was before the comma would end the line.
            if out.last().is_some_and(|l| l.kind == TokKind::Space)
                && toks.get(k + 1).is_some_and(|n| n.kind == TokKind::Newline)
            {
                out.pop();
            }
            continue;
        }
        if into.contains(&k) {
            if t.kind == TokKind::Space {
                if !t.text.contains('\t') && blank_width(&t.text) >= 2 {
                    out.extend([blanks(blank_width(&t.text) - 2), comma(), blanks(1)]);
                } else if t.text.contains('\t') {
                    out.extend([t.clone(), comma(), blanks(1)]);
                } else {
                    out.extend([comma(), blanks(1)]);
                }
                continue;
            }
            out.extend([comma(), blanks(1)]);
        }
        out.push(t.clone());
    }
    (out, moves.len())
}

/// A parenthesis still open while the lines are re-indented.
struct OpenParen {
    /// The new indentation of the line it is on, and how far that line moved.
    indent: i64,
    delta: i64,
    /// Nothing but blanks and comments follow it on its line, so what it holds
    /// starts on the next one, one step in from its line.
    block: bool,
    /// How far the lines of a block move, set by its first line.
    shift: Option<i64>,
}

/// Puts what a parenthesis holds at the right depth: the lines of a block that a
/// parenthesis opens at the end of a line sit one step in from that line, and a
/// line that starts with the closing parenthesis goes back to it. A block moves
/// as a whole, from its first line, so the indentation inside it stays as it was
/// written. Lines outside any parenthesis are not touched: how far a clause sits
/// under another is the author's style, not a depth.
fn reindent(toks: &[Tok]) -> (Vec<Tok>, usize) {
    let mut out = Vec::with_capacity(toks.len() + 8);
    let mut stack: Vec<OpenParen> = Vec::new();
    let mut changes = 0;
    let (mut cur_delta, mut cur_indent) = (0i64, 0i64);
    let mut start = true;
    for (i, t) in toks.iter().enumerate() {
        if start {
            start = false;
            let (w, j) =
                if t.kind == TokKind::Space { (blank_width(&t.text) as i64, i + 1) } else { (0, i) };
            // A blank line keeps its blanks: they are the trailing-space step's.
            if j < toks.len() && toks[j].kind != TokKind::Newline {
                let mut want = w;
                if let Some(top) = stack.last_mut() {
                    let first = &toks[j];
                    want = if first.kind == TokKind::Other && is_closer(&first.text) {
                        top.indent
                    } else if top.block {
                        let shift = *top.shift.get_or_insert(top.indent + WRAP_INDENT as i64 - w);
                        w + shift
                    } else {
                        w + top.delta
                    };
                }
                let want = want.max(0);
                cur_delta = want - w;
                cur_indent = want;
                if want != w {
                    changes += 1;
                    if want > 0 {
                        out.push(blanks(want as usize));
                    }
                } else if t.kind == TokKind::Space {
                    out.push(t.clone());
                }
                if t.kind == TokKind::Space {
                    continue;
                }
            }
        }
        out.push(t.clone());
        if t.kind == TokKind::Newline {
            start = true;
        } else if t.kind == TokKind::Other && matches!(t.text.as_str(), "(" | "[" | "{") {
            stack.push(OpenParen { indent: cur_indent, delta: cur_delta, block: ends_line(toks, i + 1), shift: None });
        } else if t.kind == TokKind::Other && is_closer(&t.text) {
            stack.pop();
        }
    }
    (out, changes)
}

fn is_closer(s: &str) -> bool {
    matches!(s, ")" | "]" | "}")
}

/// Nothing but blanks and line comments lie between toks[i] and the end of its
/// line.
fn ends_line(toks: &[Tok], i: usize) -> bool {
    for t in &toks[i.min(toks.len())..] {
        match t.kind {
            TokKind::Newline => return true,
            TokKind::Space => {}
            TokKind::Comment if is_line_comment(t) => {}
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests;
