//! The server's data_test.go and console_test.go, ported: a recipe's query run
//! from the editor, and the console's text run on Snowflake directly.

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse;
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::{Value, json};

use crate::config::{Role, Snowflake};
use crate::dss::fake::{body, fake_dss};
use crate::dss::{Column, DirectRunner, QueryTarget, Rows};
use crate::ui::Server;
use crate::ui::tests::{config_for, dev, live_with, val};

type Sent = Arc<Mutex<Vec<String>>>;

fn sent(v: &Sent) -> Vec<String> {
    v.lock().unwrap().clone()
}

/// `queryDSS`: a recipe `r` reading `src` and writing `out`, both `db_type` on
/// connection wh, whose text is `payload`; a project variable `d`; and the
/// queries DSS is sent to run, kept in `via`.
async fn query_dss(payload: &str, db_type: &str, via: Sent) -> String {
    let (payload, db_type) = (payload.to_string(), db_type.to_string());
    fake_dss(Arc::new(move |_, path, raw| {
        if path == "/public/api/admin/variables/" {
            (StatusCode::FORBIDDEN, r#"{"message":"admin only"}"#).into_response()
        } else if path.ends_with("/variables/") {
            body(r#"{"standard":{"d":"2026-06-30"},"local":{}}"#)
        } else if path.ends_with("/recipes/r") {
            body(
                &json!({"recipe": {"name": "r", "type": "sql_query",
                    "inputs": {"main": {"items": [{"ref": "src"}]}}, "outputs": {"main": {"items": [{"ref": "out"}]}}},
                    "payload": payload})
                .to_string(),
            )
        } else if path.ends_with("/datasets/") {
            body(&format!(
                r#"[{{"name":"src","type":"{db_type}","params":{{"connection":"wh","table":"SRC"}}}},
                    {{"name":"out","type":"{db_type}","params":{{"connection":"wh","table":"OUT"}}}}]"#
            ))
        } else if path == "/public/api/sql/queries/" {
            let q: Value = serde_json::from_str(raw).unwrap();
            via.lock().unwrap().push(q["query"].as_str().unwrap_or("").to_string());
            body(r#"{"queryId":"q","schema":[{"name":"n","type":"bigint"}]}"#)
        } else if path.ends_with("/stream") {
            body("n\n1\n2\n")
        } else if path.ends_with("/finish-streaming") {
            body("{}")
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await
}

/// `scriptRunner`: a direct connection that keeps what it is sent.
struct ScriptRunner(Sent);

impl DirectRunner for ScriptRunner {
    fn rows<'a>(&'a self, sql: &'a str, _: i64) -> BoxFuture<'a, anyhow::Result<Rows>> {
        self.0.lock().unwrap().push(sql.to_string());
        let rows = Rows { header: vec!["n".into()], rows: vec![vec!["1".into()]], more: false, schema: vec![Column::new("n", "bigint")] };
        async move { Ok(rows) }.boxed()
    }
    fn describe(&self) -> String {
        "Snowflake direct (test)".into()
    }
}

/// `failingRunner`: refuses like Snowflake, at the place of a word in what it
/// is sent.
struct FailingRunner(&'static str);

impl DirectRunner for FailingRunner {
    fn rows<'a>(&'a self, sql: &'a str, _: i64) -> BoxFuture<'a, anyhow::Result<Rows>> {
        let p = sql.find(self.0).unwrap();
        let line = sql[..p].matches('\n').count() + 1;
        let col = p - sql[..p].rfind('\n').map_or(0, |n| n + 1);
        let msg = format!("SQL compilation error:\nsyntax error line {line} at position {col} unexpected '{}'.", self.0);
        async move { Err(anyhow::anyhow!(msg)) }.boxed()
    }
    fn describe(&self) -> String {
        "Snowflake direct (test)".into()
    }
}

/// Routes connection wh, and only it, to `runner`.
fn route_wh(s: &Server, runner: Arc<dyn DirectRunner>) {
    s.client("dev").unwrap().set_direct(Some(Arc::new(move |t: &QueryTarget| (t.connection == "wh").then(|| runner.clone()))));
}

/// A run's answer, or the status and words of its refusal.
fn told(ran: super::Ran) -> (StatusCode, Value) {
    match ran {
        Ok(r) => (StatusCode::OK, val(&r)),
        Err((status, e)) => (status, val(&e)),
    }
}

fn text_of(p: &Value, k: &str) -> String {
    p[k].as_str().unwrap_or("").to_string()
}

/// The editor's run of recipe `name`, as its panel asks it.
async fn run_recipe(s: &Server, p: Value) -> (StatusCode, Value) {
    let (unbounded, writes) = (p["unbounded"] == true, p["writes"] == true);
    let statement = p["statement"].as_u64().unwrap_or(0) as usize;
    told(s.run_recipe(&dev(s), &text_of(&p, "project"), &text_of(&p, "name"), unbounded, writes, statement).await)
}

/// The console's run, as its panel asks it.
async fn run_console(s: &Server, p: Value) -> (StatusCode, Value) {
    told(s.run_console("", &text_of(&p, "project"), &text_of(&p, "connection"), &text_of(&p, "sql"), p["unbounded"] == true, p["writes"] == true).await)
}

/// A server on a DSS answering `payload` as the recipe's text, every query
/// through DSS kept in `via`.
async fn recipe_server(payload: &str, db_type: &str, via: Sent) -> Server {
    live_with(config_for(&query_dss(payload, db_type, via).await))
}

// data_test.go: a recipe's query, run from the editor.

#[tokio::test]
async fn a_recipe_runs_with_its_variables_substituted_and_bounded() {
    let via = Sent::default();
    let s = recipe_server("SELECT n FROM SRC WHERE d <= '${d}'", "Snowflake", via.clone()).await;
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r"})).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert!(resp["rows"].as_array().map_or(0, Vec::len) == 2 && resp["target"]["connection"] == "wh", "resp = {resp}");
    let sent = sent(&via);
    assert!(sent.len() == 1 && sent[0].contains("'2026-06-30'") && sent[0].contains("LIMIT"), "sent = {sent:?}");
}

#[tokio::test]
async fn a_recipe_with_an_unknown_variable_is_not_run() {
    let via = Sent::default();
    let s = recipe_server("SELECT n FROM SRC WHERE d <= '${inconnue}'", "Snowflake", via.clone()).await;
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r"})).await;
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && sent(&via).is_empty() && resp.to_string().contains("inconnue"), "status {status}: {resp}");
}

#[tokio::test]
async fn a_query_that_would_run_whole_is_asked_about_first() {
    let via = Sent::default();
    let s = recipe_server("SELECT n FROM SRC", "SomeWarehouse", via.clone()).await;
    let (_, resp) = run_recipe(&s, json!({"project": "P", "name": "r"})).await;
    assert!(resp["needsConfirm"] == true && sent(&via).is_empty() && resp["why"].as_str().is_some_and(|w| !w.is_empty()), "first press ran something: {resp}");
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r", "unbounded": true})).await;
    assert!(status == StatusCode::OK && sent(&via).len() == 1 && resp["sent"]["bounded"] == false, "second press: status {status}: {resp}");
}

#[tokio::test]
async fn without_a_direct_read_several_statements_are_listed_and_the_chosen_one_runs() {
    let via = Sent::default();
    let s = recipe_server("SET x = 1;\nSELECT n FROM SRC;\nSELECT m FROM SRC;", "Snowflake", via.clone()).await;
    let (_, resp) = run_recipe(&s, json!({"project": "P", "name": "r"})).await;
    let st = resp["statements"].as_array().cloned().unwrap_or_default();
    assert!(
        resp["why"].as_str().is_some_and(|w| !w.is_empty()) && st.len() == 3 && st[0]["read"] != true && st[2]["read"] == true && sent(&via).is_empty(),
        "nothing should run before the choice: {resp}"
    );
    let (status, _) = run_recipe(&s, json!({"project": "P", "name": "r", "statement": 3})).await;
    let got = sent(&via);
    assert!(status == StatusCode::OK && got.len() == 1 && got[0].contains("SELECT m FROM SRC"), "status {status} sent {got:?}");
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r", "statement": 1})).await;
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && sent(&via).len() == 1, "a SET must not run: {status} {resp}");
}

#[tokio::test]
async fn several_statements_run_in_one_request_when_the_connection_is_read_directly() {
    let (via, direct) = (Sent::default(), Sent::default());
    let s = recipe_server("SET x = 1;\nCREATE TEMP TABLE tmp AS SELECT 1 AS n;\nSELECT n FROM tmp;", "Snowflake", via.clone()).await;
    route_wh(&s, Arc::new(ScriptRunner(direct.clone())));
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r"})).await;
    let got = sent(&direct);
    assert!(
        status == StatusCode::OK && got.len() == 1 && sent(&via).is_empty() && resp["steps"].as_array().map_or(0, Vec::len) == 3,
        "status {status}, sent {got:?}, via DSS {:?}: {resp}",
        sent(&via)
    );
    assert!(
        got[0].starts_with("SET x = 1;\nCREATE TEMP TABLE tmp AS SELECT 1 AS n;\nSELECT * FROM (") && got[0].ends_with("LIMIT 101"),
        "one request, in order, the last limited: {:?}",
        got[0]
    );
}

#[tokio::test]
async fn a_script_that_writes_asks_first_and_then_runs_as_written() {
    let (via, direct) = (Sent::default(), Sent::default());
    let s = recipe_server("DELETE FROM src;\nSELECT n FROM SRC;", "Snowflake", via).await;
    route_wh(&s, Arc::new(ScriptRunner(direct.clone())));
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r"})).await;
    let w = resp["willWrite"].as_array().cloned().unwrap_or_default();
    assert!(status == StatusCode::OK && sent(&direct).is_empty() && w.len() == 1 && w[0]["index"] == 1, "the first press must only say what would be written: {resp}");
    let (status, resp) = run_recipe(&s, json!({"project": "P", "name": "r", "writes": true})).await;
    let got = sent(&direct);
    assert!(status == StatusCode::OK && got.len() == 1 && resp["wrote"] == true && got[0].starts_with("DELETE FROM src;"), "the second press runs it: {got:?} {resp}");
}

// console_test.go: the console's text, run on Snowflake directly.

fn snowflake(connections: &[&str]) -> Snowflake {
    Snowflake {
        account: "acme-prod".into(),
        role: "ANALYST".into(),
        warehouse: "WH".into(),
        connections: connections.iter().map(|c| c.to_string()).collect(),
        token: "pat".into(),
        ..Default::default()
    }
}

/// `consoleServer`: a server whose Snowflake reads connection wh directly,
/// through a runner keeping what it is sent; any other connection goes through
/// DSS, which keeps its queries in `via`.
async fn console_server(role: Role, direct: Sent, via: Sent) -> Server {
    let mut cfg = config_for(&query_dss("SELECT 1", "Snowflake", via).await);
    cfg.instances[0].role = role;
    cfg.snowflake = snowflake(&["wh"]);
    let s = live_with(cfg);
    route_wh(&s, Arc::new(ScriptRunner(direct)));
    s
}

/// What the console says of itself, for a project and a connection or none.
async fn console(s: &Server, project: &str, connection: &str) -> Value {
    val(&s.console("", project, connection).await.unwrap_or_else(|e| panic!("{e}")))
}

/// The table the console offers for one of P's datasets.
async fn table(s: &Server, name: &str) -> (StatusCode, Value) {
    match s.console_table("", "P", name).await {
        Ok(t) => (StatusCode::OK, val(&t)),
        Err((status, e)) => (status, val(&e)),
    }
}

/// The settings as `edit` leaves them, every client built again.
fn reconfigure(s: &Server, edit: impl FnOnce(&mut Snowflake)) {
    let mut c = s.cfg.lock().unwrap();
    edit(&mut c.cfg.snowflake);
    c.clients.clear();
}

#[tokio::test]
async fn the_console_says_what_is_missing_instead_of_being_there() {
    let s = live_with(config_for("http://unused.invalid"));
    let why = |v: &Value| v["why"].as_str().unwrap_or("").to_string();
    let v = console(&s, "", "").await;
    assert!(v["ready"] == false && why(&v).contains("compte"), "no account: {v}");
    reconfigure(&s, |sf| sf.account = "acme".into());
    let v = console(&s, "", "").await;
    assert!(v["ready"] == false && why(&v).contains("connexion"), "no connection: {v}");
    if std::env::var("LEGATO_SNOWFLAKE_TOKEN").is_err() {
        reconfigure(&s, |sf| sf.connections = vec!["wh".into()]);
        let v = console(&s, "", "").await;
        assert!(v["ready"] == false && why(&v).contains("jeton"), "no token: {v}");
    }
}

#[tokio::test]
async fn the_console_knows_who_runs_and_which_tables_it_can_complete() {
    let s = console_server(Role::design(), Sent::default(), Sent::default()).await;
    // Asked without a project it reads nothing from DSS.
    let bare = console(&s, "", "").await;
    assert!(
        bare["ready"] == true && bare["connection"] == "wh" && bare["role"] == "ANALYST" && bare["account"] == "acme-prod" && bare.get("inputs").is_none(),
        "bare: {bare}"
    );
    let v = console(&s, "P", "WH").await;
    let inputs = v["inputs"].as_array().cloned().unwrap_or_default();
    assert!(v["connection"] == "wh" && inputs.len() == 2 && inputs[0]["dataset"] == "out" && inputs[1]["table"] == r#""SRC""#, "with a project: {v}");
    let known = v["known"].as_array().is_some_and(|k| k.iter().any(|v| v["name"] == "d"));
    assert!(known, "the project's variables are offered after ${{: {}", v["known"]);
}

#[tokio::test]
async fn the_console_runs_a_read_with_its_variables_and_the_limit() {
    let (direct, via) = (Sent::default(), Sent::default());
    let s = console_server(Role::design(), direct.clone(), via.clone()).await;
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": "SELECT n FROM src WHERE d <= '${d}'"})).await;
    let got = sent(&direct);
    assert!(status == StatusCode::OK && got.len() == 1 && sent(&via).is_empty() && resp.get("rows").is_some(), "status {status} sent {got:?}: {resp}");
    assert!(got[0].contains("'2026-06-30'") && got[0].ends_with("LIMIT 101"), "variables replaced and the read limited: {:?}", got[0]);
}

#[tokio::test]
async fn the_console_runs_the_catalogue_without_asking_and_without_wrapping() {
    let direct = Sent::default();
    let s = console_server(Role::design(), direct.clone(), Sent::default()).await;
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": "SHOW TABLES IN SCHEMA ANALYTICS.PUBLIC"})).await;
    let got = sent(&direct);
    assert!(status == StatusCode::OK && got.len() == 1 && resp.get("willWrite").is_none() && resp.get("needsConfirm").is_none(), "status {status} sent {got:?}: {resp}");
    assert_eq!(got[0], "SHOW TABLES IN SCHEMA ANALYTICS.PUBLIC", "a SHOW cannot be a subquery, it is sent as typed");
}

#[tokio::test]
async fn the_console_names_a_write_before_sending_and_sends_it_when_asked_again() {
    let direct = Sent::default();
    let s = console_server(Role::design(), direct.clone(), Sent::default()).await;
    let ask = json!({"project": "P", "connection": "wh", "sql": "DELETE FROM src WHERE n = 1"});
    let (status, resp) = run_console(&s, ask.clone()).await;
    assert!(
        status == StatusCode::OK && sent(&direct).is_empty() && resp["willWrite"].as_array().map_or(0, Vec::len) == 1,
        "the first press only says what it would do: {resp}"
    );
    let mut again = ask;
    again["writes"] = json!(true);
    let (status, resp) = run_console(&s, again).await;
    let got = sent(&direct);
    assert!(status == StatusCode::OK && got.len() == 1 && resp["wrote"] == true && got[0] == "DELETE FROM src WHERE n = 1", "the second runs it as written: {got:?} {resp}");
}

#[tokio::test]
async fn the_console_does_not_write_from_an_instance_kept_read_only() {
    let direct = Sent::default();
    let s = console_server(Role::automation(), direct.clone(), Sent::default()).await;
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": "DROP TABLE src", "writes": true})).await;
    assert!(status == StatusCode::FORBIDDEN && sent(&direct).is_empty() && resp.to_string().contains("lecture seule"), "status {status}: {resp}");
    // A read is not a write, wherever it comes from.
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": "SELECT n FROM src"})).await;
    assert!(status == StatusCode::OK && sent(&direct).len() == 1, "a read from a read-only instance: status {status}: {resp}");
}

#[tokio::test]
async fn the_console_refuses_a_connection_that_is_not_read_directly() {
    let (direct, via) = (Sent::default(), Sent::default());
    let s = console_server(Role::design(), direct.clone(), via.clone()).await;
    let none_sent = || sent(&direct).is_empty() && sent(&via).is_empty();
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "other", "sql": "SELECT 1"})).await;
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && none_sent() && resp.to_string().contains("other"), "status {status}: {resp}");
    let (status, _) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": "  \n "})).await;
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && none_sent(), "an empty text is not sent: status {status}");
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": "SELECT '${inconnue}'"})).await;
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && none_sent() && resp.to_string().contains("inconnue"), "an unknown variable is not sent: {status} {resp}");
}

