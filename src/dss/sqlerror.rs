//! Where a database's error points, in the text that was typed.
//!
//! A database speaks of the text it received, and that is not the text on
//! screen: the variables are replaced, the comments are out, and the query sits
//! inside the wrapper that limits its rows — or is one statement of a script
//! joined to the others. The place it names is read back through each of those
//! steps, and where one of them cannot be crossed the answer says so instead of
//! marking the nearest word.

use crate::i18n::tr;
use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use super::data::split_statements;
use super::sqlformat::{TokKind, lex_sql};
use super::sqllint::LintText;
use super::sqltext::{is_ident_byte, strip_comments_at};
use super::variables::{VAR_PATTERN, VarSources, substitute};

/// Where a database's error points.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ErrorPlace {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<ErrorMark>,
    /// What the marks are, or — with none — where the reading stopped.
    pub note: String,
}

/// A stretch of the typed text, in UTF-16 units as the other readings give it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ErrorMark {
    pub line: usize,
    pub from: usize,
    pub to: usize,
}

/// What a run sent, with what it takes to read it back.
#[derive(Clone, Debug, Default)]
pub struct RunText {
    pub typed: String,
    pub vars: VarSources,
    /// The typed text with its variables replaced, as the run did it.
    pub substituted: String,
    /// What went to the database.
    pub sql: String,
    /// The statements of `substituted` that `sql` holds, in order, 0-based: all
    /// of them for a script, the chosen one otherwise.
    pub sent: Vec<usize>,
}

/// Snowflake: "syntax error line 3 at position 12 unexpected 'FORM'." The line
/// is 1-based, the position a 0-based column in characters.
static POS_LINE_AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bline (\d+) at position (\d+)").unwrap());
/// BigQuery: "… at [3:13]", both 1-based.
static POS_BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"at \[(\d+):(\d+)\]").unwrap());
/// PostgreSQL and those built on it: "Position: 45", 1-based characters into
/// the whole query.
static POS_ABSOLUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bposition: ?(\d+)").unwrap());

/// What the place holds, when the message says: a check that the place was read
/// right, and the length of the mark.
static QUOTED_TOKEN: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [Regex::new(r"unexpected '((?:[^']|'')*)'").unwrap(), Regex::new(r#"at or near "((?:[^"]|"")*)""#).unwrap()]
});

