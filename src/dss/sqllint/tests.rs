//! sqllint_test.go, sqllintcols_test.go and sqllintlist_test.go, ported (their
//! benchmarks aside).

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

/// The notes are in UTF-16 units, as the goldens recorded from Go have them:
/// an accent before the words,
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

// sqllintcols_test.go, ported (its benchmark aside): a column the tables read
// do not have.

/// `lintInputs`.
fn lint_inputs() -> Vec<InputSchema> {
    let cols = |names: &[&str]| names.iter().map(|n| crate::dss::Column::new(*n, "string")).collect();
    vec![
        InputSchema { dataset: "clients".into(), columns: cols(&["ID", "NAME", "CITY", "CREATED_AT"]), ..Default::default() },
        InputSchema { dataset: "orders".into(), columns: cols(&["ID", "CLIENT_ID", "AMOUNT"]), ..Default::default() },
    ]
}

/// `columnsOf`: the words each rule points at, read against `lint_inputs`.
fn unknown_columns(sql: &str) -> Vec<String> {
    lint_sql(sql, LintContext::Recipe, &lint_inputs(), &LintOptions::default())
        .into_iter()
        .filter(|n| n.rule == "unknown-column")
        .map(|n| sql[byte_offset(sql, n.from)..byte_offset(sql, n.to)].to_string())
        .collect()
}

#[test]
fn lint_sql_names_a_column_the_tables_do_not_have() {
    for (sql, want) in [
        ("SELECT nme FROM clients", "nme"),
        ("SELECT c.nme FROM clients c", "nme"),
        ("SELECT name FROM clients WHERE citty = 'x'", "citty"),
        ("SELECT name FROM clients ORDER BY nope", "nope"),
        ("SELECT c.name FROM clients c JOIN orders o ON o.cid = c.id", "cid"),
        ("SELECT name FROM clients GROUP BY name HAVING sum(amount) > 1", "amount"),
        ("WITH b AS (SELECT id, name FROM clients) SELECT city FROM b", "city"),
        ("SELECT * FROM (SELECT id FROM clients) s WHERE s.name = 'x'", "name"),
        ("SELECT id FROM clients WHERE id IN (SELECT client_id FROM orders WHERE amnt > 1)", "amnt"),
        ("SELECT name FROM clients; SELECT zip FROM clients", "zip"),
    ] {
        assert_eq!(unknown_columns(sql), [want], "{sql:?}");
    }
}

#[test]
fn lint_sql_suggests_the_column_it_is_a_slip_of() {
    let notes = lint_sql("SELECT nme FROM clients", LintContext::Recipe, &lint_inputs(), &LintOptions::default());
    assert!(notes.len() == 1 && notes[0].level == "warn" && notes[0].message.contains("« NAME »"), "{notes:?}");
}

/// A word is reported only when it can be nothing else, and a FROM the scope
/// cannot follow is not checked at all.
#[test]
fn lint_sql_leaves_what_it_cannot_read_alone() {
    for sql in [
        "SELECT name, upper(city) AS u FROM clients ORDER BY u",
        "SELECT name total FROM clients ORDER BY total",
        "SELECT c.name FROM clients c JOIN orders o ON o.client_id = c.id WHERE o.amount > 0",
        "SELECT CAST(created_at AS DATE) d, created_at::date e FROM clients",
        "SELECT date_part(year, created_at) y, datediff(day, created_at, current_date) FROM clients",
        "SELECT name FROM clients WHERE created_at > DATEADD(month, -1, CURRENT_TIMESTAMP)",
        "SELECT name FROM unknown_table WHERE nope = 1",
        "SELECT name FROM clients c, LATERAL FLATTEN(input => c.name) f WHERE f.value = 1",
        "SELECT * FROM clients PIVOT (sum(amount) FOR city IN ('a'))",
        "SELECT x.name FROM other x",
        "SELECT name FROM clients WHERE city = ${city} AND ${col} = 1",
        "SELECT name, 'nope' AS s, \"NAME\" FROM clients -- nope",
        "SELECT name:field.sub::string FROM clients",
        "SELECT c.name, o.amount FROM clients c JOIN orders o USING (id)",
        "SELECT id FROM clients WHERE EXISTS (SELECT 1 FROM orders o WHERE o.client_id = clients.id)",
        "SELECT row_number() OVER (PARTITION BY city ORDER BY created_at DESC NULLS LAST) rn FROM clients QUALIFY rn = 1",
        "SELECT * FROM clients c WHERE c.name IN (SELECT name FROM clients)",
        "WITH RECURSIVE r (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r WHERE n < 3) SELECT n FROM r",
        "SELECT name FROM clients LIMIT 10",
    ] {
        assert!(unknown_columns(sql).is_empty(), "{sql:?} : {:?}", unknown_columns(sql));
    }
    // No input, no judgement.
    let n = lint("SELECT nope FROM clients", LintContext::Recipe);
    assert!(n.is_empty(), "sans entrées : {n:?}");
}

