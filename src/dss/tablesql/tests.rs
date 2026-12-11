//! tablesql_test.go, ported: a dataset's table read in its own dialect, and two
//! reads of it compared row by row.

use serde_json::json;

use super::*;
use crate::dss::datadiff::{compare_rows, missing_keys};

fn table_def(ty: &str, params: serde_json::Value) -> Obj {
    let cols = json!([{"name": "statut", "type": "string"}, {"name": "montant", "type": "double"}, {"name": "date_effet", "type": "date"}]);
    json!({"type": ty, "params": params, "schema": {"columns": cols}}).as_object().unwrap().clone()
}

fn term(c: &str, op: &str, v: &str) -> FilterTerm {
    FilterTerm { column: c.into(), op: op.into(), value: v.into(), values: vec![] }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_table_read_is_written_in_its_dialect() {
    let src = VarSources { project: "P".into(), standard: json!({"env": "dev"}).as_object().unwrap().clone(), ..Default::default() };
    let spec = ReadSpec {
        filter: vec![term("statut", "contains", "50%_O'K"), term("montant", "ne", "3")],
        sort: Some(SortKey { column: "montant".into(), desc: true }),
        ..Default::default()
    };
    let r#where = "WHERE LOWER(\"statut\") LIKE '%50!%!_o''k%' ESCAPE '!' AND (\"montant\" <> 3 OR \"montant\" IS NULL)\n\
                   ORDER BY CASE WHEN \"montant\" IS NULL THEN 1 ELSE 0 END, \"montant\" DESC";
    for (ty, want) in [
        ("Snowflake", format!("SELECT \"statut\"\nFROM \"DB\".\"S_dev\".\"T\"\n{where}\nLIMIT 11")),
        ("SQLServer", format!("SELECT TOP 11 \"statut\"\nFROM \"DB\".\"S_dev\".\"T\"\n{where}")),
        ("Oracle", format!("SELECT * FROM (\nSELECT \"statut\"\nFROM \"S_dev\".\"T\"\n{where}\n) WHERE ROWNUM <= 11")),
    ] {
        let def = table_def(ty, json!({"connection": "c", "catalog": "DB", "schema": "S_${env}", "table": "T"}));
        let plan = plan_table(&def, &src).unwrap_or_else(|why| panic!("{ty}: {why}"));
        assert_eq!(plan.select(&spec, &strings(&["statut"]), 10).unwrap(), want, "{ty}");
    }
}

#[test]
fn a_table_is_not_queried_when_the_sql_would_be_a_guess() {
    let src = VarSources { project: "P".into(), ..Default::default() };
    for def in [
        table_def("BigQuery", json!({"connection": "c", "table": "T"})),
        table_def("PostgreSQL", json!({"connection": "c", "mode": "query", "query": "SELECT 1"})),
        table_def("PostgreSQL", json!({"connection": "c", "table": "T_${inconnue}"})),
        table_def("Filesystem", json!({"connection": "c", "path": "/x"})),
    ] {
        assert!(plan_table(&def, &src).is_err_and(|why| !why.is_empty()), "{def:?}: planned");
    }
    let plan = plan_table(&table_def("PostgreSQL", json!({"connection": "c", "table": "T"})), &src).unwrap();
    for t in [term("date_effet", "eq", "2024-01-01"), term("statut", "eq", r"a\b")] {
        if let Ok(w) = plan.where_clause(std::slice::from_ref(&t)) {
            panic!("{t:?}: wrote {w}");
        }
    }
}

#[test]
fn oracle_says_empty_as_null() {
    let plan = plan_table(&table_def("Oracle", json!({"connection": "c", "table": "T"})), &VarSources::default()).unwrap();
    let w = plan
        .where_clause(&[term("statut", "nonempty", ""), FilterTerm { column: "statut".into(), op: "in".into(), values: strings(&["A", "B"]), ..Default::default() }])
        .unwrap();
    assert_eq!(w, r#""statut" IS NOT NULL AND "statut" IN ('A', 'B')"#);
    let c = plan.count(&[term("", "search", "x")]).unwrap();
    assert!(
        c.starts_with(r#"SELECT COUNT(*) AS app_lignes FROM "T""#) && c.contains(r#"(LOWER("statut") LIKE '%x%' ESCAPE '!')"#),
        "count {c}"
    );
}

#[test]
fn rows_are_compared_by_key_and_a_missing_row_is_only_said_once_asked() {
    let rows = |r: &[&[&str]]| r.iter().map(|row| strings(row)).collect::<Vec<_>>();
    let (h, th) = (strings(&["id", "v", "seul_ici"]), strings(&["v", "id"]));
    let mut here = rows(&[&["1", "a", "x"], &["2", "b", "x"], &["3", "1.50", "x"]]);
    let there = rows(&[&["a", "1"], &["B", "2"], &["1.5", "3"], &["z", "4"]]);
    let schema = [Column::new("id", "bigint"), Column::new("v", "string")];
    let (ask_there, ask_here) = missing_keys(&h, &here, &th, &there, "id").unwrap();
    assert!(ask_there.is_empty() && ask_here == ["4"], "ask there {ask_there:?}, here {ask_here:?}");
    let d = compare_rows(&h, &here, &th, &there, "id", &schema, false, true).unwrap();
    // 1.50 and 1.5 differ as text: v is declared a string.
    assert!(d.same == 1 && d.changed == 2 && d.unknown == 1 && d.there_only == 0, "{d:?}");
    assert!(d.only_here == ["seul_ici"] && d.columns == ["id", "v"], "columns {:?} / {:?}", d.columns, d.only_here);
    let d = compare_rows(&h, &here, &th, &there, "id", &schema, true, true).unwrap();
    assert!(d.there_only == 1 && d.unknown == 0, "asked: {d:?}");
    here.push(strings(&["1", "dup", ""]));
    assert!(compare_rows(&h, &here, &th, &there, "id", &schema, true, true).is_err(), "a duplicated key is accepted");
}

// The Rust's own cases before the port.

fn plan(t: &str) -> TablePlan {
    let def = json!({"type": t, "params": {"connection": "c", "catalog": "DB", "schema": "${s}", "table": "T"},
        "schema": {"columns": [{"name": "a", "type": "string"}, {"name": "n", "type": "bigint"}, {"name": "d", "type": "date"}]}});
    let src = VarSources { local: json!({"s": "S"}).as_object().unwrap().clone(), ..Default::default() };
    plan_table(def.as_object().unwrap(), &src).unwrap()
}

#[test]
fn a_plan_quotes_and_limits_by_dialect() {
    let p = plan("Snowflake");
    assert_eq!(p.table, r#""DB"."S"."T""#);
    let spec = ReadSpec { filter: vec![term("a", "contains", "50%"), term("n", "ne", "3")], ..Default::default() };
    assert_eq!(
        p.select(&spec, &["a".into()], 100).unwrap(),
        "SELECT \"a\"\nFROM \"DB\".\"S\".\"T\"\nWHERE LOWER(\"a\") LIKE '%50!%%' ESCAPE '!' AND (\"n\" <> 3 OR \"n\" IS NULL)\nLIMIT 101"
    );
    let o = plan("Oracle");
    assert_eq!(o.table, r#""S"."T""#);
    assert!(o.select(&ReadSpec::default(), &[], 9).unwrap().ends_with("WHERE ROWNUM <= 10"));
    assert!(p.where_clause(&[term("d", "eq", "2024")]).is_err());
    assert!(p.where_clause(&[term("a", "eq", "a\\b")]).is_err());
}

#[test]
fn a_missing_variable_is_said() {
    let def = json!({"type": "PostgreSQL", "params": {"connection": "c", "table": "${t}"}});
    let why = plan_table(def.as_object().unwrap(), &VarSources::default()).unwrap_err();
    assert_eq!(why, "le table de la table utilise ${t}, sans valeur ici");
}