/// Names the message is about. Without a position, they are looked for in the
/// text.
static QUOTED_NAME: LazyLock<[Regex; 3]> = LazyLock::new(|| {
    [
        Regex::new(r"(?i)invalid identifier '((?:[^']|'')+)'").unwrap(),
        Regex::new(r"(?i)(?:object|table|view|schema|database) '((?:[^']|'')+)' does not exist").unwrap(),
        Regex::new(r#"(?i)(?:column|relation|table) "((?:[^"]|"")+)" does not exist"#).unwrap(),
    ]
});

fn unquote_message(s: &str) -> String {
    s.replace("''", "'").replace("\"\"", "\"")
}

fn first_capture(res: &[Regex], message: &str) -> String {
    res.iter().find_map(|re| re.captures(message)).map(|m| unquote_message(&m[1])).unwrap_or_default()
}

fn num(s: &str) -> usize {
    s.parse().unwrap_or(0)
}

/// Reads a database's error message for the place it names, and finds that
/// place in what was typed. `None` when the message names no place at all: the
/// message is then all there is to say.
pub fn locate_error(rt: &RunText, message: &str) -> Option<ErrorPlace> {
    let token = first_capture(&*QUOTED_TOKEN, message);
    let name = first_capture(&*QUOTED_NAME, message);
    let look = if token.is_empty() { name.clone() } else { token };

    // Each reading of the position is a candidate: a script's line may count
    // from the start of the whole text or of the statement that failed, and the
    // message does not say which.
    let cands: Vec<usize> = if let Some(m) = POS_LINE_AT.captures(message) {
        line_candidates(rt, num(&m[1]), num(&m[2]) as i64)
    } else if let Some(m) = POS_BRACKET.captures(message) {
        line_candidates(rt, num(&m[1]), num(&m[2]) as i64 - 1)
    } else if let Some(m) = POS_ABSOLUTE.captures(message) {
        let n = num(&m[1]);
        let chars = rt.sql.chars().count();
        if n >= 1 && n - 1 <= chars {
            vec![rt.sql.char_indices().nth(n - 1).map(|(i, _)| i).unwrap_or(rt.sql.len())]
        } else {
            Vec::new()
        }
    } else {
        if name.is_empty() {
            return None;
        }
        return Some(find_name(&rt.typed, &name));
    };
    if cands.is_empty() {
        return Some(ErrorPlace {
            note: tr("The position the database gives is outside the text sent: it is not marked.", "La position donnée par la base est hors du texte envoyé : elle n'est pas marquée.").into(),
            ..Default::default()
        });
    }
    let sm = match read_back(rt) {
        Ok(sm) => sm,
        Err(why) => return Some(ErrorPlace { note: why.into(), ..Default::default() }),
    };
    let mut hits: Vec<(ErrorMark, String)> = Vec::new();
    let mut seen = HashSet::new();
    let (mut mismatch, mut outside) = (false, false);
    for p in cands {
        let Some(end) = span_at(&rt.sql, p, &look) else {
            mismatch = true;
            continue;
        };
        let Some((mark, note)) = sm.mark(p, end) else {
            outside = true;
            continue;
        };
        if seen.insert((mark.from, mark.to)) {
            hits.push((mark, note));
        }
    }
    if hits.len() == 1 {
        let (mark, n) = &hits[0];
        let mut note = format!("{} {}", tr("Line", "Ligne"), mark.line);
        if !n.is_empty() {
            note += &format!(", {n}");
        }
        return Some(ErrorPlace { marks: vec![*mark], note: note + "." });
    }
    let note = if hits.len() > 1 {
        tr(
            "The database gives a line without saying which statement of the script it counts from: several places are possible, none is marked.",
            "La base donne une ligne sans dire de quelle instruction du script elle compte : plusieurs places sont possibles, aucune n'est marquée.",
        )
        .to_string()
    } else if outside {
        tr(
            "The database points at what legato adds around the query to limit its rows, not at the typed text: nothing is marked.",
            "La base désigne ce que legato ajoute autour de la requête pour en limiter les lignes, pas le texte tapé : rien n'est marqué.",
        )
        .to_string()
    } else if mismatch {
        tr(
            format!("At the position the database gives, the text sent does not hold « {look} »: the place is not marked."),
            format!("À la position donnée par la base, le texte envoyé ne porte pas « {look} » : la place n'est pas marquée."),
        )
    } else {
        return None;
    };
    Some(ErrorPlace { note, ..Default::default() })
}

/// A line and a 0-based column as offsets of the SQL: from its start, and from
/// the start of each statement it holds when there are several.
fn line_candidates(rt: &RunText, line: usize, col: i64) -> Vec<usize> {
    let mut bases = vec![0];
    if rt.sent.len() > 1 {
        if let Some(starts) = statement_starts(rt) {
            bases.extend(&starts[1..]);
        }
    }
    let mut out = Vec::new();
    'bases: for base in bases {
        let mut at = base;
        for _ in 1..line {
            match rt.sql[at..].find('\n') {
                Some(nl) => at += nl + 1,
                None => continue 'bases,
            }
        }
        if let Some(p) = rune_offset(&rt.sql, at, col) {
            out.push(p);
        }
    }
    out
}

