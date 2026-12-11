//! snowflake_test.go, ported: statements sent to Snowflake's SQL API, polled,
//! read across partitions, refused, and cancelled when nobody waits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use super::*;

/// A request as the fake saw it.
struct Seen<'a> {
    method: &'a Method,
    path: &'a str,
    query: HashMap<String, String>,
    headers: &'a HeaderMap,
    body: String,
}

/// A Snowflake answering what `answer` says; its URL, for `Config::account`.
async fn fake(answer: impl Fn(Seen) -> Response + Send + Sync + 'static) -> String {
    let answer = Arc::new(answer);
    let app = axum::Router::new().fallback(move |req: Request| {
        let answer = answer.clone();
        async move {
            let (parts, body) = req.into_parts();
            let raw = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
            let query = url::form_urlencoded::parse(parts.uri.query().unwrap_or("").as_bytes()).into_owned().collect();
            answer(Seen { method: &parts.method, path: parts.uri.path(), query, headers: &parts.headers, body: String::from_utf8_lossy(&raw).into() })
        }
    });
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ln, app).await.unwrap() });
    url
}

fn client(account: String, warehouse: &str, role: &str) -> Client {
    let mut c = Client::new(Config { account, warehouse: warehouse.into(), role: role.into(), ..Default::default() }, "pat").unwrap();
    c.poll = Duration::from_millis(1);
    c
}

fn json_body(status: StatusCode, s: &'static str) -> Response {
    (status, s).into_response()
}

/// A statement that runs past the request is polled by its handle; its rows
/// come back typed in DSS's words, dates and timestamps written as dates.
#[tokio::test]
async fn a_query_polls_and_reads_rows() {
    let sent = Arc::new(Mutex::new((Value::Null, String::new(), String::new())));
    let seen = sent.clone();
    let url = fake(move |r| match r.path {
        "/api/v2/statements" if *r.method == Method::POST => {
            let h = |k: &str| r.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            *seen.lock().unwrap() = (serde_json::from_str(&r.body).unwrap(), h("authorization"), h("x-snowflake-authorization-token-type"));
            json_body(StatusCode::ACCEPTED, r#"{"code":"333334","statementHandle":"h0","statementStatusUrl":"/api/v2/statements/h0"}"#)
        }
        "/api/v2/statements/h0" => json_body(StatusCode::OK, r#"{"code":"090001","statementHandle":"h0","statementHandles":["h2","h1"]}"#),
        "/api/v2/statements/h1" => json_body(
            StatusCode::OK,
            r#"{"resultSetMetaData":{"numRows":3,"rowType":[
              {"name":"ID","type":"fixed","scale":0},{"name":"D","type":"date"},
              {"name":"TS","type":"timestamp_ntz"},{"name":"M","type":"fixed","scale":2}]},
              "data":[["1","19723","1704067200.000000000","1.50"],["2",null,null,null],["3","0","0","0"]]}"#,
        ),
        _ => StatusCode::NOT_FOUND.into_response(),
    })
    .await;
    let r = client(url, "WH", "R").query("SELECT 1", 2, None).await.unwrap();
    let (body, auth, kind) = sent.lock().unwrap().clone();
    assert!(auth == "Bearer pat" && kind == "PROGRAMMATIC_ACCESS_TOKEN" && body["warehouse"] == "WH" && body["role"] == "R", "requête : auth={auth:?} kind={kind:?} corps={body}");
    // Snowflake refuses this parameter in the payload: it goes as a statement.
    assert!(body["parameters"]["QUOTED_IDENTIFIERS_IGNORE_CASE"].is_null(), "the SQL API refuses that parameter in the payload: {}", body["parameters"]);
    assert!(
        body["statement"] == format!("{IGNORE_CASE}SELECT 1") && body["parameters"]["MULTI_STATEMENT_COUNT"] == 0,
        "quoted names must resolve case-insensitively, in the same session: {body}"
    );
    assert!(r.header == ["ID", "D", "TS", "M"] && r.more && r.rows.len() == 2, "header={:?} rows={:?} more={}", r.header, r.rows, r.more);
    assert!(r.rows[0][1] == "2024-01-01" && r.rows[0][2] == "2024-01-01 00:00:00" && r.rows[1][1].is_empty(), "valeurs = {:?}", r.rows);
    let types: Vec<&str> = r.columns.iter().map(|c| c.r#type.as_str()).collect();
    assert!(types[0] == "bigint" && types[1] == "date" && types[3] == "double", "types = {types:?}");
}

