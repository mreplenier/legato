//! What an expression of a SELECT list reads, and what kind of computation it
//! is.
//!
//! A column is often not a column but a function of several: a ratio of two
//! sums, a CASE over three flags, a date cut to the month. The trail follows
//! every column such an expression reads, and for that the one thing that has to
//! be right is which words *are* columns. A column list that includes `varchar`
//! after `::`, or `month` in `DATE_TRUNC(month, d)`, sends the trail looking for
//! a column that does not exist.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::sqlcols::{ColumnRef, plain_ref};
use super::sqltext::*;

/// A column an expression reads, with where it was written (byte offsets in the
/// expression).
#[derive(Clone, Debug)]
pub struct ExprRef {
    pub r#ref: ColumnRef,
    pub at: usize,
    pub to: usize,
}

/// What one expression says about itself.
#[derive(Clone, Debug, Default)]
pub struct ExprScan {
    pub refs: Vec<ExprRef>,
    /// The bracketed queries inside it — `(SELECT MAX(x) FROM t)` — as the text
    /// they hold and where it starts. Their words are not this expression's
    /// columns; they belong to a query of their own.
    pub subs: Vec<ExprSub>,
    pub over: bool,
    pub cased: bool,
    pub calls: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ExprSub {
    pub text: String,
    pub at: usize,
}

/// Functions that take a part of a date as their first argument, written bare:
/// `DATE_TRUNC(month, d)`, `DATEDIFF(day, a, b)`, `EXTRACT(YEAR FROM d)`.
pub static DATE_FUNCTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "date_trunc datediff dateadd timestampadd timestampdiff timestamp_add timestamp_diff date_part \
         datepart extract last_day timediff timeadd time_slice trunc date_add date_sub datetime_trunc timestamp_trunc",
    )
});

pub static DATE_PARTS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "year years quarter quarters month months week weeks day days hour hours minute minutes second seconds \
         millisecond milliseconds microsecond microseconds nanosecond nanoseconds dayofweek dayofyear dayofmonth \
         weekofyear yearofweek yearofweekiso weekiso dow doy epoch epoch_second epoch_millisecond yy yyyy qq mm \
         dd hh mi ss ms ns mon dy wk",
    )
});

/// Functions that collapse several rows into one value. A column that is
/// "aggregated" is a different fact from one that is "computed": it no longer has
/// the grain of the table it was read from.
pub static AGGREGATE_FUNCTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "sum count avg min max median listagg array_agg object_agg any_value stddev stddev_pop stddev_samp \
         variance var_pop var_samp corr covar_pop covar_samp mode approx_count_distinct approx_percentile \
         percentile_cont percentile_disc bool_and bool_or boolor_agg booland_agg bitand_agg bitor_agg string_agg \
         group_concat count_if hll hll_estimate arrayagg first_value_agg max_by min_by",
    )
});

fn trim_ws_start(s: &str) -> &str {
    s.trim_start_matches([' ', '\t', '\n', '\r'])
}

fn trim_ws_end(s: &str) -> &str {
    s.trim_end_matches([' ', '\t', '\n', '\r'])
}

