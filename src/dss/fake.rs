//! A fake DSS for the tests, over a real socket: what `answer` says to each
//! request, on a port of its own (Go's httptest.NewServer).

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::Request;
use axum::http::Method;
use axum::response::{IntoResponse, Response};

use super::{Client, Options};
use crate::config::{Instance, Role};

pub(crate) type Fake = Arc<dyn Fn(&Method, &str, &str) -> Response + Send + Sync>;

/// A fake that also reads the query: method, path, query, body.
pub(crate) type FakeQ = Arc<dyn Fn(&Method, &str, &HashMap<String, String>, &str) -> Response + Send + Sync>;

/// A DSS answering what `answer` says; its base URL.
pub(crate) async fn fake_dss(answer: Fake) -> String {
    fake_dss_q(Arc::new(move |m, path, _, raw| answer(m, path, raw))).await
}

pub(crate) async fn fake_dss_q(answer: FakeQ) -> String {
    let app = Router::new().fallback(move |req: Request| {
        let answer = answer.clone();
        async move {
            let (parts, body) = req.into_parts();
            let raw = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
            let q = url::form_urlencoded::parse(parts.uri.query().unwrap_or("").as_bytes()).into_owned().collect();
            answer(&parts.method, parts.uri.path(), &q, &String::from_utf8_lossy(&raw))
        }
    });
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ln, app).await.unwrap() });
    url
}

pub(crate) fn body(s: &str) -> Response {
    s.to_string().into_response()
}

/// `newTestClient`: a client of the design instance `test` on a fake DSS.
pub(crate) async fn client(answer: Fake) -> Client {
    let url = fake_dss(answer).await;
    Client::new(Instance { name: "test".into(), url, role: Role::design(), api_key: "test-key".into(), ..Default::default() }, Options::default()).unwrap()
}

/// `newTestClient` over a fake that also reads the query.
pub(crate) async fn client_q(answer: FakeQ) -> Client {
    let url = fake_dss_q(answer).await;
    Client::new(Instance { name: "test".into(), url, role: Role::design(), api_key: "test-key".into(), ..Default::default() }, Options::default()).unwrap()
}

/// `fieldList`: a dataset's address as `key=value` pairs, in order.
pub(crate) fn field_list(fields: &[super::datasets::DatasetField]) -> String {
    fields.iter().map(|f| format!("{}={}", f.key, f.value)).collect::<Vec<_>>().join(" ")
}

/// delete_test.go's flow: clients → compute_scores → scores →
/// compute_rapport → rapport, compute_rapport also reading quittances.
pub(crate) const REMOVAL_FLOW: &str = r#"{"nodes":{
 "clients":{"ref":"clients","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["compute_scores"]},
 "compute_scores":{"ref":"compute_scores","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["clients"],"successors":["scores"]},
 "scores":{"ref":"scores","type":"COMPUTABLE_DATASET","predecessors":["compute_scores"],"successors":["compute_rapport"]},
 "quittances":{"ref":"quittances","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["compute_rapport"]},
 "compute_rapport":{"ref":"compute_rapport","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["scores","quittances"],"successors":["rapport"]},
 "rapport":{"ref":"rapport","type":"COMPUTABLE_DATASET","predecessors":["compute_rapport"],"successors":[]}
}}"#;

pub(crate) const REMOVAL_DATASETS: &str = r#"[
 {"name":"clients","type":"PostgreSQL","managed":false,
  "params":{"connection":"pg_src","schema":"public","table":"clients"}},
 {"name":"scores","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"SCORES"}},
 {"name":"quittances","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"QUITTANCES"}},
 {"name":"rapport","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"RAPPORT"}}
]"#;

/// create_test.go's project: two datasets on the warehouse and one on a source
/// system, the shape every question about a new object is asked against.
pub(crate) const PROJECT_DATASETS: &str = r#"[
 {"name":"clients","projectKey":"P","type":"PostgreSQL","managed":false,
  "params":{"connection":"pg_src","schema":"public","table":"clients","mode":"table"},
  "schema":{"columns":[{"name":"client_id","type":"bigint"},{"name":"nom","type":"string"}]}},
 {"name":"kpi_agence","projectKey":"P","type":"Snowflake","managed":true,
  "shortDesc":"Les KPI","tags":["socle"],
  "params":{"connection":"snowflake_prod","catalog":"ANALYTICS","schema":"DKU","table":"KPI_AGENCE","mode":"table"},
  "schema":{"columns":[{"name":"client_id","type":"bigint"},{"name":"ca","type":"double"}]},
  "partitioning":{"dimensions":[{"name":"date"}]},
  "versionTag":{"versionNumber":7},
  "metrics":{"probes":[{"type":"records"}]},
  "flowOptions":{"virtualizable":false}},
 {"name":"contrats","projectKey":"P","type":"Snowflake","managed":true,
  "params":{"connection":"snowflake_prod","catalog":"ANALYTICS","schema":"DKU","table":"CONTRATS","mode":"table"},
  "schema":{"columns":[{"name":"client_id","type":"bigint"},{"name":"prime","type":"double"}]}}
]"#;
