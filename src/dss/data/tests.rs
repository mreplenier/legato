//! data_test.go, ported: rows read off DSS's TSV, a query bounded in its
//! dialect and run where its inputs live, and a table asked for its columns.

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;

use super::*;
use crate::dss::fake::{body, client};
use crate::dss::tablesql::plan_table;
use crate::dss::variables::VarSources;

#[test]
fn tsv_is_read_excel_style_and_stops_at_the_limit() {
    let tsv = "id\tlibelle\n1\t\"avec\ttab\"\n2\t\"sur\ndeux lignes\"\n3\tx\n".as_bytes();
    let r = read_tsv(tsv, true, 2).unwrap();
    assert!(r.header.len() == 2 && r.rows.len() == 2 && r.more, "header={:?} rows={:?} more={}", r.header, r.rows, r.more);
    assert!(r.rows[0][1] == "avec\ttab" && r.rows[1][1] == "sur\ndeux lignes", "quoted values: {:?}", r.rows);
    let r = read_tsv(tsv, true, 3).unwrap();
    assert!(r.rows.len() == 3 && !r.more, "exactly the limit is not more: rows={} more={}", r.rows.len(), r.more);
}

#[test]
fn a_sample_says_what_its_cells_cannot_tell() {
    let long = "é".repeat(CELL_LIMIT);
    let header = vec!["a".to_string(), "b".to_string()];
    let s = build_sample(&header, &[Column::new("a", "bigint")], vec![vec!["1".into(), "".into()], vec!["2".into(), long]], false, 10);
    assert!(s.columns[0].numeric && !s.columns[1].numeric, "columns = {:?}", s.columns);
    let joined = s.notes.join(" ");
    assert!(joined.contains("NULL") && joined.contains("coupées"), "notes = {:?}", s.notes);
    let cut = &s.rows[1][1];
    assert!(cut.ends_with('…') && cut.starts_with('é'), "cut value = {cut:?}");
}

#[test]
fn a_query_is_bounded_in_its_dialect() {
    for (db, want) in [
        ("Snowflake", "SELECT * FROM (\nSELECT a FROM t\n) app_apercu LIMIT 11"),
        ("Oracle", "SELECT * FROM (\nSELECT a FROM t\n) WHERE ROWNUM <= 11"),
        ("SQLServer", "SELECT TOP 11 * FROM (\nSELECT a FROM t\n) app_apercu"),
        ("DB2", "SELECT * FROM (\nSELECT a FROM t\n) app_apercu FETCH FIRST 11 ROWS ONLY"),
    ] {
        let got = prepare_query("-- commentaire\nSELECT a FROM t;\n", db, 10).unwrap();
        assert!(got.bounded && got.sql == want, "{db}: got {got:?}");
    }
}

#[test]
fn an_ordered_query_is_bounded_in_place() {
    // Wrapped in a derived table, the ORDER BY is the database's to drop.
    let sql = "SELECT s, count(*) FROM t GROUP BY ALL ORDER BY count(*) DESC";
    for (db, want) in [("Snowflake", format!("{sql}\nLIMIT 11")), ("DB2", format!("{sql}\nFETCH FIRST 11 ROWS ONLY"))] {
        let got = prepare_query(&format!("{sql};"), db, 10).unwrap();
        assert!(got.bounded && got.sql == want, "{db}: got {got:?}");
    }
    // Its own limit stands; one inside a window does not count as top level.
    let own = format!("{sql} LIMIT 5");
    assert_eq!(prepare_query(&own, "Snowflake", 10).unwrap().sql, own, "own limit");
    let windowed = prepare_query("SELECT a, row_number() OVER (ORDER BY b) FROM t", "Snowflake", 10).unwrap();
    assert!(windowed.sql.starts_with("SELECT * FROM ("), "window order: got {:?}", windowed.sql);
}

#[test]
fn a_query_that_cannot_be_bounded_says_why() {
    let got = prepare_query("WITH x AS (SELECT 1 a) SELECT a FROM x", "SQLServer", 10).unwrap();
    assert!(!got.bounded && !got.why.is_empty(), "got {got:?}");
    let got = prepare_query("SELECT 1", "Teradatum", 10).unwrap();
    assert!(!got.bounded && got.why.contains("Teradatum"), "unknown dialect: {got:?}");
}