/// The byte offset `n` characters after `from`, staying on its line.
fn rune_offset(s: &str, from: usize, n: i64) -> Option<usize> {
    if n < 0 {
        return None;
    }
    let mut at = from;
    for _ in 0..n {
        if at >= s.len() || s.as_bytes()[at] == b'\n' {
            return None;
        }
        at += s[at..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
    Some(at)
}

/// Where the mark that starts at p ends. With the words the message quotes,
/// they must be there — in any case, and with or without the double quotes of a
/// quoted name, since Snowflake reports names upper-cased and bare — or the
/// place was not read right. Without them, the mark is the word at p.
fn span_at(s: &str, p: usize, look: &str) -> Option<usize> {
    let b = s.as_bytes();
    if look == "<EOF>" {
        let rest = s[p..].trim();
        return (rest.is_empty() || rest.starts_with(')')).then_some(p);
    }
    if !look.is_empty() {
        let mut i = p;
        for r in look.chars() {
            while i < b.len() && b[i] == b'"' && r != '"' {
                i += 1;
            }
            let c = s.get(i..).and_then(|t| t.chars().next())?;
            if !c.to_lowercase().eq(r.to_lowercase()) {
                return None;
            }
            i += c.len_utf8();
        }
        if i < b.len() && b[i] == b'"' {
            i += 1;
        }
        return Some(i);
    }
    if p >= b.len() {
        return Some(p);
    }
    let mut i = p;
    while i < b.len() && (is_ident_byte(b[i]) || b[i] >= 0x80) {
        i += 1;
    }
    if i == p {
        i += s[p..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
    Some(i)
}

/// The way back from the SQL to the typed text.
struct SentMap<'a> {
    rt: &'a RunText,
    typed: LintText<'a>,
    /// Where each sent statement starts and ends in the SQL…
    sql_at: Vec<usize>,
    sql_end: Vec<usize>,
    /// …and starts in the comment-free text.
    cut_at: Vec<usize>,
    /// For each byte of the comment-free text, its offset in the typed text; a
    /// byte of a variable's value holds -1-k, k the index in `vars`.
    from: Vec<i64>,
    vars: Vec<(usize, usize)>,
}

fn lost() -> &'static str {
    tr("The text sent does not read back onto the typed text: the place is not marked.", "Le texte envoyé ne se relit pas sur le texte tapé : la place n'est pas marquée.")
}

/// Rebuilds what was sent from what was typed, keeping where every byte came
/// from, and checks the rebuilt text against the real one: a step of the run
/// that this does not reproduce shows up as a difference, and the answer is
/// then that the place cannot be read back — never a mark off by what that step
/// changed.
fn read_back(rt: &RunText) -> Result<SentMap<'_>, &'static str> {
    let mut sub = String::with_capacity(rt.typed.len());
    let mut from: Vec<i64> = Vec::with_capacity(rt.typed.len());
    let mut vars = Vec::new();
    let mut at = 0;
    for m in VAR_PATTERN.find_iter(&rt.typed) {
        from.extend((at..m.start()).map(|i| i as i64));
        sub.push_str(&rt.typed[at..m.start()]);
        // One occurrence expanded alone is what the run made of it: the later
        // passes of `substitute` only ever work inside a value.
        let (value, _, missing) = substitute(m.as_str(), &rt.vars);
        if !missing.is_empty() {
            return Err(lost());
        }
        let k = vars.len() as i64;
        vars.push((m.start(), m.end()));
        from.extend(std::iter::repeat_n(-1 - k, value.len()));
        sub.push_str(&value);
        at = m.end();
    }
    from.extend((at..rt.typed.len()).map(|i| i as i64));
    sub.push_str(&rt.typed[at..]);
    if sub != rt.substituted {
        return Err(lost());
    }
    let (cut, idx) = strip_comments_at(&rt.substituted, true);
    let mut sm = SentMap {
        rt,
        typed: LintText::new(&rt.typed),
        sql_at: Vec::new(),
        sql_end: Vec::new(),
        cut_at: Vec::new(),
        from: idx.iter().map(|&j| from[j]).collect(),
        vars,
    };
    let stmts = split_statements(&rt.substituted);
    let mut cut_starts = Vec::with_capacity(stmts.len());
    let mut pos = 0;
    for st in &stmts {
        let i = cut[pos..].find(&st.sql).ok_or_else(lost)?;
        cut_starts.push(pos + i);
        pos += i + st.sql.len();
    }
    pos = 0;
    for &k in &rt.sent {
        let st = stmts.get(k).ok_or_else(lost)?;
        let i = rt.sql[pos..].find(&st.sql).ok_or_else(lost)?;
        sm.sql_at.push(pos + i);
        sm.sql_end.push(pos + i + st.sql.len());
        sm.cut_at.push(cut_starts[k]);
        pos += i + st.sql.len();
    }
    Ok(sm)
}

/// Where each sent statement starts in the SQL, as the database counts it:
/// after the join of the one before, so with the wrapper of the last included.
fn statement_starts(rt: &RunText) -> Option<Vec<usize>> {
    let sm = read_back(rt).ok()?;
    let mut starts = vec![0];
    for k in 1..sm.sql_at.len() {
        let j = rt.sql[sm.sql_end[k - 1]..].find(";\n")?;
        starts.push(sm.sql_end[k - 1] + j + 2);
    }
    Some(starts)
}

impl SentMap<'_> {
    /// The stretch of the typed text that bytes [p, end) of the SQL came from. A
    /// stretch in a variable's value is the variable, said; one outside every
    /// statement is the wrapper's, and not marked.
    fn mark(&self, mut p: usize, mut end: usize) -> Option<(ErrorMark, String)> {
        let sql = self.rt.sql.as_bytes();
        let mut k = None;
        for i in 0..self.sql_at.len() {
            if p >= self.sql_at[i] && p <= self.sql_end[i] {
                k = Some(i);
                break;
            }
            // Past the end with only blanks between: the wrapper's closing
            // parenthesis, where a query that stops short is found out. It is
            // the query's end that is wrong, not the wrapper.
            if p > self.sql_end[i] && self.rt.sql[self.sql_end[i]..p].trim().is_empty() {
                k = Some(i);
                p = self.sql_end[i];
                end = p;
                break;
            }
        }
        let k = k?;
        // A place at the very end of a statement — where Snowflake puts an
        // unexpected end — is about what comes last in it.
        let at_end = p == self.sql_end[k];
        if at_end {
            if p == self.sql_at[k] {
                return None;
            }
            p -= 1;
            while p > self.sql_at[k] && (sql[p] == b' ' || sql[p] == b'\n') {
                p -= 1;
            }
            let mut start = p;
            while start > self.sql_at[k] && is_ident_byte(sql[start - 1]) {
                start -= 1;
            }
            end = p + 1;
            p = start;
        }
        end = end.min(self.sql_end[k]);
        if end <= p {
            end = p + 1;
        }
        let mut a = *self.from.get(self.cut_at[k] + (p - self.sql_at[k]))?;
        let mut b = *self.from.get(self.cut_at[k] + (end - 1 - self.sql_at[k]))?;
        let mut note = String::new();
        if a < 0 || b < 0 {
            // In a value: the variable is what the text holds there.
            let v = if a >= 0 { b } else { a };
            let span = self.vars[(-1 - v) as usize];
            a = span.0 as i64;
            b = span.1 as i64 - 1;
            note = format!("{} {}", tr("in the value of", "dans la valeur de"), &self.rt.typed[span.0..span.1]);
        } else if b < a {
            return None;
        } else if at_end {
            note = tr("at the end of the statement, which stops before it is complete", "à la fin de l'instruction, qui s'arrête avant d'être complète").into();
        }
        let (a, b) = (a as usize, b as usize);
        Some((ErrorMark { line: self.typed.line(a), from: self.typed.off(a), to: self.typed.off(b + 1) }, note))
    }
}

/// Marks every place the typed text writes a name, when the message gives the
/// name and no position. Every one of them: the database did not say which, and
/// they are the same name.
fn find_name(typed: &str, name: &str) -> ErrorPlace {
    // Only where code is: a name in a comment or a string is not what failed.
    let mut code = String::with_capacity(typed.len());
    for t in lex_sql(typed) {
        if matches!(t.kind, TokKind::Comment | TokKind::Str) {
            code.push_str(&" ".repeat(t.text.len()));
        } else {
            code.push_str(&t.text);
        }
    }
    let s = code.as_str();
    let b = s.as_bytes();
    let x = LintText::new(typed);
    let mut marks = Vec::new();
    let mut p = 0;
    while p < b.len() {
        if !s.is_char_boundary(p) || (p > 0 && (is_ident_byte(b[p - 1]) || b[p - 1] >= 0x80 || b[p - 1] == b'.')) {
            p += 1;
            continue;
        }
        match span_at(s, p, name) {
            Some(end) if !(end < b.len() && (is_ident_byte(b[end]) || b[end] >= 0x80)) => {
                marks.push(ErrorMark { line: x.line(p), from: x.off(p), to: x.off(end) });
                p = end;
            }
            _ => p += 1,
        }
    }
    let note = match marks.len() {
        0 => tr(
            format!("« {name} » does not appear as such in the typed text, and the database gives no position: nothing is marked."),
            format!("« {name} » ne figure pas tel quel dans le texte tapé, et la base ne donne pas de position : rien n'est marqué."),
        ),
        1 => {
            let line = marks[0].line;
            tr(
                format!("Line {line}: the database gives no position, « {name} » is written only there."),
                format!("Ligne {line} : la base ne donne pas de position, « {name} » n'est écrit qu'à cet endroit."),
            )
        }
        n => tr(
            format!("The database gives no position: the {n} places where « {name} » is written are marked."),
            format!("La base ne donne pas de position : les {n} endroits où « {name} » est écrit sont marqués."),
        ),
    };
    ErrorPlace { marks, note }
}

#[cfg(test)]
mod tests;
