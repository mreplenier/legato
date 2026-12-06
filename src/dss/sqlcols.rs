//! Reading a query well enough to follow one column through it.
//!
//! This is not a SQL parser and must not be mistaken for one. It reads the shape
//! of a SELECT — its output list, its aliases, its FROM, its CTEs — and gives up
//! on everything else. The rule it is built on:
//!
//! **Never guess.** A column whose source cannot be read is reported as
//! unresolved, with the expression that defeated it. A trail that says "I lose
//! it here" is useful; a trail that invents a link is worse than no trail,
//! because it will be believed.
//!
//! What it handles is what real queries are mostly made of: `a`, `t.a`,
//! `a AS b`, `t.a AS b`, `*`, `t.*`, an expression over several columns, and
//! CTEs — which matter more than they look, because a query written with `WITH`
//! is a query whose final SELECT names none of the real tables.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::sqlexpr::{expr_kind, scan_expression};
use super::sqltext::*;

fn is_false(b: &bool) -> bool {
    !*b
}

/// Where one output column of a query comes from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ColumnOrigin {
    /// The column as the query names it on the way out.
    pub name: String,
    /// The columns it reads. One for a rename, several for an expression, none
    /// for something computed out of nothing (a literal, a CURRENT_DATE).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<ColumnRef>,
    /// The column is not a copy of its source but something computed from it —
    /// a SUM, a CASE, a concatenation. "total_amount comes from amount, aggregated"
    /// is a different fact from "id vient de client_id".
    #[serde(default, skip_serializing_if = "is_false")]
    pub derived: bool,
    /// The text this came out of, kept for saying what could not be read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expr: String,
    /// What sort of computation a derived column is: "window", "agg", "case",
    /// "cast", "func" or "expr".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// The expression that computed the column further down, when this query
    /// only recopies or wraps a column a CTE or a subquery had computed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inner: String,
    /// What the expression holds that could not be followed, so that the trail
    /// can say its answer for this column is not complete.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unread: String,
}

/// A column named in a query, with whatever qualified it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColumnRef {
    /// The table or alias in front of the dot, empty when there was none.
    /// Resolving it to a dataset is the caller's job.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub qualifier: String,
    pub column: String,
}

impl ColumnRef {
    pub fn new(qualifier: impl Into<String>, column: impl Into<String>) -> Self {
        ColumnRef { qualifier: qualifier.into(), column: column.into() }
    }
}

/// What a query says about its own output.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryColumns {
    /// One entry per output column, in order. Empty when the query could not be
    /// read at all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ColumnOrigin>,
    /// The output list carries a `*`: the query passes through everything it
    /// reads, and its output columns are not knowable from the query alone.
    /// `star_qualifiers` holds what was in front of the stars; `star_bare` tells
    /// `SELECT *` from `SELECT a.*`, which the qualifier list alone cannot.
    #[serde(default, skip_serializing_if = "is_false")]
    pub star: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub star_bare: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub star_qualifiers: Vec<String>,
    /// The names a star does not carry as they are: Snowflake's `* EXCLUDE (a)`
    /// drops them, `* REPLACE (… AS a)` and `* RENAME (a AS b)` give them as
    /// columns of their own, in `columns`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub star_except: Vec<String>,
    /// The tables the final SELECT reads, by alias. A CTE that was resolved does
    /// not appear here; what appears is what the query really touches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<FromRef>,
    /// Whether any of this is worth trusting.
    pub parsed: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// One table named in a FROM or a JOIN.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FromRef {
    /// The last segment of whatever was written: that is the part a dataset's
    /// address can be matched against.
    pub table: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub alias: String,
}

/// Where each output column of a query comes from.
///
/// Only SELECT statements. A script of several statements, an INSERT, anything
/// with a shape this does not recognise comes back unparsed and says why.
pub fn read_query_columns(sql: &str) -> QueryColumns {
    read_query(sql, 0, &mut QueryMemo::default())
}

/// Stops a query that refers to itself from taking the process with it. Not a
/// bound on honest queries: a recipe written as a chain of CTEs is ten deep.
pub const MAX_NESTING: usize = 32;

