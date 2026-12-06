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
