//! coltracesite_test.go, ported: where a recipe's code writes an output column,
//! and which output column the caret is in.

use super::*;

/// The code between two offsets, which are UTF-16 units like the page's.
fn cut(code: &str, from: usize, to: usize) -> String {
    let units: Vec<u16> = code.encode_utf16().collect();
    String::from_utf16(&units[from..to]).unwrap()
}

/// The item a site spans, or "" when there is no site.
fn written(code: &str, site: &Option<ColumnSite>) -> String {
    site.as_ref().map_or(String::new(), |s| cut(code, s.from, s.to))
}

fn at(code: &str, word: &str, plus: usize) -> usize {
    code.find(word).unwrap() + plus
}

#[test]
fn a_site_is_the_select_item_as_written() {
    let code = "SELECT\n    c.client_id,\n    SUM(k.montant) AS total\nFROM clients c\nJOIN contrats k ON k.id = c.id";
    let site = locate_column(code, "total").expect("pas de site");
    assert_eq!(cut(code, site.from, site.to), "SUM(k.montant) AS total");
    assert_eq!(site.line, 3, "ligne");
    assert!(site.refs.len() == 1 && cut(code, site.refs[0].from, site.refs[0].to) == "k.montant", "refs = {:?}", site.refs);
}

/// The word `total` after AS is an alias; without AS it still is.
#[test]
fn a_site_does_not_count_an_alias_as_a_column_read() {
    let code = "SELECT a + b total FROM t";
    let site = locate_column(code, "total");
    let refs = site.as_ref().map_or(&[][..], |s| &s.refs[..]);
    assert_eq!(refs.len(), 2, "site = {site:?}");
    for r in refs {
        let w = cut(code, r.from, r.to);
        assert!(w == "a" || w == "b", "ref = {w:?}");
    }
}

/// Accented text before the column moves byte offsets away from the page's.
#[test]
fn a_site_is_in_utf16_units_of_the_code() {
    let code = "-- éàü « note » 😀\nSELECT nom AS libellé FROM t";
    let site = locate_column(code, "libellé");
    // 😀 is two UTF-16 units: the page's offsets count it twice.
    assert_eq!(written(code, &site), "nom AS libellé");
}

#[test]
fn a_site_follows_a_recopied_column_into_its_cte() {
    let code = "WITH base AS (\n  SELECT SUM(m) AS total FROM t\n)\nSELECT total AS ca FROM base";
    let site = locate_column(code, "ca").expect("pas de site");
    assert_eq!(cut(code, site.from, site.to), "SUM(m) AS total", "le site n'est pas dans la CTE");
    assert_eq!(site.line, 2, "ligne");
}

#[test]
fn a_site_follows_a_rename_into_a_subquery() {
    let code = "SELECT x.n AS nb FROM (SELECT COUNT(id) AS n FROM t) x";
    assert_eq!(written(code, &locate_column(code, "nb")), "COUNT(id) AS n");
}

/// A wrapped column is computed where it is wrapped.
#[test]
fn a_site_stays_on_an_expression_that_wraps_a_cte_column() {
    let code = "WITH base AS (SELECT SUM(m) AS total FROM t) SELECT ROUND(total, 2) AS ca FROM base";
    assert_eq!(written(code, &locate_column(code, "ca")), "ROUND(total, 2) AS ca");
}

#[test]
fn a_site_of_a_column_carried_by_a_star_is_the_star() {
    let code = "SELECT * FROM clients";
    let site = locate_column(code, "email");
    assert!(site.as_ref().is_some_and(|s| s.star) && written(code, &site) == "*", "site = {site:?}");
}

#[test]
fn no_site_for_a_column_the_query_does_not_write() {
    let site = locate_column("SELECT a FROM t", "zz");
    assert!(site.is_none(), "site inventé : {site:?}");
}

/// An INSERT names its columns by position: the site is the item in that place.
#[test]
fn a_site_in_an_insert_is_found_by_position() {
    let code = "INSERT INTO cible (a, b) SELECT x, SUM(y) FROM t";
    assert_eq!(written(code, &locate_column(code, "b")), "SUM(y)");
}

#[test]
fn a_site_in_a_union_is_in_the_branch_that_names_it() {
    let code = "SELECT a AS k FROM t1 UNION ALL SELECT b FROM t2";
    assert_eq!(written(code, &locate_column(code, "k")), "a AS k");
}

#[test]
fn column_at_the_caret() {
    let code = "WITH base AS (SELECT 1 AS un) SELECT a, SUM(b) AS total FROM base";
    let (name, site) = column_at(code, at(code, "SUM", 2));
    assert!(name == "total" && written(code, &site) == "SUM(b) AS total", "name = {name:?} site = {site:?}");
    // A CTE's column is not a column of the output.
    let (name, _) = column_at(code, at(code, "1 AS", 0));
    assert_eq!(name, "", "la colonne d'une CTE a été prise pour une colonne de la sortie");
}

/// Most of a recipe's work is in its CTEs: the caret there is on the output
/// column that item ends up in.
#[test]
fn column_at_in_a_cte_is_the_output_column_it_ends_in() {
    let code = "WITH base AS (SELECT SUM(m) AS total, k FROM t GROUP BY k)\nSELECT total AS ca, k FROM base";
    let (name, site) = column_at(code, at(code, "SUM", 1));
    assert!(name == "ca" && written(code, &site) == "SUM(m) AS total", "name = {name:?} site = {site:?}");
}

#[test]
fn column_at_in_a_cte_reached_by_a_star_keeps_its_name() {
    let code = "WITH a AS (SELECT SUM(m) AS total FROM t), b AS (SELECT * FROM a)\nSELECT * FROM b";
    assert_eq!(column_at(code, at(code, "SUM", 1)).0, "total");
}

/// An item the output does not come from is not guessed at.
#[test]
fn column_at_in_a_cte_that_feeds_no_output_column_says_nothing() {
    let code = "WITH base AS (SELECT SUM(m) AS total, k FROM t GROUP BY k)\nSELECT k FROM base";
    assert_eq!(column_at(code, at(code, "SUM", 1)).0, "");
}