/// The queries already read in one parse, by text. A CTE that two others read is
/// read once: read again on each path, a chain of such diamonds cost two to the
/// power of its depth. Shared by reference count, which also gives the identity
/// `resolve` needs to tell one inner query from two.
#[derive(Default)]
struct QueryMemo(HashMap<String, Rc<QueryColumns>>);

impl QueryMemo {
    fn read(&mut self, sql: String, depth: usize) -> Rc<QueryColumns> {
        if let Some(q) = self.0.get(&sql) {
            return q.clone();
        }
        let q = Rc::new(read_query(&sql, depth, self));
        self.0.insert(sql, q.clone());
        q
    }
}

fn read_query(sql: &str, depth: usize, memo: &mut QueryMemo) -> QueryColumns {
    let clean = without_session_preamble(&strip_comments(sql));
    if clean.trim().is_empty() {
        return QueryColumns { reason: tr("empty query", "requête vide").into(), ..Default::default() };
    }

    // `INSERT INTO cible (a, b) SELECT x, y FROM …` is how a SQL script recipe
    // writes its output, and the names that come out are the ones in the
    // brackets. Read the query and rename by position, as the statement does.
    if let Some((names, rest)) = insert_targets(&clean) {
        let mut q = read_query(rest, depth, memo);
        for (col, name) in q.columns.iter_mut().zip(names) {
            col.name = name;
        }
        return q;
    }

    let (ctes, body) = split_ctes(&clean);

    // A query built with UNION is several queries, and SQL lines their output
    // lists up by position. Reading one of them dropped the other half of the
    // lineage without a word.
    let branches = split_set_ops(body);
    if branches.len() > 1 && depth < MAX_NESTING {
        return merge_branches(&ctes, &branches, depth, memo);
    }

    let Some(sel) = parse_select(body) else {
        return QueryColumns { reason: tr("no readable SELECT in this query", "aucun SELECT lisible dans cette requête").into(), ..Default::default() };
    };

    let mut out = QueryColumns { parsed: true, ..Default::default() };
    for item in &sel.items {
        if !item.star {
            out.columns.push(item.origin.clone());
        }
        out.columns.extend(item.extra.iter().cloned());
    }

    // What the FROM names that is not a real table: a CTE, or a subquery written
    // in place. Both are a name in the output list that resolves to another
    // query's output list, and are resolved together.
    let mut inner: HashMap<String, Rc<QueryColumns>> = HashMap::new();
    let mut real = Vec::new();
    // A FROM entry that is a query and could not be read: a bare `*` over it
    // covers columns nobody can list, so it stays a star.
    let mut opaque = false;
    if depth < MAX_NESTING {
        for f in &sel.from {
            let sub = if !f.sub.is_empty() {
                // With the WITH block carried in, because a subquery written
                // inside a query that has CTEs reads those CTEs.
                Some(memo.read(carry_ctes(&ctes, &f.sub), depth + 1))
            } else {
                ctes.get(&f.r#ref.table.to_ascii_lowercase()).map(|body| memo.read(carry_ctes(&ctes, body), depth + 1))
            };
            let Some(sub) = sub else {
                real.push(f.r#ref.clone());
                continue;
            };
            if !sub.parsed {
                opaque = true;
                continue;
            }
            for name in [&f.r#ref.alias, &f.r#ref.table] {
                if !name.is_empty() {
                    inner.insert(name.to_ascii_lowercase(), sub.clone());
                }
            }
            // Hoisted without their aliases: an alias belongs to the scope it
            // was written in, and at this level it names nothing.
            real.extend(sub.from.iter().map(|i| FromRef { table: i.table.clone(), alias: String::new() }));
        }
    } else {
        real.extend(sel.from.iter().map(|f| f.r#ref.clone()));
    }
    out.from = dedupe_from(real);
    if !inner.is_empty() {
        out.resolve(&inner);
    }
    out.expand_stars(&sel, &inner, opaque);
    out
}

impl QueryColumns {
    /// Puts the output list back in the order the SELECT wrote it, with every
    /// star over a CTE or a subquery replaced by the columns that query makes.
    ///
    /// A star over a query whose output list is known is not a star: it is that
    /// list. What stays a star is what really is one: a star over a real table,
    /// or over a query that itself ends in a star — said then in terms of the
    /// real tables, since the alias it was written against names nothing here.
    fn expand_stars(&mut self, sel: &ParsedSelect, inner: &HashMap<String, Rc<QueryColumns>>, opaque: bool) {
        let explicit = std::mem::take(&mut self.columns);
        let mut next = 0;
        for item in &sel.items {
            if !item.star {
                self.columns.push(explicit[next].clone());
                next += 1;
                continue;
            }
            self.expand_star(item, sel, inner, opaque);
            // What the star's REPLACE and RENAME made, after what it carried.
            self.columns.extend_from_slice(&explicit[next..next + item.extra.len()]);
            next += item.extra.len();
        }
        let mut seen = std::collections::HashSet::new();
        self.star_qualifiers.retain(|s| seen.insert(s.to_ascii_lowercase()));
    }

    fn expand_star(
        &mut self,
        item: &SelectItem,
        sel: &ParsedSelect,
        inner: &HashMap<String, Rc<QueryColumns>>,
        opaque: bool,
    ) {
        let keep = |q: &mut QueryColumns| {
            q.star = true;
            q.star_except.extend(item.drop.iter().cloned());
        };
        if !item.star_qualifier.is_empty() {
            match inner.get(&item.star_qualifier.to_ascii_lowercase()) {
                Some(sub) => self.pass_through(sub, &item.drop),
                None => {
                    keep(self);
                    self.star_qualifiers.push(item.star_qualifier.clone());
                }
            }
            return;
        }
        // A bare star covers every FROM entry, and an unreadable one would leave
        // a hole in the list nobody could point at: it stays what it was.
        if opaque || inner.is_empty() {
            keep(self);
            self.star_bare = true;
            return;
        }
        for f in &sel.from {
            let key = non_empty(&f.r#ref.alias, &f.r#ref.table);
            match inner.get(&key.to_ascii_lowercase()) {
                Some(sub) => self.pass_through(sub, &item.drop),
                None => {
                    keep(self);
                    self.star_qualifiers.push(key);
                }
            }
        }
    }

    /// A star of this query carries a column under its own name: there is a
    /// star, and no EXCLUDE, REPLACE or RENAME took the name out of it.
    pub fn star_carries(&self, column: &str) -> bool {
        self.star && !self.star_except.iter().any(|n| eq_fold(n, column))
    }

    /// Appends what a star over an inner query carries: its columns, with their
    /// sources said through its own FROM, and its own leftover star, said by the
    /// real tables it covers. `drop` is the names the star leaves out.
    fn pass_through(&mut self, sub: &QueryColumns, drop: &[String]) {
        for col in &sub.columns {
            if contains_fold(drop, &col.name) {
                continue;
            }
            let mut c = col.clone();
            c.sources = col.sources.iter().map(|s| sub.unalias(s.clone())).collect();
            self.columns.push(c);
        }
        if !sub.star {
            return;
        }
        self.star = true;
        self.star_except.extend(drop.iter().cloned());
        self.star_except.extend(sub.star_except.iter().cloned());
        if sub.star_bare {
            if sub.from.is_empty() {
                self.star_bare = true;
            }
            self.star_qualifiers.extend(sub.from.iter().map(|f| f.table.clone()));
        }
        for qual in &sub.star_qualifiers {
            self.star_qualifiers.push(sub.unalias(ColumnRef::new(qual.clone(), "")).qualifier);
        }
    }

    /// Rewrites every source that points at a CTE or a subquery into whatever
    /// that query read, so the trail comes out naming real columns of real
    /// tables.
    fn resolve(&mut self, inner: &HashMap<String, Rc<QueryColumns>>) {
        // A single inner source is the one case where an unqualified name has
        // only one place it can have come from. That is not a guess.
        let mut distinct: Vec<&Rc<QueryColumns>> = Vec::new();
        for sub in inner.values() {
            if !distinct.iter().any(|d| Rc::ptr_eq(d, sub)) {
                distinct.push(sub);
            }
        }
        let only = if distinct.len() == 1 { Some(distinct[0].clone()) } else { None };

        for col in &mut self.columns {
            let outer = col.clone();
            let mut resolved = Vec::new();
            for src in &outer.sources {
                let mut sub = inner.get(&src.qualifier.to_ascii_lowercase()).cloned();
                if sub.is_none() && src.qualifier.is_empty() {
                    sub = only.clone();
                }
                let Some(sub) = sub else {
                    resolved.push(src.clone());
                    continue;
                };
                let got = sub.columns.iter().find(|g| !g.name.is_empty() && eq_fold(&g.name, &src.column));
                if let Some(got) = got {
                    // Through the inner query's own FROM on the way out. Its
                    // sources are qualified by *its* aliases, which name nothing
                    // in this scope.
                    resolved.extend(got.sources.iter().map(|s| sub.unalias(s.clone())));
                    if got.derived {
                        col.derived = true;
                        // What computed the column is the inner expression, and
                        // an outer one that only recopies it has nothing to say
                        // about the computation. One that wraps it as well keeps
                        // its own and says what was inside.
                        if outer.derived {
                            col.inner = non_empty(&col.inner, &got.expr);
                        } else {
                            col.expr = got.expr.clone();
                            col.kind = got.kind.clone();
                            col.inner = got.inner.clone();
                        }
                    }
                    col.unread = non_empty(&col.unread, &got.unread);
                    continue;
                }
                // Not in its output list. If that list was a star the name it
                // was asked for is the name it read; otherwise the source is kept
                // as it was, the honest report about a column the inner query
                // does not appear to produce.
                if sub.star {
                    resolved.push(sub.unalias(ColumnRef::new("", src.column.clone())));
                } else {
                    resolved.push(src.clone());
                }
            }
            col.sources = dedupe_refs(resolved);
        }
    }

    /// Replaces a source's qualifier with the table that alias stood for in this
    /// query, so the reference means something to whoever reads it next.
    pub fn unalias(&self, mut r: ColumnRef) -> ColumnRef {
        if r.qualifier.is_empty() {
            // Unqualified, and one table in play: naming it is not a guess, and
            // it keeps the trail going through the common case.
            if self.from.len() == 1 {
                r.qualifier = self.from[0].table.clone();
            }
            return r;
        }
        for f in &self.from {
            if !f.alias.is_empty() && eq_fold(&f.alias, &r.qualifier) {
                r.qualifier = f.table.clone();
                return r;
            }
            if eq_fold(&f.table, &r.qualifier) {
                return r;
            }
        }
        // An alias this query does not have: it came from further in and cannot
        // be resolved here. Left as it is, so that what reads it can say so.
        r
    }
}

/// Drops the statements that only set up the session — `ALTER SESSION`,
/// `USE DATABASE`, `SET`, `CALL` — when one statement is left after them.
///
/// A Snowflake recipe in DSS routinely opens with those. Read as one text, the
/// WITH no longer stood at the head of it, so its CTEs were never found and the
/// final `SELECT * FROM joined` came out as a star over a table called
/// `joined`. Anything more than a preamble is left as it was, since which
/// statement feeds the output is then a question this does not answer.
pub fn without_session_preamble(sql: &str) -> String {
    let parts = split_top_level(sql, b';');
    let mut kept = Vec::new();
    let mut sets = HashMap::new();
    for part in &parts {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let lower = p.to_ascii_lowercase();
        if has_word_prefix(&lower, "set") {
            if let Some(m) = SET_LITERAL.captures(p) {
                sets.insert(m[1].to_ascii_lowercase(), m[2].replace("''", "'"));
            }
            continue;
        }
        if has_word_prefix(&lower, "use")
            || has_word_prefix(&lower, "call")
            || (has_word_prefix(&lower, "alter") && has_word_prefix(lower["alter".len()..].trim(), "session"))
        {
            continue;
        }
        kept.push(p);
    }
    if parts.len() < 2 || kept.len() != 1 {
        return sql.to_string();
    }
    with_identifiers(kept[0], &sets)
}

/// `SET name = 'text'`: a session variable given a string the script spells
/// out, the only kind whose value can be read here.
static SET_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^set\s+([a-z_][a-z0-9_]*)\s*=\s*'((?:[^']|'')*)'\s*$").unwrap());

/// Snowflake's `IDENTIFIER($name)` or `IDENTIFIER('text')`, a table named by a
/// string.
static IDENTIFIER_CALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bidentifier\s*\(\s*(?:\$([a-z_][a-z0-9_]*)|'((?:[^']|'')*)')\s*\)").unwrap()
});

