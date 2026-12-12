//! Where a recipe's code defines one of its output columns.
//!
//! The trail says a column came out of `SUM(montant)`; this says *where* in the
//! recipe that is, so that the editor can open the code on it, show the
//! expression as written, and underline the columns it reads. It reads the text
//! the way the linter and the completion do — on the masked copy, where every
//! offset is the original's — and not the way the trail does, on strings cut out
//! of strings, which have forgotten where they came from.

use serde::Serialize;

use super::scope::{Branch, CteDef, Resolver, Span, byte_offset, mask_sql, sp};
use super::sqlcols::{ColumnRef, read_from, read_item, split_alias};
use super::sqlexpr::scan_expression;
use super::sqllint::LintText;
use super::sqltext::{eq_fold, has_word_prefix, split_top_level, unquote_ident};

fn is_false(b: &bool) -> bool {
    !*b
}

/// One output column's definition in a recipe's code. Offsets are UTF-16 units
/// of the code, as the goldens recorded from Go have them; the editor turns
/// them into its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColumnSite {
    pub from: usize,
    pub to: usize,
    pub line: usize,
    /// The select item as written, from the first character of the expression
    /// to the last of its alias. Cut at `MAX_SITE_TEXT`.
    pub text: String,
    #[serde(skip_serializing_if = "is_false")]
    pub truncated: bool,
    /// The columns the expression reads, where they are written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<SiteSpan>,
    /// The column is not written by name: a `*` of the output list carries it,
    /// and the site is that star.
    #[serde(skip_serializing_if = "is_false")]
    pub star: bool,
}

/// A stretch of the code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct SiteSpan {
    pub from: usize,
    pub to: usize,
}

/// Keeps a column that is a hundred-line CASE from becoming the whole recipe in
/// a hover card.
const MAX_SITE_TEXT: usize = 1500;

/// How far a plain rename is followed into the CTEs and subqueries it reads.
const MAX_SITE_DEPTH: usize = 5;

#[derive(Clone, Debug, Default)]
struct SiteItem {
    sp: Span,
    name: String,
    star: bool,
    derived: bool,
    r#ref: ColumnRef,
}

struct SiteReader<'a> {
    r: Resolver<'a>,
    text: LintText<'a>,
    sql: &'a str,
}

/// Runs `f` over a reader of `sql`: the reader borrows the masked copies, which
/// live for the call.
fn with_reader<T>(sql: &str, f: impl FnOnce(&SiteReader) -> T) -> T {
    let (clean, mask) = mask_sql(sql);
    let x = SiteReader {
        r: Resolver { clean: &clean, mask: &mask, inputs: &[], caret: None },
        text: LintText::new(sql),
        sql,
    };
    f(&x)
}

/// Where the code writes one of the query's output columns.
///
/// Where the final SELECT only recopies a column a CTE or a subquery computed
/// (`SELECT total AS ca FROM base`), the site is the CTE's item: that is where
/// the expression the trail shows is written. `None` when the code does not name
/// the column and no `*` carries it — the cases the trail reports as lost.
pub fn locate_column(sql: &str, column: &str) -> Option<ColumnSite> {
    with_reader(sql, |x| {
        let (q, names) = x.final_query()?;
        if let Some(it) = x.locate(q, names.as_deref(), column, 0, &[]) {
            return Some(x.site(&it));
        }
        // Not by name: a star carries it.
        for b in &x.r.shape_of(q).branches {
            if let Some(it) = x.items(b).into_iter().find(|it| it.star) {
                let mut s = x.site(&it);
                s.star = true;
                return Some(s);
            }
        }
        None
    })
}

/// The output column the caret is in, and where it is written.
///
/// In the final SELECT that is the item itself. In a CTE or a subquery — where
/// most of a recipe's work is written — it is the output column that item ends
/// up in. The caret in an item no output column comes from answers nothing: a
/// guess here would follow the wrong column.
pub fn column_at(sql: &str, caret: usize) -> (String, Option<ColumnSite>) {
    with_reader(sql, |x| x.column_at(caret)).unwrap_or_default()
}