#[tokio::test]
async fn a_refused_statement_says_why() {
    let url = fake(|_| json_body(StatusCode::UNPROCESSABLE_ENTITY, r#"{"code":"002003","message":"SQL compilation error: Object 'X' does not exist"}"#)).await;
    let err = client(url, "", "").query("SELECT * FROM X", 10, None).await.unwrap_err().to_string();
    assert!(err.contains("002003") && err.contains("does not exist"), "erreur = {err}");
}

/// A result larger than its first partition is read partition after
/// partition, and the time the caller waits becomes the statement's timeout.
#[tokio::test]
async fn a_long_result_is_read_across_its_partitions() {
    let sent = Arc::new(Mutex::new(Value::Null));
    let seen = sent.clone();
    let url = fake(move |r| {
        if *r.method == Method::POST {
            *seen.lock().unwrap() = serde_json::from_str(&r.body).unwrap();
            return json_body(StatusCode::OK, r#"{"statementHandle":"h0","statementHandles":["h0s","h1"]}"#);
        }
        match (r.path, r.query.get("partition").map(String::as_str)) {
            ("/api/v2/statements/h1", None) => json_body(
                StatusCode::OK,
                r#"{"resultSetMetaData":{"numRows":5,"rowType":[{"name":"N","type":"fixed"}],
                  "partitionInfo":[{"rowCount":2},{"rowCount":2},{"rowCount":1}]},"data":[["1"],["2"]]}"#,
            ),
            ("/api/v2/statements/h1", Some("1")) => json_body(StatusCode::OK, r#"{"data":[["3"],["4"]]}"#),
            ("/api/v2/statements/h1", Some("2")) => json_body(StatusCode::OK, r#"{"data":[["5"]]}"#),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    })
    .await;
    let c = client(url, "", "");
    let r = c.query("SELECT n", -1, Some(Duration::from_secs(600))).await.unwrap();
    assert!(r.rows.len() == 5 && r.rows[4][0] == "5" && !r.more, "rows={:?} more={}", r.rows, r.more);
    let to = sent.lock().unwrap()["timeout"].as_f64().unwrap_or(0.0);
    assert!((500.0..=600.0).contains(&to), "timeout = {to}, want the caller's ten minutes");
    let r = c.query("SELECT n", 3, None).await.unwrap();
    assert!(r.rows.len() == 3 && r.more, "limited: rows={:?} more={}", r.rows, r.more);
}

/// A caller who stops waiting stops the statement too.
#[tokio::test]
async fn a_statement_nobody_waits_for_is_cancelled() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let url = fake(move |r| {
        if *r.method == Method::POST && r.path.ends_with("/cancel") {
            let _ = tx.send(r.path.to_string());
            return StatusCode::OK.into_response();
        }
        json_body(StatusCode::ACCEPTED, r#"{"statementHandle":"h0"}"#)
    })
    .await;
    let mut c = client(url, "", "");
    c.poll = Duration::from_millis(5);
    let gave_up = tokio::time::timeout(Duration::from_millis(50), c.query("SELECT 1", 1, None)).await;
    assert!(gave_up.is_err(), "expected the deadline");
    let cancelled = tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.expect("the statement was left running");
    assert_eq!(cancelled.as_deref(), Some("/api/v2/statements/h0/cancel"));
}

// The Rust's own cases before the port.

#[test]
fn values_read_as_dss_writes_them() {
    assert_eq!(display("19000", "DATE"), "2022-01-08");
    assert_eq!(display("1700000000.123", "timestamp_ntz"), "2023-11-14 22:13:20");
    assert_eq!(display("1700000000.000 1500", "timestamp_tz"), "2023-11-14 23:13:20 +01:00");
    assert_eq!(display("abc", "text"), "abc");
    assert_eq!(dss_type("FIXED", 2), "double");
    assert_eq!(dss_type("fixed", 0), "bigint");
}

/// An answer as Snowflake writes it: a column of text has no scale, and
/// says so with `null`.
#[test]
fn nulls_in_an_answer_are_read_as_go_read_them() {
    let raw = r#"{"resultSetMetaData":{"numRows":2,"format":"jsonv2","partitionInfo":[{"rowCount":2,"uncompressedSize":40}],
        "rowType":[{"name":"ID","database":"DB","schema":"S","table":"T","precision":38,"scale":0,"type":"fixed","nullable":true,"byteLength":null,"length":null,"collation":null},
                   {"name":"NOM","database":"DB","schema":"S","table":"T","precision":null,"scale":null,"type":"text","nullable":true,"byteLength":64,"length":16,"collation":null}]},
        "data":[["1","a"],["2",null]],"code":"090001","statementStatusUrl":"/api/v2/statements/x","sqlState":"00000",
        "statementHandle":"x","message":"Statement executed successfully.","createdOn":1700000000000}"#;
    let r: StatementResponse = serde_json::from_str(raw).unwrap();
    let rt = r.result_set_meta_data.unwrap().row_type.unwrap();
    assert_eq!((rt[1].name.as_str(), rt[1].scale), ("NOM", 0));
    assert_eq!(r.data[1], vec![Some("2".to_string()), None]);
    let r: StatementResponse = serde_json::from_str(r#"{"code":null,"message":null,"statementHandle":null,"data":null}"#).unwrap();
    assert!(r.code.is_empty() && r.data.is_empty());
}

#[test]
fn the_account_becomes_a_url() {
    let c = Client::new(Config { account: "xy12345.eu-west-1".into(), ..Default::default() }, "t").unwrap();
    assert_eq!(c.base, "https://xy12345.eu-west-1.snowflakecomputing.com");
    let c = Client::new(Config { account: "http://127.0.0.1:9/".into(), ..Default::default() }, "t").unwrap();
    assert_eq!(c.base, "http://127.0.0.1:9");
    assert!(Client::new(Config::default(), "t").is_err());
}