#[test]
fn only_a_single_read_is_run() {
    for sql in ["DELETE FROM t", "SELECT 1; DROP TABLE t", "WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d", ""] {
        assert!(prepare_query(sql, "PostgreSQL", 10).is_err(), "{sql:?} should be refused");
    }
    // A word that only appears as data or as a quoted name is not a write.
    if let Err(e) = prepare_query(r#"SELECT "update" FROM t WHERE s = 'DELETE; DROP'"#, "PostgreSQL", 10) {
        panic!("literals are data: {e}");
    }
}

#[test]
fn the_query_runs_where_its_inputs_live() {
    let def = |ty: &str, params: Value| json!({"type": ty, "params": params}).as_object().unwrap().clone();
    let table = |ty: &str, conn: &str, t: &str| def(ty, json!({"connection": conn, "table": t}));
    let defs = HashMap::from([
        ("a".to_string(), table("Snowflake", "sf", "A")),
        ("b".to_string(), table("Snowflake", "sf", "B")),
        ("c".to_string(), table("PostgreSQL", "pg", "C")),
        ("f".to_string(), def("Filesystem", json!({"connection": "fs", "path": "/x"}))),
        ("out".to_string(), table("Snowflake", "sf", "OUT")),
    ]);
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let got = query_target_of(&names(&["a", "b"]), &names(&["out"]), &defs).unwrap();
    assert!(got.connection == "sf" && got.r#type == "Snowflake", "got {got:?}");
    let err = query_target_of(&names(&["a", "c"]), &[], &defs).unwrap_err();
    assert!(err.to_string().contains("pas de connexion unique"), "two connections: {err}");
    let err = query_target_of(&names(&["f"]), &[], &defs).unwrap_err();
    assert!(err.to_string().contains("Filesystem"), "not a database: {err}");
}

#[test]
fn recipe_roles_are_all_read() {
    let recipe = json!({"inputs":{"main":{"items":[{"ref":"a"}]},"right":{"items":[{"ref":"b"}]}},"outputs":{"main":{"items":[{"ref":"o"}]}}});
    let recipe = recipe.as_object().unwrap();
    assert_eq!(recipe_inputs(recipe).len(), 2);
    assert_eq!(recipe_outputs(recipe), ["o"]);
}

/// A DSS running SQL queries: `schema` and `tsv` answer the query `q1`. The
/// body posted to start it is kept, and how many times it was finished.
async fn sql_server(schema: &'static str, tsv: &'static str) -> (Client, Arc<Mutex<(Value, usize)>>) {
    let seen = Arc::new(Mutex::new((Value::Null, 0)));
    let s = seen.clone();
    let c = client(Arc::new(move |m, path, raw| match path {
        "/public/api/sql/queries/" if *m == Method::POST => {
            s.lock().unwrap().0 = serde_json::from_str(raw).unwrap();
            body(&format!(r#"{{"queryId":"q1","schema":{schema}}}"#))
        }
        "/public/api/sql/queries/q1/stream" => body(tsv),
        "/public/api/sql/queries/q1/finish-streaming" => {
            s.lock().unwrap().1 += 1;
            body("{}")
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }))
    .await;
    (c, seen)
}

#[tokio::test]
async fn run_query_starts_streams_and_finishes() {
    let (c, seen) = sql_server(r#"[{"name":"n","type":"bigint"}]"#, "n\n1\n2\n3\n").await;
    let q = prepare_query("SELECT n FROM t", "PostgreSQL", 2).unwrap();
    let target = QueryTarget { connection: "pg".into(), r#type: "PostgreSQL".into(), ..Default::default() };
    let res = c.run_query("P", target, q, 2).await.unwrap();
    let s = &res.sample;
    assert!(s.rows.len() == 2 && s.more && s.columns[0].numeric, "res = {s:?}");
    let (sent, finished) = seen.lock().unwrap().clone();
    assert!(sent["connection"] == "pg" && sent["query"].as_str().unwrap_or("").contains("LIMIT 3"), "sent = {sent}");
    assert_eq!(finished, 1, "finish-streaming was not asked");
}

/// A dataset whose schema DSS never computed declares no column; the table is
/// asked for its own, and the plan reads through them from then on.
#[tokio::test]
async fn table_columns_asks_the_table() {
    let (c, seen) = sql_server(r#"[{"name":"id","type":"bigint"},{"name":"pays","type":"string"}]"#, "id\tpays\n1\tFR\n").await;
    let def = json!({"type": "PostgreSQL", "params": {"connection": "pg", "schema": "s", "table": "t"}});
    let mut plan = plan_table(def.as_object().unwrap(), &VarSources::default()).unwrap();
    let cols = c.table_columns("P", &mut plan).await.unwrap();
    assert!(cols.len() == 2 && cols[1].name == "pays" && cols[0].r#type == "bigint", "colonnes = {cols:?}");
    let sent = seen.lock().unwrap().0.clone();
    assert!(sent["query"].as_str().unwrap_or("").contains(r#"FROM "s"."t""#), "requête = {}", sent["query"]);
    // The plan now filters against the table's columns.
    let term = FilterTerm { column: "pays".into(), op: "eq".into(), value: "FR".into(), ..Default::default() };
    if let Err(e) = plan.where_clause(&[term]) {
        panic!("filtre refusé : {e}");
    }
}

// The Rust's own cases before the port.

#[test]
fn tsv_reads_quoted_values_and_stops_at_the_limit() {
    let input = b"a\tb\n1\t\"x\ty\"\n\n2\t\"multi\nline \"\"q\"\"\"\n3\t\n";
    let r = read_tsv(input, true, 2).unwrap();
    assert_eq!(r.header, vec!["a", "b"]);
    assert_eq!(r.rows, vec![vec!["1", "x\ty"], vec!["2", "multi\nline \"q\""]]);
    assert!(r.more);
    let all = read_tsv(input, true, 10).unwrap();
    assert_eq!(all.rows.len(), 3);
    assert!(!all.more);
    assert!(read_tsv(b"", true, 5).unwrap().header.is_empty());
}

#[test]
fn a_chunked_stream_reads_as_a_whole_one() {
    let input = "é\tb\n1\t\"x\ty\"\n2\tz\n".as_bytes();
    let whole = read_tsv(input, true, 10).unwrap();
    for cut in 1..input.len() {
        let mut t = Tsv::new(true, 10);
        assert!(!t.feed(&input[..cut]).unwrap());
        t.feed(&input[cut..]).unwrap();
        t.feed_end().unwrap();
        let got = t.finish();
        assert_eq!((got.header, got.rows), (whole.header.clone(), whole.rows.clone()), "cut at {cut}");
    }
}

#[test]
fn queries_are_bounded_by_dialect_and_writes_refused() {
    let q = prepare_query("select a from t -- x\n;", "Snowflake", 100).unwrap();
    assert_eq!(q.sql, "SELECT * FROM (\nselect a from t\n) app_apercu LIMIT 101");
    let q = prepare_query("select a from t order by a", "PostgreSQL", 9).unwrap();
    assert_eq!(q.sql, "select a from t order by a\nLIMIT 10");
    let q = prepare_query("with x as (select 1) select * from x", "SQLServer", 9).unwrap();
    assert!(!q.bounded && q.why.contains("SQLServer"));
    assert!(prepare_query("select 'delete' from t", "Snowflake", 1).is_ok());
    assert!(prepare_query("select 1; delete from t", "Snowflake", 1).is_err());
    assert!(prepare_query("delete from t", "Snowflake", 1).is_err());
    assert!(prepare_query("select * from t where x in (select 1) and drop = 1", "Snowflake", 1).is_err());
}

#[test]
fn statements_split_at_the_top_level() {
    let s = split_statements("set x = 1; select ';' from t; -- c\n");
    assert_eq!(s.len(), 2);
    assert!(!s[0].read && s[1].read);
    assert_eq!(s[1].index, 2);
}
