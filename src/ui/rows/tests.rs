//! The server's datafilter_test.go, ported: a dataset's rows read through a
//! filter written here, from its database when it can be asked, and two
//! instances' rows compared by key.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_json::Value;

use super::*;
use crate::config::{Config, Instance, Role, Snowflake};
use crate::dss::fake::{body, fake_dss, fake_dss_q};
use crate::ui::tests::{config_for, get, live_with};

/// `dataDSS`: one dataset, d, with a schema, and its rows — filtered by the one
/// formula it knows, the way a DSS that applies the parameter does. The
/// formula it was sent is kept.
async fn data_dss(sent: Arc<Mutex<Option<String>>>) -> String {
    fake_dss_q(Arc::new(move |_, path, q, _| {
        if path.ends_with("/datasets/d/data/") {
            let f = q.get("filter").cloned().unwrap_or_default();
            let applied = f == r#"strval("statut") == "ACTIF""#;
            *sent.lock().unwrap() = Some(f);
            body(if applied { "statut\tmontant\nACTIF\t3\n" } else { "statut\tmontant\nACTIF\t3\nRESILIE\t10\n" })
        } else if path.ends_with("/datasets/d") {
            body(
                r#"{"name":"d","type":"PostgreSQL","params":{"connection":"pg","table":"D"},
                  "schema":{"columns":[{"name":"statut","type":"string"},{"name":"montant","type":"double"}]}}"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await
}

/// `dataURL`: a list of terms is the filter alone; anything else is the spec.
fn data_url(filter: &str) -> String {
    let spec = if filter.starts_with('[') { format!(r#"{{"filter":{filter}}}"#) } else { filter.to_string() };
    format!("/api/dataset/data?instance=dev&project=P&name=d&spec={}", url::form_urlencoded::byte_serialize(spec.as_bytes()).collect::<String>())
}

/// The page sends terms; the formula is written here and goes to DSS, and the
/// rows come back with what each column offers to filter with.
#[tokio::test]
async fn the_rows_are_read_through_a_filter_written_here() {
    let sent = Arc::new(Mutex::new(None));
    let (s, url) = live_with(config_for(&data_dss(sent.clone()).await)).await;
    let (status, got) = get(&s, &url, &data_url(r#"[{"column":"statut","op":"eq","value":"ACTIF"}]"#)).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    let sent = sent.lock().unwrap().clone().unwrap_or_default();
    assert!(
        sent == r#"strval("statut") == "ACTIF""# && got["rows"].as_array().map_or(0, Vec::len) == 1 && got["filter"].is_object() && got["filter"].get("ignored").is_none(),
        "sent {sent:?}, got {got}"
    );
    let n = |k: &str| got[k].as_array().map_or(0, Vec::len);
    assert!(got["operators"]["num"].as_array().is_some_and(|o| !o.is_empty()) && n("profiles") == 2 && n("orders") == 2, "operators={} profiles={} orders={}", got["operators"], n("profiles"), n("orders"));
}

/// A term that does not fit the schema never reaches DSS.
#[tokio::test]
async fn a_filter_that_does_not_fit_is_refused_before_dss() {
    let sent = Arc::new(Mutex::new(None));
    let (s, url) = live_with(config_for(&data_dss(sent.clone()).await)).await;
    for f in [r#"[{"column":"montant","op":"gt","value":"beaucoup"}]"#, r#"[{"column":"absente","op":"eq","value":"x"}]"#, "pas du json"] {
        let (status, _) = get(&s, &url, &data_url(f)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{f}");
    }
    assert_eq!(*sent.lock().unwrap(), None, "DSS was asked");
}

/// `tableDSS`: a Snowflake dataset whose filtered reads go to the query API;
/// what was sent is kept, and the rows are whatever the query returns.
async fn table_dss(sent: Arc<Mutex<Vec<String>>>) -> String {
    fake_dss(Arc::new(move |_, path, raw| {
        if path.ends_with("/variables/") {
            body(r#"{"standard":{},"local":{}}"#)
        } else if path.ends_with("/datasets/d/data/") {
            body("statut\tmontant\nACTIF\t3\n")
        } else if path.ends_with("/datasets/d") {
            body(
                r#"{"name":"d","type":"Snowflake","params":{"connection":"sf","schema":"S","table":"D"},
                  "schema":{"columns":[{"name":"statut","type":"string"},{"name":"montant","type":"double"}]}}"#,
            )
        } else if path == "/public/api/sql/queries/" {
            let q: Value = serde_json::from_str(raw).unwrap();
            sent.lock().unwrap().push(q["query"].as_str().unwrap_or("").to_string());
            body(r#"{"queryId":"q"}"#)
        } else if path == "/public/api/sql/queries/q/stream" {
            let counting = sent.lock().unwrap().last().is_some_and(|q| q.contains("COUNT(*)"));
            body(if counting { "app_lignes\n42\n" } else { "statut\tmontant\nACTIF\t10\nACTIF\t3\n" })
        } else if path == "/public/api/sql/queries/q/finish-streaming" {
            body("{}")
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await
}

/// A filter and an order on a table go to its database, and the answer says so.
#[tokio::test]
async fn a_filtered_read_of_a_table_goes_to_its_database() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (s, url) = live_with(config_for(&table_dss(sent.clone()).await)).await;
    let (status, got) = get(&s, &url, &data_url(r#"{"filter":[{"column":"statut","op":"eq","value":"ACTIF"}],"sort":{"column":"montant","desc":true}}"#)).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    let q = sent.lock().unwrap().clone();
    assert!(
        got["source"]["kind"] == "sql" && got["sorted"].is_object() && got["queryable"] == true && q.len() == 1 && q[0].contains(r#"WHERE "statut" = 'ACTIF'"#) && q[0].contains(r#""montant" DESC"#),
        "source {} sorted {} sent {q:?}",
        got["source"],
        got["sorted"]
    );
    let (status, n) = get(&s, &url, "/api/dataset/count?instance=dev&project=P&name=d").await;
    assert!(status == StatusCode::OK && n["count"] == 42, "count {status}: {n}");
}

/// When the database cannot be asked, the read goes through DSS and says why.
#[tokio::test]
async fn a_read_the_database_refuses_falls_back_to_dss() {
    let (s, url) = live_with(config_for(&data_dss(Default::default()).await)).await;
    let (status, got) = get(&s, &url, &data_url(r#"{"filter":[{"column":"statut","op":"eq","value":"ACTIF"}]}"#)).await;
    let src = &got["source"];
    assert!(status == StatusCode::OK && src["kind"] == "dss" && src["fallback"].as_str().is_some_and(|f| !f.is_empty()) && got["queryable"] != true, "{status} {src}");
    // A draw at random with a filter has no single meaning through DSS.
    let (status, _) = get(&s, &url, &data_url(r#"{"filter":[{"column":"statut","op":"eq","value":"ACTIF"}],"random":true}"#)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "random with a filter through DSS");
}

/// Two instances' rows are matched by key; a key read on one side only is
/// looked up on the other before it is called missing.
#[tokio::test]
async fn rows_are_compared_across_instances_and_looked_up() {
    let serve = |rows: HashMap<&'static str, &'static str>| {
        fake_dss_q(Arc::new(move |_, path, q, _| {
            if path.ends_with("/variables/") {
                body(r#"{"standard":{},"local":{}}"#)
            } else if path.ends_with("/datasets/d/data/") {
                let filter = q.get("filter").cloned().unwrap_or_default();
                let mut out = "id\tv\n".to_string();
                for id in ["1", "2", "3", "4"] {
                    if let Some(v) = rows.get(id).filter(|_| filter.is_empty() || filter.contains(&format!("== {id}"))) {
                        out += &format!("{id}\t{v}\n");
                    }
                }
                body(&out)
            } else if path.ends_with("/datasets/d") {
                body(
                    r#"{"name":"d","type":"Filesystem","params":{"connection":"fs","path":"/d"},
                      "schema":{"columns":[{"name":"id","type":"bigint"},{"name":"v","type":"string"}]}}"#,
                )
            } else {
                StatusCode::NOT_FOUND.into_response()
            }
        }))
    };
    let dev = serve(HashMap::from([("1", "a"), ("2", "b"), ("3", "c")])).await;
    let prod = serve(HashMap::from([("1", "a"), ("2", "B"), ("4", "d")])).await;
    let inst = |name: &str, url: String, role| Instance { name: name.into(), url, role, api_key: "k".into(), ..Default::default() };
    let cfg = Config { default_instance: "dev".into(), instances: vec![inst("dev", dev, Role::design()), inst("prod", prod, Role::automation())], ..Default::default() };
    let (s, url) = live_with(cfg).await;
    let (status, got) = get(&s, &url, "/api/diff/data?instance=dev&project=P&name=d&against=prod").await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert!(
        got["key"] == "id" && got["same"] == 1 && got["changed"] == 1 && got["hereOnly"] == 1 && got["thereOnly"] == 1 && got["unknown"] == 0,
        "{got}"
    );
}

/// A read that goes through DSS although direct reads are set up says why,
/// with no filter asked: the first rows of a connection left out of the
/// settings are the case nobody notices.
#[tokio::test]
async fn a_dss_read_says_why_it_was_not_direct() {
    let mut cfg = config_for(&table_dss(Default::default()).await);
    cfg.snowflake = Snowflake { account: "acme".into(), connections: vec!["autre".into()], token: "pat".into(), ..Default::default() };
    let (s, url) = live_with(cfg).await;
    let (status, got) = get(&s, &url, &data_url("")).await;
    let src = &got["source"];
    assert!(status == StatusCode::OK && src["kind"] == "dss" && src["why"].as_str().is_some_and(|w| w.contains("sf")), "{status} {src}");
}

// The Rust's own case before the port.

// The other side's lookups come back in its own column order, and are
// compared in this side's.
#[test]
fn rows_read_under_one_header_take_another_ones_order() {
    let from = ["b".to_string(), "a".to_string()];
    let to = ["a".to_string(), "b".to_string(), "c".to_string()];
    let rows = vec![vec!["2".to_string(), "1".to_string()], vec!["4".to_string()]];
    assert_eq!(reorder(&from, rows, &to), vec![vec!["1", "2", ""], vec!["", "4", ""]]);
}