// sqllintlist_test.go, ported: the commas of a SELECT list.

#[test]
fn lint_sql_sees_a_forgotten_comma() {
    // A third word, a call after a name, or something after AS name: the alias
    // reading cannot hold.
    for sql in ["SELECT a b c FROM t", "SELECT a, b AS x y FROM t", "SELECT a sum(b) FROM t", "SELECT a, 'x' y z FROM t"] {
        let got = rules(sql, LintContext::Recipe);
        assert_eq!(got.get("missing-comma").map_or(0, Vec::len), 1, "{sql:?} : {got:?}");
        for n in lint(sql, LintContext::Recipe).iter().filter(|n| n.rule == "missing-comma") {
            assert_eq!(n.level, "warn", "{sql:?}");
        }
    }
    // Two names on different lines are an alias to the database and a comma
    // to whoever wrote them: said, but quietly.
    let got = lint("SELECT\n  a\n  b,\n  c\nFROM t", LintContext::Recipe);
    assert!(
        got.len() == 1 && got[0].rule == "missing-comma" && got[0].level == "info" && got[0].line == 2,
        "deux noms sur deux lignes : {got:?}"
    );
}

#[test]
fn lint_sql_leaves_an_alias_alone() {
    for sql in [
        "SELECT a b FROM t",
        "SELECT a AS b, c d FROM t",
        "SELECT t.a x, t.b y FROM t",
        "SELECT count(*) n, sum(x) OVER (PARTITION BY y) total FROM t",
        "SELECT CASE WHEN a THEN 1 ELSE 0 END\n  flag FROM t",
        "SELECT sum(x)\n  total FROM t",
        "SELECT x::varchar(10) v, y::date d FROM t",
        "SELECT DATE '2020-01-01' d, INTERVAL '1 day' i FROM t",
        "SELECT a * b c FROM t",
        "SELECT t.* FROM t",
        "SELECT a, b AS \"my col\" FROM t",
        "SELECT a, -- the key\n  b FROM t",
        "SELECT * EXCLUDE (a) FROM t",
        "SELECT x AT TIME ZONE 'UTC' ts FROM t",
        "SELECT v:a.b::string s FROM t",
    ] {
        let got = rules(sql, LintContext::Recipe);
        assert!(!got.contains_key("missing-comma"), "{sql:?} : {got:?}");
    }
}

#[test]
fn lint_sql_sees_a_comma_too_many() {
    want(&rules("SELECT a, b,\nFROM t", LintContext::Recipe), "trailing-comma", &[","]);
    want(&rules("SELECT a,, b FROM t", LintContext::Recipe), "double-comma", &[",,"]);
    let got = rules("SELECT a, b FROM t WHERE x IN (1, 2,\n3)", LintContext::Recipe);
    assert!(got.is_empty(), "une liste valide : {got:?}");
}
