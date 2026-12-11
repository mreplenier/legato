//! sqlexpr_test.go, ported: what an output column's expression reads, and what
//! kind of computation it is.

use super::*;
use crate::dss::sqlcols::{ColumnRef, read_query_columns};

/// `sourcesOf`: the columns `column` of `sql` reads, qualified when written so.
fn sources_of(sql: &str, column: &str) -> String {
    let q = read_query_columns(sql);
    assert!(q.parsed, "illisible : {}", q.reason);
    let c = q.columns.iter().find(|c| c.name == column).unwrap_or_else(|| panic!("pas de colonne {column}"));
    c.sources
        .iter()
        .map(|s| if s.qualifier.is_empty() { s.column.clone() } else { format!("{}.{}", s.qualifier, s.column) })
        .collect::<Vec<_>>()
        .join(",")
}

/// A function of several columns reads all of them, and nothing the function
/// itself is made of.
#[test]
fn an_expression_reads_every_column_and_nothing_else() {
    for (sql, column, want) in [
        ("SELECT ROUND(SUM(montant) / NULLIF(COUNT(client_id), 0), 2) AS panier FROM T", "panier", "montant,client_id"),
        ("SELECT COALESCE(a.x, b.y, 0) AS z FROM A a JOIN B b ON a.k = b.k", "z", "a.x,b.y"),
        ("SELECT y::varchar AS b FROM T", "b", "y"),
        ("SELECT z::NUMBER(38, 0) + w AS c FROM T", "c", "z,w"),
        ("SELECT CAST(x AS VARCHAR) AS a FROM T", "a", "x"),
        ("SELECT DATE_TRUNC(month, d) AS m FROM T", "m", "d"),
        ("SELECT ${DB}.${SCHEMA}.BLANK_STRING_TO_NULL(numero) AS n FROM T", "n", "numero"),
        ("SELECT CASE WHEN d = $partition THEN x END AS v FROM T", "v", "d,x"),
        ("SELECT EXTRACT(YEAR FROM d) AS y FROM T", "y", "d"),
        ("SELECT DATEDIFF(day, debut, fin) AS n FROM T", "n", "debut,fin"),
        // Past the first argument a date part's name is a column's.
        ("SELECT DATEADD(day, jour, d) AS n FROM T", "n", "jour,d"),
        ("SELECT payload:client_id::string AS c FROM T", "c", "payload"),
        ("SELECT CASE WHEN statut = 'X' THEN montant ELSE 0 END AS m FROM T", "m", "statut,montant"),
        ("SELECT SUM(x) OVER (PARTITION BY a ORDER BY b) AS cum FROM T", "cum", "x,a,b"),
    ] {
        assert_eq!(sources_of(sql, column), want, "{sql}");
    }
}

#[test]
fn an_expression_says_what_kind_of_computation_it_is() {
    for (expr, want) in [
        ("SUM(x)", "agg"),
        ("ROUND(AVG(x), 2)", "agg"),
        ("SUM(x) OVER (PARTITION BY a)", "window"),
        ("ROW_NUMBER() OVER (ORDER BY a)", "window"),
        ("CASE WHEN a THEN b ELSE c END", "case"),
        ("CASE WHEN a THEN SUM(b) END", "agg"),
        ("CAST(x AS VARCHAR)", "cast"),
        ("x::varchar", "cast"),
        ("x::number(38, 2)", "cast"),
        ("COALESCE(a, b)", "func"),
        ("CAST(COALESCE(a, b) AS VARCHAR)", "func"),
        ("a + b", "expr"),
        ("a || '-' || b", "expr"),
    ] {
        assert_eq!(expr_kind(expr, &scan_expression(expr)), want, "{expr}");
    }
}

/// A query inside the expression is read as its own query: its columns are the
/// expression's, through the tables it reads.
#[test]
fn a_scalar_subquery_is_followed() {
    let q = read_query_columns("SELECT montant * (SELECT MAX(taux) FROM fx) AS ttc FROM T");
    let got = &q.columns[0];
    assert!(
        got.sources.len() == 2 && got.sources[0].column == "montant" && got.sources[1] == ColumnRef::new("fx", "taux"),
        "sources = {:?}",
        got.sources
    );
    assert_eq!(got.unread, "", "rien n'était illisible");
}

#[test]
fn a_subquery_that_cannot_be_read_is_said() {
    let q = read_query_columns("SELECT (SELECT * FROM fx) AS v, a FROM T");
    assert!(q.columns[0].unread.contains("sous-requête"), "la sous-requête illisible n'est pas dite : {:?}", q.columns[0]);
}

/// The computation lives in the CTE and the final SELECT only renames it: the
/// expression to show is the one that computed it.
#[test]
fn a_column_recopied_from_a_cte_keeps_its_computation() {
    let q = read_query_columns("WITH base AS (SELECT SUM(m) AS total FROM t) SELECT total AS ca FROM base");
    let got = &q.columns[0];
    assert!(got.derived && got.expr == "SUM(m)" && got.kind == "agg", "ca = {got:?}");
}

#[test]
fn a_column_wrapping_a_computed_cte_column_says_what_was_inside() {
    let q = read_query_columns("WITH base AS (SELECT SUM(m) AS total FROM t) SELECT ROUND(total, 2) AS ca FROM base");
    let got = &q.columns[0];
    assert!(got.expr == "ROUND(total, 2)" && got.inner == "SUM(m)" && got.kind == "func", "ca = {got:?}");
}

// The Rust's own cases before the port.

fn cols(expr: &str) -> Vec<String> {
    scan_expression(expr).refs.into_iter().map(|r| r.r#ref.column).collect()
}

#[test]
fn only_columns_are_columns() {
    assert_eq!(cols("DATE_TRUNC(month, d)"), vec!["d"]);
    assert_eq!(cols("a::varchar || b:path"), vec!["a", "b"]);
    assert_eq!(cols("SUM(x) OVER (PARTITION BY p)"), vec!["x", "p"]);
    assert_eq!(cols("${DB}.${SCHEMA}.F(x) + $v"), vec!["x"]);
    assert_eq!(cols("(SELECT MAX(y) FROM t) + z"), vec!["z"]);
    assert_eq!(cols("'a''b' || c"), vec!["c"]);
}

#[test]
fn kinds_follow_the_grain_first() {
    let k = |e: &str| expr_kind(e, &scan_expression(e));
    assert_eq!(k("SUM(x) OVER ()"), "window");
    assert_eq!(k("CASE WHEN SUM(a) > 0 THEN 1 END"), "agg");
    assert_eq!(k("CASE WHEN a THEN 1 END"), "case");
    assert_eq!(k("CAST(a AS int)"), "cast");
    assert_eq!(k("a::number(10, 2)"), "cast");
    assert_eq!(k("upper(a)"), "func");
    assert_eq!(k("a + b"), "expr");
}