/// Writes out the tables a query names through IDENTIFIER(). A variable the
/// script does not set to a string is left alone: its value is not in the text.
fn with_identifiers(stmt: &str, sets: &HashMap<String, String>) -> String {
    IDENTIFIER_CALL
        .replace_all(stmt, |m: &regex::Captures| match m.get(1) {
            None => m.get(2).map(|v| v.as_str()).unwrap_or("").replace("''", "'"),
            Some(var) => sets.get(&var.as_str().to_ascii_lowercase()).cloned().unwrap_or_else(|| m[0].to_string()),
        })
        .into_owned()
}

/// Reads every branch of a set operation and folds them into one answer, by
/// position: the name from the first branch that gives one, the sources from
/// every branch. A branch that could not be read is said rather than dropped.
fn merge_branches(ctes: &BTreeMap<String, String>, branches: &[&str], depth: usize, memo: &mut QueryMemo) -> QueryColumns {
    let mut out = QueryColumns::default();
    let mut unread = Vec::new();
    for branch in branches {
        let sub = memo.read(carry_ctes(ctes, branch), depth + 1);
        if !sub.parsed {
            unread.push(sub.reason.clone());
            continue;
        }
        out.parsed = true;
        out.star |= sub.star;
        out.star_bare |= sub.star_bare;
        out.star_qualifiers.extend(sub.star_qualifiers.iter().cloned());
        out.star_except.extend(sub.star_except.iter().cloned());
        out.from.extend(sub.from.iter().cloned());
        for (i, col) in sub.columns.iter().enumerate() {
            if i == out.columns.len() {
                out.columns.push(ColumnOrigin { name: col.name.clone(), expr: col.expr.clone(), ..Default::default() });
            }
            let o = &mut out.columns[i];
            if o.name.is_empty() {
                o.name = col.name.clone();
            }
            // Through the branch's own FROM on the way out, so that a merged
            // list does not leave the caller to guess which branch each came from.
            o.sources.extend(col.sources.iter().map(|s| sub.unalias(s.clone())));
            o.derived |= col.derived;
            o.kind = non_empty(&o.kind, &col.kind);
            o.inner = non_empty(&o.inner, &col.inner);
            o.unread = non_empty(&o.unread, &col.unread);
        }
    }
    for c in &mut out.columns {
        c.sources = dedupe_refs(std::mem::take(&mut c.sources));
    }
    out.from = dedupe_from(std::mem::take(&mut out.from));
    if !unread.is_empty() {
        out.reason = tr(format!("a branch of the union could not be read: {}", unread.join("; ")), format!("une branche de l'union n'a pas pu être lue : {}", unread.join(" ; ")));
    }
    if !out.parsed && out.reason.is_empty() {
        out.reason = tr("no readable branch in this union", "aucune branche lisible dans cette union").into();
    }
    out
}