/// Reads the columns out of an expression.
///
/// A name is not a column when it is: a keyword or a number; a function
/// (followed by an opening bracket); the word after AS or OVER (an alias, a
/// type, a window); the type after `::`; a path into a variant after a single
/// `:`; the date part that opens a date function; a variable, `${VAR}` or
/// `$name`; or anything inside a bracketed query, which is returned in subs.
pub fn scan_expression(s: &str) -> ExprScan {
    let b = s.as_bytes();
    let mut out = ExprScan::default();
    let mut previous = String::new();
    // Where the opening bracket of the last function call ended: a date part is
    // only a date part when it is the first thing inside one.
    let mut call_name = String::new();
    let mut call_inner: Option<usize> = None;

    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\'' {
            i += 1;
            while i < b.len() {
                if b[i] == b'\'' {
                    if i + 1 < b.len() && b[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if c == b'$' {
            // `${VAR}` is text DSS writes in before the query runs, and `$name`
            // a Snowflake session variable: neither is a column. The dot after
            // a `${…}` goes with it, so `${DB}.${SCHEMA}.F(x)` reads as a call.
            i += 1;
            if i < b.len() && b[i] == b'{' {
                if let Some(end) = b[i..].iter().position(|&x| x == b'}') {
                    i += end + 1;
                }
                while i < b.len() && b[i] == b'.' {
                    i += 1;
                }
            } else {
                while i < b.len() && is_ident_byte(b[i]) {
                    i += 1;
                }
            }
            previous.clear();
        } else if c == b'(' {
            if let Some(sub) = subquery_at(s, i) {
                out.subs.push(ExprSub { text: s[i + 1..i + sub.len() - 1].to_string(), at: i + 1 });
                i += sub.len();
                previous.clear();
                continue;
            }
            i += 1;
        } else if c == b'"' || (is_ident_byte(c) && !c.is_ascii_digit()) {
            let start = i;
            let parts = split_qualified_prefix(&s[i..]);
            if parts.length == 0 {
                i += 1;
                continue;
            }
            i += parts.length;
            let names = parts.parts;
            let last = names.last().unwrap().clone();
            let lower = last.to_ascii_lowercase();

            // A name followed by ( is a call, and its own name is not a column.
            let rest = trim_ws_start(&s[i..]);
            if rest.starts_with('(') {
                let is_type = previous == "as" || trim_ws_end(&s[..start]).ends_with("::");
                previous = lower.clone();
                // `OVER (…)` reads like a call and is the mark of a window.
                if lower == "over" {
                    out.over = true;
                    continue;
                }
                if !is_type {
                    out.calls.push(lower.clone());
                    call_name = lower;
                    call_inner = Some(i + (s.len() - i - rest.len()) + 1);
                }
                continue;
            }
            let after = std::mem::replace(&mut previous, lower.clone());
            match lower.as_str() {
                "over" => out.over = true,
                "case" => out.cased = true,
                _ => {}
            }
            if is_keyword(&last) || after == "as" || after == "over" {
                continue;
            }
            let before = trim_ws_end(&s[..start]);
            if before.ends_with("::") || before.ends_with(':') {
                // A type, or a path into a variant.
                continue;
            }
            if names.len() == 1 {
                if let Some(ci) = call_inner {
                    if DATE_FUNCTIONS.contains(call_name.as_str())
                        && DATE_PARTS.contains(lower.as_str())
                        && ci <= start
                        && s[ci..start].trim().is_empty()
                    {
                        continue;
                    }
                }
            }
            let mut r = ColumnRef { qualifier: String::new(), column: last };
            if names.len() >= 2 {
                r.qualifier = names[names.len() - 2].clone();
            }
            out.refs.push(ExprRef { r#ref: r, at: start, to: i });
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the bracket at i opens a query, and the text from the bracket to the
/// one closing it.
pub fn subquery_at(s: &str, i: usize) -> Option<&str> {
    let inner = trim_ws_start(&s[i + 1..]);
    if !has_word_prefix(inner, "select") && !has_word_prefix(inner, "with") {
        return None;
    }
    let end = match_paren(&s[i..])?;
    Some(&s[i..i + end + 1])
}

static CAST_TAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*(\s*\(\s*[0-9]+(\s*,\s*[0-9]+)?\s*\))?$").unwrap());

/// What sort of computation an expression is, in the order a reader would care
/// about: a window function, an aggregate, a condition, a conversion, a
/// function, and failing all of those, plain arithmetic or concatenation. Only
/// the first that applies is given — a SUM inside a CASE is one computation in
/// two words, and the most telling is the grain it changes.
pub fn expr_kind(expr: &str, scan: &ExprScan) -> &'static str {
    let e = expr.trim();
    if scan.over {
        return "window";
    }
    if scan.calls.iter().any(|c| AGGREGATE_FUNCTIONS.contains(c.as_str())) {
        return "agg";
    }
    if scan.cased {
        return "case";
    }
    if is_cast(e) {
        return "cast";
    }
    if !scan.calls.is_empty() {
        return "func";
    }
    "expr"
}

/// The expression only changes the type of one column.
pub fn is_cast(e: &str) -> bool {
    let lower = e.to_ascii_lowercase();
    for f in ["cast", "try_cast"] {
        if lower.starts_with(&format!("{f}(")) {
            if let Some(end) = match_paren(&e[f.len()..]) {
                if f.len() + end == e.len() - 1 {
                    return scan_expression(e).refs.len() == 1;
                }
            }
        }
    }
    if let Some(at) = e.find("::").filter(|&a| a > 0) {
        if plain_ref(&e[..at]).is_some() && CAST_TAIL.is_match(e[at + 2..].trim()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests;