impl SiteReader<'_> {
    fn column_at(&self, caret: usize) -> Option<(String, Option<ColumnSite>)> {
        let (q, names) = self.final_query()?;
        let pos = byte_offset(self.sql, caret) as i64;
        let sh = self.r.shape_of(q);
        let b = sh.branch_at(pos as usize);
        for (idx, it) in self.items(&b).into_iter().enumerate() {
            if pos < it.sp.s || pos > it.sp.e || it.star {
                continue;
            }
            let mut name = it.name.clone();
            if let Some(n) = names.as_ref().and_then(|n| n.get(idx)) {
                if b.span.s == sh.branches[0].span.s {
                    name = n.clone();
                }
            }
            if name.is_empty() {
                return None;
            }
            return Some((name, Some(self.site(&it))));
        }

        // Inside a query within the query: the item under the caret, and the
        // output column it ends up in.
        let p = pos as usize;
        let blocks = self.r.blocks_at(self.r.statement_at(p), p);
        if blocks.len() < 2 {
            return None;
        }
        let inner = *blocks.last().unwrap();
        let ish = self.r.shape_of(inner);
        let here = self.items(&ish.branch_at(p)).into_iter().find(|it| pos >= it.sp.s && pos <= it.sp.e)?;
        if here.star {
            return None;
        }
        for (idx, out) in self.items(&sh.branches[0]).into_iter().enumerate() {
            if out.star {
                if !here.name.is_empty() && self.star_reaches(q, inner, 0, &[]) {
                    return Some((here.name.clone(), Some(self.site(&here))));
                }
                continue;
            }
            let name = names.as_ref().and_then(|n| n.get(idx)).cloned().unwrap_or(out.name.clone());
            if name.is_empty() {
                continue;
            }
            if let Some(got) = self.locate(q, names.as_deref(), &name, 0, &[]) {
                if got.sp == here.sp {
                    return Some((name, Some(self.site(&here))));
                }
            }
        }
        None
    }

    /// A `*` of the query passes through the one in target: the query selects
    /// `*` from a CTE or subquery that is target, or that selects `*` from it.
    fn star_reaches(&self, q: Span, target: Span, depth: usize, env: &[CteDef]) -> bool {
        if q == target {
            return true;
        }
        if depth >= MAX_SITE_DEPTH {
            return false;
        }
        let sh = self.r.shape_of(q);
        let env: Vec<CteDef> = env.iter().chain(&sh.ctes).cloned().collect();
        for b in &sh.branches {
            for it in self.items(b) {
                if !it.star {
                    continue;
                }
                let read = read_item(&self.r.clean[it.sp.su()..it.sp.eu()]);
                if let Some(body) = self.source(b, &ColumnRef::new(read.star_qualifier, ""), &env) {
                    if self.star_reaches(body, target, depth + 1, &env) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Where the recipe writes its output: the last statement that reads as a
    /// query, or the SELECT an INSERT feeds from, with the names the INSERT gives
    /// its columns.
    fn final_query(&self) -> Option<(Span, Option<Vec<String>>)> {
        for st in self.r.statements().into_iter().rev() {
            if self.r.starts_query(st) {
                return Some((st, None));
            }
            if !has_word_prefix(&self.r.mask[st.su()..st.eu()], "insert") {
                continue;
            }
            let toks = self.r.tokens(st);
            let mut names: Option<Vec<String>> = None;
            for k in 2..toks.len() {
                if toks[k].kind == b'(' && toks[k].closed && names.is_none() {
                    let inn = self.r.inner(&toks[k]);
                    names = Some(
                        split_top_level(&self.r.clean[inn.su()..inn.eu()], b',')
                            .into_iter()
                            .map(|c| unquote_ident(c.trim()))
                            .collect(),
                    );
                    let rest = sp(toks[k].e, st.eu());
                    if self.r.starts_query(rest) {
                        return Some((rest, names));
                    }
                } else if self.r.is(&toks[k], "select") || self.r.is(&toks[k], "with") {
                    return Some((sp(toks[k].s, st.eu()), names));
                }
            }
        }
        None
    }

    /// A branch's select list cut into its entries, each with the name the query
    /// gives it.
    fn items(&self, b: &Branch) -> Vec<SiteItem> {
        if !b.has_select || b.items.e <= b.items.s {
            return Vec::new();
        }
        let m = self.r.mask.as_bytes();
        let mut out = Vec::new();
        let mut at = b.items.su();
        for piece in split_top_level(&self.r.mask[b.items.su()..b.items.eu()], b',') {
            let (mut s, mut e) = (at, at + piece.len());
            at = e + 1;
            while s < e && b" \t\r\n".contains(&m[s]) {
                s += 1;
            }
            while e > s && b" \t\r\n".contains(&m[e - 1]) {
                e -= 1;
            }
            if s == e {
                continue;
            }
            let read = read_item(&self.r.clean[s..e]);
            let mut it = SiteItem {
                sp: sp(s, e),
                name: read.origin.name.clone(),
                star: read.star,
                derived: read.origin.derived,
                ..Default::default()
            };
            if read.origin.sources.len() == 1 && !read.origin.derived {
                it.r#ref = read.origin.sources[0].clone();
            }
            out.push(it);
        }
        out
    }

    /// The item that names the column in a query, following a plain rename into
    /// the CTE or subquery it reads from.
    fn locate(&self, q: Span, names: Option<&[String]>, column: &str, depth: usize, env: &[CteDef]) -> Option<SiteItem> {
        let sh = self.r.shape_of(q);
        let env: Vec<CteDef> = env.iter().chain(&sh.ctes).cloned().collect();
        for b in &sh.branches {
            for (idx, it) in self.items(b).into_iter().enumerate() {
                let name = names.and_then(|n| n.get(idx)).unwrap_or(&it.name);
                if it.star || name.is_empty() || !eq_fold(name, column) {
                    continue;
                }
                if it.derived || it.r#ref.column.is_empty() || depth >= MAX_SITE_DEPTH {
                    return Some(it);
                }
                if let Some(body) = self.source(b, &it.r#ref, &env) {
                    if let Some(inner) = self.locate(body, None, &it.r#ref.column, depth + 1, &env) {
                        return Some(inner);
                    }
                }
                return Some(it);
            }
        }
        None
    }

    /// The CTE or subquery a plain reference reads from, when the FROM makes
    /// that certain: the qualifier names it, or it is the only thing read.
    fn source(&self, b: &Branch, r: &ColumnRef, env: &[CteDef]) -> Option<Span> {
        if b.from.s < 0 {
            return None;
        }
        let from = &self.r.clean[b.from.su()..b.from.eu()];
        let items = read_from(from);
        let pick = items
            .iter()
            .find(|f| !r.qualifier.is_empty() && (eq_fold(&f.r#ref.alias, &r.qualifier) || eq_fold(&f.r#ref.table, &r.qualifier)))
            .or_else(|| (r.qualifier.is_empty() && items.len() == 1).then(|| &items[0]))?;
        if !pick.sub.is_empty() {
            let at = from.find(&pick.sub)?;
            return Some(sp(b.from.su() + at, b.from.su() + at + pick.sub.len()));
        }
        // The nearest declaration of the name wins, as it does in SQL.
        env.iter().rev().find(|d| eq_fold(&d.name, &pick.r#ref.table)).map(|d| d.body)
    }

    /// An item as the editor wants it.
    fn site(&self, it: &SiteItem) -> ColumnSite {
        let (s, e) = (it.sp.su(), it.sp.eu());
        let text = &self.sql[s..e];
        let mut out = ColumnSite {
            from: self.text.off(s),
            to: self.text.off(e),
            line: self.text.line(s),
            text: text.to_string(),
            ..Default::default()
        };
        if text.len() > MAX_SITE_TEXT {
            out.text = super::sqltext::cut_bytes(text, MAX_SITE_TEXT).to_string();
            out.truncated = true;
        }
        if it.star {
            return out;
        }
        // The expression without its alias, read on the copy where comments are
        // blank: a word in a comment is not a column.
        let (expr, _) = split_alias(&self.r.clean[s..e]);
        out.refs = scan_expression(expr)
            .refs
            .iter()
            .map(|r| SiteSpan { from: self.text.off(s + r.at), to: self.text.off(s + r.to) })
            .collect();
        out
    }
}

#[cfg(test)]
mod tests;
