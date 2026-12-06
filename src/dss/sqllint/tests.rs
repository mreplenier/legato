//! sqllint_test.go, ported (its benchmark aside).

use std::collections::BTreeMap;

use super::*;
use crate::dss::scope::byte_offset;

fn lint(sql: &str, ctx: LintContext) -> Vec<LintNote> {
    lint_sql(sql, ctx, &[], &LintOptions::default())
}

/// `rulesOf`: what a lint found, as rule → the text of each range it points
/// at (the ranges are in UTF-16 units).
fn rules(sql: &str, ctx: LintContext) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for n in lint(sql, ctx) {
        out.entry(n.rule).or_default().push(sql[byte_offset(sql, n.from)..byte_offset(sql, n.to)].to_string());
    }
    out
}

fn want(got: &BTreeMap<String, Vec<String>>, rule: &str, texts: &[&str]) {
    assert_eq!(got.get(rule).map_or(vec![], |v| v.iter().map(String::as_str).collect::<Vec<_>>()), texts, "{rule} ({got:?})");
}

#[test]
fn lint_sql_points_at_the_words() {
    let sql = "WITH b AS (SELECT * FROM t)\nSELECT *\nFROM b\nLEFT JOIN c\nWHERE x NOT IN (SELECT y FROM d)\nORDER BY x";
    let got = rules(sql, LintContext::Recipe);
    want(&got, "select-star", &["*"]);
    want(&got, "join-without-on", &["LEFT JOIN"]);
    want(&got, "not-in-null", &["NOT IN"]);
    want(&got, "order-in-output", &["ORDER BY"]);
    for n in lint(sql, LintContext::Recipe) {
        let line = match n.rule.as_str() {
            "select-star" => 2,
            "join-without-on" => 4,
            "not-in-null" => 5,
            "order-in-output" => 6,
            _ => 0,
        };
        assert_eq!(n.line, line, "{}", n.rule);
    }
    let clean = lint("SELECT a FROM t JOIN u ON t.k = u.k\n", LintContext::Recipe);
    assert!(clean.is_empty(), "remarks on a clean query: {clean:?}");
}

/// What is in a string, a comment or a variable is not SQL, and the ON of a
/// subquery is not the ON of the join beside it.
#[test]
fn lint_sql_reads_tokens_not_text() {
    for sql in [
        "SELECT 'a JOIN b' AS s, \"JOIN\" FROM t -- JOIN x\n",
        "SELECT a FROM t /* JOIN u */ WHERE a NOT IN (1, 2)",
        "// SELECT * FROM x JOIN y\nSELECT a FROM t",
        "SELECT $$ select * from a join b $$ AS body FROM t",
        "SELECT a FROM t CROSS JOIN u",
        "SELECT a FROM t NATURAL JOIN u",
        "SELECT a FROM t, LATERAL FLATTEN(input => t.v) f",
        "SELECT a FROM t JOIN LATERAL FLATTEN(input => t.v) f",
        "SELECT a FROM t JOIN u USING (k)",
        "SELECT a FROM t, u WHERE t.k = u.k",
        "SELECT a FROM t ASOF JOIN u MATCH_CONDITION (t.ts >= u.ts)",
        "SELECT a FROM t UNION ALL SELECT a FROM u",
        "SELECT a FROM t UNION DISTINCT SELECT a FROM u",
        "SELECT a FROM t WHERE a IS DISTINCT FROM b AND c IS NULL",
        "SELECT EXTRACT(year FROM d), TRIM(BOTH ' ' FROM e) FROM t",
        "UPDATE t SET a = NULL WHERE k = 1",
        "SELECT a FROM t WHERE a = ${x} -- = NULL\n",
    ] {
        let notes = lint(sql, LintContext::Recipe);
        assert!(notes.is_empty(), "{sql:?}: {notes:?}");
    }
    // A condition inside a subquery does not give the join one; the ON that
    // follows does.
    want(&rules("SELECT a FROM t JOIN (SELECT k FROM u JOIN v ON u.k = v.k) w", LintContext::Recipe), "join-without-on", &["JOIN"]);
    let got = rules("SELECT a FROM t JOIN (SELECT k FROM u JOIN v ON u.k = v.k) w ON w.k = t.k", LintContext::Recipe);
    assert!(got.is_empty(), "the join has its ON: {got:?}");
    // Nested joins pair last in, first out.
    let got = rules("SELECT a FROM t JOIN u JOIN v ON v.k = u.k ON u.k = t.k", LintContext::Recipe);
    assert!(got.is_empty(), "nested joins: {got:?}");
}