#[tokio::test]
async fn the_console_gives_a_datasets_table_and_refuses_what_it_cannot_name() {
    let s = console_server(Role::design(), Sent::default(), Sent::default()).await;
    let (status, v) = table(&s, "src").await;
    assert!(status == StatusCode::OK && v["connection"] == "wh" && v["sql"] == "SELECT *\nFROM \"SRC\"", "status {status}: {v}");
    let (status, v) = table(&s, "inconnu").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "a dataset that cannot be read has no table: {v}");
    // Not read directly: the same dataset on another connection.
    reconfigure(&s, |sf| sf.connections = vec!["autre".into()]);
    let (status, v) = table(&s, "src").await;
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && v.to_string().contains("wh"), "status {status}: {v}");
}

#[tokio::test]
async fn a_failed_run_says_where_in_the_typed_text_the_error_is() {
    let s = console_server(Role::design(), Sent::default(), Sent::default()).await;
    route_wh(&s, Arc::new(FailingRunner("FORM")));
    let typed = "-- ventes\nSELECT n\nFORM src WHERE d <= '${d}'";
    let (status, resp) = run_console(&s, json!({"project": "P", "connection": "wh", "sql": typed})).await;
    let marks = resp["place"]["marks"].as_array().cloned().unwrap_or_default();
    assert!(status == StatusCode::BAD_GATEWAY && marks.len() == 1, "status {status}: {resp}");
    let (from, to) = (marks[0]["from"].as_u64().unwrap() as usize, marks[0]["to"].as_u64().unwrap() as usize);
    assert!(&typed[from..to] == "FORM" && marks[0]["line"] == 3, "mark {} in {typed:?}", marks[0]);
}
