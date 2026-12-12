//! Filtering rows on the DSS side.
//!
//! The preview reads the first hundred rows, which on a real table says nothing
//! about the row one is looking for. A filter changes the question: DSS
//! evaluates it on the whole dataset while it streams, and the hundred rows
//! read are the first ones that pass — a statement about the dataset, which is
//! why it is sent to DSS rather than applied to the rows already read.
//!
//! The panel never writes a formula. It sends terms — a column, an operator, a
//! value — and this module turns them into DSS's formula language, decides
//! which operators a column offers, and checks the rows that come back against
//! the same terms: a DSS that ignored the parameter would otherwise hand back
//! unfiltered rows under a filtered heading.

use crate::i18n::tr;
use std::collections::HashMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::Column;
use super::data::numeric_type;
use super::sampleprofile::at;

/// One condition on one column.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilterTerm {
    #[serde(default)]
    pub column: String,
    #[serde(default)]
    pub op: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// The set an "in" term looks for: the keys a comparison of two instances
    /// asks the other side about.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "super::nullable")]
    pub values: Vec<String>,
}

/// An operator as the panel offers it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FilterOp {
    pub op: &'static str,
    /// In English and in French.
    #[serde(serialize_with = "crate::i18n::said")]
    pub label: [&'static str; 2],
    /// The operators that take no value: « is empty ».
    #[serde(rename = "noValue", skip_serializing_if = "is_false")]
    pub no_value: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

const fn op(op: &'static str, label: [&'static str; 2], no_value: bool) -> FilterOp {
    FilterOp { op, label, no_value }
}

impl FilterOp {
    pub fn label(&self) -> &'static str {
        tr(self.label[0], self.label[1])
    }
}

const TEXT_OPS: &[FilterOp] = &[
    op("eq", ["=", "="], false),
    op("ne", ["≠", "≠"], false),
    op("contains", ["contains", "contient"], false),
    op("starts", ["starts with", "commence par"], false),
    op("empty", ["is empty", "est vide"], true),
    op("nonempty", ["is not empty", "n'est pas vide"], true),
];

const NUM_OPS: &[FilterOp] = &[
    op("eq", ["=", "="], false),
    op("ne", ["≠", "≠"], false),
    op("gt", [">", ">"], false),
    op("ge", ["≥", "≥"], false),
    op("lt", ["<", "<"], false),
    op("le", ["≤", "≤"], false),
    op("empty", ["is empty", "est vide"], true),
    op("nonempty", ["is not empty", "n'est pas vide"], true),
];

/// What each kind of column can be filtered with. A number is compared as a
/// number — "9" < "10" — and a text column offers no ordering, since DSS's
/// formulas do not order strings.
pub fn filter_operators() -> std::collections::BTreeMap<&'static str, &'static [FilterOp]> {
    [("text", TEXT_OPS), ("num", NUM_OPS)].into_iter().collect()
}

pub(crate) fn op_of(op: &str, numeric: bool) -> Option<&'static FilterOp> {
    (if numeric { NUM_OPS } else { TEXT_OPS }).iter().find(|o| o.op == op)
}

/// strconv.FormatFloat(n, 'f', -1, 64): the shortest digits that read back, no
/// exponent.
pub(crate) fn format_number(n: f64) -> String {
    format!("{n}")
}