#[test]
fn lint_sql_new_rules() {
    want(&rules("SELECT a FROM t WHERE b = NULL OR NULL <> c", LintContext::Console), "null-comparison", &["= NULL", "NULL <>"]);
    want(&rules("DELETE FROM t", LintContext::Console), "write-without-where", &["DELETE"]);
    want(&rules("UPDATE t SET a = 1", LintContext::Console), "write-without-where", &["UPDATE"]);
    let got = rules("DELETE FROM t WHERE k IN (SELECT k FROM u WHERE z)", LintContext::Console);
    assert!(got.is_empty(), "a DELETE with a WHERE: {got:?}");
    // The WHERE of a subquery is not the statement's.
    want(&rules("DELETE FROM t USING (SELECT k FROM u WHERE z) x", LintContext::Console), "write-without-where", &["DELETE"]);
    want(&rules("SELECT a FROM t, u", LintContext::Console), "comma-join", &[","]);
    want(&rules("SELECT a FROM t LIMIT 5", LintContext::Recipe), "limit-without-order", &["LIMIT"]);
    want(&rules("SELECT DISTINCT a FROM t JOIN u ON u.k = t.k", LintContext::Recipe), "distinct-join", &["DISTINCT"]);
    want(&rules("SELECT a FROM t UNION SELECT a FROM u", LintContext::Recipe), "union-distinct", &["UNION"]);
}

/// A console query is read once on screen: what warns about an output table
/// does not apply.
#[test]
fn lint_sql_context() {
    let sql = "SELECT * FROM t ORDER BY a LIMIT 10  \n";
    let got = rules(sql, LintContext::Console);
    assert!(got.is_empty(), "console: {got:?}");
    let got = rules(sql, LintContext::Recipe);
    want(&got, "select-star", &["*"]);
    want(&got, "whitespace", &["  "]);
}

/// Every statement of a script is read for itself.
#[test]
fn lint_sql_statements() {
    let sql = "SELECT a FROM t ORDER BY a LIMIT 3;\nSELECT * FROM u ORDER BY b;\nSELECT c FROM v";
    let lines: Vec<usize> = lint(sql, LintContext::Recipe).into_iter().filter(|n| n.rule == "select-star" || n.rule == "order-in-output").map(|n| n.line).collect();
    assert_eq!(lines, [2, 2]);
}

/// The page indexes its strings in UTF-16 units: an accent before the words,
/// a character outside the BMP, and the range still lands on them.
#[test]
fn lint_sql_offsets_are_utf16() {
    let sql = "-- année 😀\nSELECT a FROM t JOIN u";
    let join = lint(sql, LintContext::Recipe).into_iter().find(|n| n.rule == "join-without-on").expect("a join without ON");
    let from = sql[..sql.find("JOIN").unwrap()].encode_utf16().count();
    assert_eq!((join.from, join.to, join.line), (from, from + 4, 2));
}

/// An accent in a name keeps the name whole: "éon" holds no ON.
#[test]
fn lint_sql_words_keep_their_accents() {
    let got = rules("SELECT a FROM t JOIN u éon", LintContext::Recipe);
    assert_eq!(got.get("join-without-on").map_or(0, Vec::len), 1, "{got:?}");
}