/// Reads the column list of an INSERT INTO and hands back the query that feeds
/// it. Only the one shape, and only when it is the whole statement: renaming by
/// position out of a statement this did not fully understand is the kind of
/// guess that gets believed.
pub fn insert_targets(sql: &str) -> Option<(Vec<String>, &str)> {
    let trimmed = sql.trim();
    if !has_word_prefix(trimmed, "insert") {
        return None;
    }
    let open = trimmed.find('(')?;
    let end = match_paren(&trimmed[open..])?;
    let list = &trimmed[open + 1..open + end];
    let after = trimmed[open + end + 1..].trim();
    if !has_word_prefix(after, "select") && !has_word_prefix(after, "with") && !after.starts_with('(') {
        return None;
    }
    let mut names = Vec::new();
    for raw in split_top_level(list, b',') {
        let name = unquote_ident(raw.trim());
        if name.is_empty() || (!is_bare_ident(&name) && !raw.trim().starts_with('"')) {
            return None;
        }
        names.push(name);
    }
    if names.is_empty() { None } else { Some((names, after)) }
}

/// Puts the WITH block back in front of a CTE's body, so that a CTE reading
/// another CTE can be read the same way. In a fixed order, so that the same
/// query is the same text — which is what the memo knows it by.
pub fn carry_ctes(ctes: &BTreeMap<String, String>, body: &str) -> String {
    if ctes.is_empty() {
        return body.to_string();
    }
    let list: Vec<String> = ctes.iter().map(|(name, b)| format!("{name} AS ({b})")).collect();
    format!("WITH {} {}", list.join(", "), body)
}