/// Terms as one DSS formula, every term required. It refuses rather than sends
/// something other than what was asked: an unknown column, an operator the
/// column's type does not offer, a number that is not one.
pub fn filter_formula(terms: &[FilterTerm], schema: &[Column]) -> Result<String> {
    let numeric: HashMap<&str, bool> = schema.iter().map(|c| (c.name.as_str(), numeric_type(&c.r#type))).collect();
    let mut parts = Vec::with_capacity(terms.len());
    for t in terms {
        if t.op == "search" {
            // Every text column, any of them: the search box of a table. Numbers
            // are left out — the database side cannot lower-case them the same
            // way everywhere, and both sides must find the same rows.
            let needle = quote_formula(&t.value.to_lowercase());
            let ors: Vec<String> = schema
                .iter()
                .filter(|c| c.r#type.eq_ignore_ascii_case("string"))
                .map(|c| format!("contains(toLowercase(strval({})), {})", quote_formula(&c.name), needle))
                .collect();
            if ors.is_empty() {
                bail!("{}", tr("no text column to search in", "aucune colonne texte où chercher"));
            }
            if t.value.trim().is_empty() {
                bail!("{}", tr("nothing to search for", "rien à chercher"));
            }
            parts.push(format!("({})", ors.join(" || ")));
            continue;
        }
        let Some(&is_num) = numeric.get(t.column.as_str()) else {
            bail!("{}", tr(format!("column {} is not in the dataset's schema", t.column), format!("la colonne {} n'est pas dans le schéma du dataset", t.column)));
        };
        let col = quote_formula(&t.column);
        if t.op == "in" {
            if t.values.is_empty() {
                bail!("{}", tr(format!("no value to search for in {}", t.column), format!("aucune valeur à chercher dans {}", t.column)));
            }
            let mut ors = Vec::with_capacity(t.values.len());
            for v in &t.values {
                if is_num {
                    let n = parse_number(v)
                        .map_err(|_| anyhow::anyhow!("{}", tr(format!("{} is numeric: « {v} » is not a number", t.column), format!("{} est numérique : « {v} » n'est pas un nombre", t.column))))?;
                    ors.push(format!("numval({}) == {}", col, format_number(n)));
                } else {
                    ors.push(format!("strval({}) == {}", col, quote_formula(v)));
                }
            }
            parts.push(format!("({})", ors.join(" || ")));
            continue;
        }
        let Some(o) = op_of(&t.op, is_num) else {
            bail!("{}", tr(format!("operator {:?} does not apply to column {}", t.op, t.column), format!("l'opérateur {:?} ne s'applique pas à la colonne {}", t.op, t.column)));
        };
        if o.no_value {
            let f = if t.op == "nonempty" { "isNonBlank" } else { "isBlank" };
            parts.push(format!("{f}(strval({col}))"));
            continue;
        }
        if is_num {
            let n = parse_number(&t.value)
                .map_err(|_| anyhow::anyhow!("{}", tr(format!("{} is numeric: « {} » is not a number", t.column, t.value), format!("{} est numérique : « {} » n'est pas un nombre", t.column, t.value))))?;
            parts.push(format!("numval({}) {} {}", col, num_symbol(&t.op), format_number(n)));
            continue;
        }
        let v = quote_formula(&t.value);
        match t.op.as_str() {
            "eq" => parts.push(format!("strval({col}) == {v}")),
            "ne" => parts.push(format!("strval({col}) != {v}")),
            // Case-insensitive, as a search box is: someone typing « paris » is
            // looking for PARIS OPERA too.
            "contains" => {
                parts.push(format!("contains(toLowercase(strval({col})), {})", quote_formula(&t.value.to_lowercase())))
            }
            "starts" => parts.push(format!("startsWith(strval({col}), {v})")),
            _ => {}
        }
    }
    Ok(parts.join(" && "))
}

fn num_symbol(op: &str) -> &'static str {
    match op {
        "eq" => "==",
        "ne" => "!=",
        "gt" => ">",
        "ge" => ">=",
        "lt" => "<",
        "le" => "<=",
        _ => "",
    }
}

/// A string literal of DSS's formula language, which escapes with a backslash.
pub fn quote_formula(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A number as someone types it: a comma is a decimal point in French, and
/// spaces group thousands.
pub fn parse_number(s: &str) -> Result<f64> {
    let mut s: String = s.trim().chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}')).collect();
    if s.matches(',').count() == 1 && !s.contains('.') {
        s = s.replacen(',', ".", 1);
    }
    match parse_float(&s) {
        Some(n) if n.is_finite() => Ok(n),
        _ => bail!("not a number: {s:?}"),
    }
}

/// strconv.ParseFloat's grammar for what people type: Rust's parse plus the
/// leading '+' and the infinities Go also reads, which `parse_number` then
/// refuses.
pub(crate) fn parse_float(s: &str) -> Option<f64> {
    s.parse::<f64>().ok()
}

impl FilterTerm {
    /// Whether a value, as the export writes it, passes the term. It is the
    /// check run on what DSS sent back, so where the formula language's
    /// behaviour is not certain it leans towards accepting: a false alarm that
    /// DSS ignored the filter would be believed.
    pub fn matches(&self, v: &str, numeric: bool) -> bool {
        let blank = v.trim().is_empty();
        match self.op.as_str() {
            "in" => return self.values.iter().any(|w| v == w || (numeric && same_number(v, w))),
            "empty" => return blank,
            "nonempty" => return !v.is_empty(),
            _ => {}
        }
        if numeric {
            let Ok(want) = parse_number(&self.value) else { return true };
            let Some(got) = parse_float(v.trim()) else {
                // An empty or unreadable cell: != may well pass it, the
                // comparisons may not, and neither is worth an alarm.
                return self.op == "ne" || blank;
            };
            return match self.op.as_str() {
                "eq" => got == want,
                "ne" => got != want,
                "gt" => got > want,
                "ge" => got >= want,
                "lt" => got < want,
                "le" => got <= want,
                _ => true,
            };
        }
        match self.op.as_str() {
            "eq" => v == self.value,
            "ne" => v != self.value,
            "contains" => v.to_lowercase().contains(&self.value.to_lowercase()),
            "starts" => v.starts_with(&self.value),
            _ => true,
        }
    }
}

/// Two cells hold the same number however they are written: 1721.7 and 1721.70.
fn same_number(a: &str, b: &str) -> bool {
    matches!((parse_float(a.trim()), parse_float(b.trim())), (Some(x), Some(y)) if x == y)
}

/// The rows that do not pass every term. Anything above zero means DSS did not
/// apply the filter it was sent.
pub fn unfiltered(header: &[String], schema: &[Column], rows: &[Vec<String>], terms: &[FilterTerm]) -> usize {
    let pos: HashMap<&str, usize> = header.iter().enumerate().map(|(i, h)| (h.as_str(), i)).collect();
    let numeric: HashMap<&str, bool> = schema.iter().map(|c| (c.name.as_str(), numeric_type(&c.r#type))).collect();
    let mut bad = 0;
    for row in rows {
        for t in terms {
            if t.op == "search" {
                let needle = t.value.to_lowercase();
                let found = schema.iter().any(|c| {
                    c.r#type.eq_ignore_ascii_case("string")
                        && pos.get(c.name.as_str()).is_some_and(|&i| at(row, i).to_lowercase().contains(&needle))
                });
                if !found {
                    bad += 1;
                    break;
                }
                continue;
            }
            let Some(&i) = pos.get(t.column.as_str()) else { continue };
            if !t.matches(at(row, i), numeric.get(t.column.as_str()).copied().unwrap_or(false)) {
                bad += 1;
                break;
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests;