// ---- the reading itself ----

#[derive(Clone, Debug, Default)]
pub(crate) struct SelectItem {
    pub origin: ColumnOrigin,
    pub star: bool,
    pub star_qualifier: String,
    /// A star's modifiers: the names it no longer carries as they are, and the
    /// columns its REPLACE and RENAME give in their place.
    pub drop: Vec<String>,
    pub extra: Vec<ColumnOrigin>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedSelect {
    pub items: Vec<SelectItem>,
    pub from: Vec<FromItem>,
}

/// One entry of a FROM: a table, or a subquery written in place with the text
/// of the query it holds.
#[derive(Clone, Debug, Default)]
pub(crate) struct FromItem {
    pub r#ref: FromRef,
    pub sub: String,
}

/// Reads the last top-level SELECT of a body and its FROM. The last one, not
/// the first: a subquery in a WHERE is not the query that writes the output.
pub(crate) fn parse_select(body: &str) -> Option<ParsedSelect> {
    let start = last_top_level(body, "select")?;
    // DISTINCT and friends sit between SELECT and the list, and say nothing
    // about where a column comes from.
    let mut rest = body[start + "select".len()..].trim();
    for word in ["distinct on", "distinct", "all"] {
        if has_word_prefix(rest, word) {
            rest = rest[word.len()..].trim();
            if rest.starts_with('(') {
                if let Some(end) = match_paren(rest).filter(|&e| e > 0) {
                    rest = rest[end + 1..].trim();
                }
            }
        }
    }
    let (list, from_part) = match first_top_level(rest, "from") {
        Some(at) => (&rest[..at], &rest[at + "from".len()..]),
        None => (rest, ""),
    };
    let mut out = ParsedSelect::default();
    for raw in split_top_level(list, b',') {
        let item = raw.trim();
        if !item.is_empty() {
            out.items.push(read_item(item));
        }
    }
    if !from_part.is_empty() {
        out.from = read_from(from_part);
    }
    if out.items.is_empty() { None } else { Some(out) }
}

/// What one entry of a SELECT list produces and from what.
pub(crate) fn read_item(item: &str) -> SelectItem {
    if let Some(star) = read_star(item) {
        return star;
    }
    let (expr, alias) = split_alias(item);
    let expr = expr.trim();

    if let Some(q) = expr.strip_suffix('*') {
        let qualifier = q.trim().trim_end_matches('.');
        return SelectItem {
            star: true,
            star_qualifier: unquote_ident(qualifier.trim()),
            ..Default::default()
        };
    }

    // A plain column reference: the one case that is a rename rather than a
    // computation. A keyword that parses as one — CURRENT_DATE, TRUE — is not a
    // column, and calling it one would put a source on a trail that reads
    // nothing.
    if let Some(r) = plain_ref(expr).filter(|r| !is_keyword(&r.column)) {
        let name = if alias.is_empty() { r.column.clone() } else { alias };
        return SelectItem {
            origin: ColumnOrigin { name, sources: vec![r], expr: expr.to_string(), ..Default::default() },
            ..Default::default()
        };
    }

    // Anything else: a computation. Every name it reads that is not a function,
    // a keyword or a type is a column it depends on — a reading of the words,
    // not of the database, which is why it is marked derived.
    let scan = scan_expression(expr);
    let mut refs: Vec<ColumnRef> = scan.refs.iter().map(|r| r.r#ref.clone()).collect();
    let mut origin = ColumnOrigin {
        name: alias,
        derived: true,
        expr: expr.split_whitespace().collect::<Vec<_>>().join(" "),
        kind: expr_kind(expr, &scan).into(),
        ..Default::default()
    };
    // A query written inside the expression has columns of its own: its output
    // is one value, and the columns it reads are read through its own tables.
    for sub in &scan.subs {
        let q = read_query(&sub.text, MAX_NESTING - 3, &mut QueryMemo::default());
        if !q.parsed || q.columns.len() != 1 || q.star {
            origin.unread = tr(format!("subquery in the expression, not followed: ({})", shorten(&sub.text)), format!("sous-requête dans l'expression, non suivie : ({})", shorten(&sub.text)));
        } else {
            refs.extend(q.columns[0].sources.iter().map(|s| q.unalias(s.clone())));
            if q.columns[0].sources.is_empty() {
                origin.unread =
                    tr(format!("subquery in the expression that reads no column: ({})", shorten(&sub.text)), format!("sous-requête dans l'expression qui ne lit aucune colonne : ({})", shorten(&sub.text)));
            }
            origin.unread = non_empty(&origin.unread, &q.columns[0].unread);
        }
    }
    // An expression with no alias has a name only the engine knows: reported as
    // unnamed rather than invented.
    origin.sources = dedupe_refs(refs);
    SelectItem { origin, ..Default::default() }
}

/// Separates an item from its output name: `expr AS name`, `expr name`, or
/// neither.
pub fn split_alias(item: &str) -> (&str, String) {
    let trimmed = item.trim();
    if let Some(at) = last_top_level(trimmed, "as") {
        return (&trimmed[..at], unquote_ident(trimmed[at + 2..].trim()));
    }
    // A trailing bare identifier is an alias only when something precedes it
    // and that does not end in an operator — `a + b c` aliases, `a +` does not.
    let fields = split_top_level_fields(trimmed);
    if fields.len() >= 2 {
        let last = fields[fields.len() - 1];
        if is_bare_ident(last) && !ends_with_operator(fields[fields.len() - 2]) {
            return (trimmed.strip_suffix(last).unwrap_or(trimmed), unquote_ident(last));
        }
    }
    (trimmed, String::new())
}

/// Reads a star, with what Snowflake lets follow it: `* EXCLUDE (a, b)`,
/// `* REPLACE (expr AS a)`, `* RENAME (a AS b)`. `* ILIKE 'pattern'` keeps a
/// star: which names the pattern lets through is the schema's to say.
fn read_star(item: &str) -> Option<SelectItem> {
    let s = item.trim();
    let at = s.find('*')?;
    let head = s[..at].trim();
    if !head.is_empty() && (!head.ends_with('.') || head.contains([' ', '(', ')', '\''])) {
        return None;
    }
    let mut out = SelectItem {
        star: true,
        star_qualifier: unquote_ident(head.strip_suffix('.').unwrap_or(head)),
        ..Default::default()
    };
    let mut rest = s[at + 1..].trim();
    while !rest.is_empty() {
        let word = leading_word(rest).to_ascii_lowercase();
        if word.is_empty() {
            return None;
        }
        rest = rest[word.len()..].trim();
        let args: Vec<&str>;
        if rest.starts_with('(') {
            let end = match_paren(rest)?;
            args = split_top_level(&rest[1..end], b',');
            rest = rest[end + 1..].trim();
        } else if word == "ilike" || word == "like" {
            let end = rest[1.min(rest.len())..].find('\'');
            match end {
                Some(end) if rest.starts_with('\'') => {
                    rest = rest[end + 2..].trim();
                    continue;
                }
                _ => return None,
            }
        } else {
            // One name, or for RENAME one `a AS b`, without brackets.
            let mut n = leading_word(rest).len();
            if word == "rename" {
                let fields: Vec<&str> = rest.split_whitespace().collect();
                if fields.len() >= 3 && fields[1].eq_ignore_ascii_case("as") {
                    n = rest.find(fields[2]).unwrap_or(0) + fields[2].len();
                }
            }
            args = vec![&rest[..n]];
            rest = rest[n..].trim();
        }
        for arg in args {
            let arg = arg.trim();
            match word.as_str() {
                "exclude" => out.drop.push(unquote_ident(arg)),
                "replace" | "rename" => {
                    let (expr, alias) = split_alias(arg);
                    if alias.is_empty() {
                        return None;
                    }
                    out.extra.push(read_item(arg).origin);
                    out.drop.push(alias);
                    if word == "rename" {
                        out.drop.push(unquote_ident(expr.trim()));
                    }
                }
                _ => return None,
            }
        }
    }
    Some(out)
}

/// The identifier a text starts with, or nothing.
fn leading_word(s: &str) -> &str {
    let n = s.bytes().take_while(|&c| is_ident_byte(c) || c == b'"').count();
    &s[..n]
}

pub fn contains_fold(list: &[String], want: &str) -> bool {
    list.iter().any(|g| eq_fold(g, want))
}

/// Reads `col`, `"col"`, `t.col` or `"t"."col"` and nothing else.
pub fn plain_ref(expr: &str) -> Option<ColumnRef> {
    let parts = split_qualified(expr)?;
    // `1 AS un` is a number, not a column called 1.
    if expr.trim().as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    match parts.len() {
        1 => Some(ColumnRef::new("", parts[0].clone())),
        // More than two parts is schema.table.column; the qualifier that
        // matters is the one next to the column.
        n => Some(ColumnRef::new(parts[n - 2].clone(), parts[n - 1].clone())),
    }
}

/// Reads the tables of a FROM clause, stopping where the clause does.
pub(crate) fn read_from(part: &str) -> Vec<FromItem> {
    let mut end = part.len();
    for stop in ["where", "group by", "having", "order by", "limit", "window", "qualify", "union", "fetch"] {
        if let Some(at) = first_top_level(part, stop) {
            end = end.min(at);
        }
    }
    let part = &part[..end];
    // Split on commas and on every flavour of JOIN: the question is only which
    // tables are in play.
    split_joins(part).into_iter().flat_map(|piece| split_top_level(piece, b',')).filter_map(read_from_item).collect()
}

fn read_from_item(one: &str) -> Option<FromItem> {
    let mut s = one.trim();
    if s.is_empty() {
        return None;
    }
    // A subquery written in place. Its body is kept so the caller can read it
    // the way it reads a CTE, and its alias is how the outer query names it.
    if s.starts_with('(') {
        let end = match_paren(s)?;
        let mut item = FromItem { sub: s[1..end].to_string(), ..Default::default() };
        let rest = split_top_level_fields(s[end + 1..].trim());
        if rest.len() >= 2 && rest[0].eq_ignore_ascii_case("as") {
            item.r#ref.alias = unquote_ident(rest[1]);
        } else if !rest.is_empty() && is_bare_ident(rest[0]) {
            item.r#ref.alias = unquote_ident(rest[0]);
        }
        return Some(item);
    }
    // Anything after ON or USING is a join condition, not a table.
    if let Some(at) = first_top_level(s, "on") {
        s = &s[..at];
    }
    if let Some(at) = first_top_level(s, "using") {
        s = &s[..at];
    }
    let fields = split_top_level_fields(s);
    let first = fields.first()?;
    let mut r = FromRef { table: last_segment(first), alias: String::new() };
    if fields.len() >= 3 && fields[1].eq_ignore_ascii_case("as") {
        r.alias = unquote_ident(fields[2]);
    } else if fields.len() >= 2 && is_bare_ident(fields[1]) && !is_keyword(fields[1]) {
        r.alias = unquote_ident(fields[1]);
    }
    if r.table.is_empty() {
        return None;
    }
    Some(FromItem { r#ref: r, sub: String::new() })
}

/// Pulls a WITH block apart into its named bodies, by lowercased name, and what
/// follows.
pub fn split_ctes(sql: &str) -> (BTreeMap<String, String>, &str) {
    let trimmed = sql.trim();
    let mut ctes = BTreeMap::new();
    if !has_word_prefix(trimmed, "with") {
        return (ctes, trimmed);
    }
    let mut rest = trimmed["with".len()..].trim();
    if has_word_prefix(rest, "recursive") {
        rest = rest["recursive".len()..].trim();
    }
    while let Some(at) = first_top_level(rest, "as") {
        let name = unquote_ident(rest[..at].trim());
        let after = rest[at + 2..].trim();
        if !after.starts_with('(') {
            break;
        }
        let Some(end) = match_paren(after) else { break };
        if !name.is_empty() {
            ctes.insert(name.to_ascii_lowercase(), after[1..end].to_string());
        }
        rest = after[end + 1..].trim();
        match rest.strip_prefix(',') {
            Some(r) => rest = r.trim(),
            None => break,
        }
    }
    (ctes, rest)
}

#[cfg(test)]
mod tests;
