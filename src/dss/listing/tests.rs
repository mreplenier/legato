//! listing_test.go, ported: one dataset listing per project, read once and
//! shared, forgotten by a write or a reload, never kept when it failed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use serde_json::Value;

use super::*;
use crate::dss::fake::{body, client};
use crate::dss::fresh;

/// How many dataset listings each project was asked for.
type Hits = Arc<Mutex<HashMap<String, Arc<AtomicUsize>>>>;

fn hits(h: &Hits, project: &str) -> usize {
    h.lock().unwrap().get(project).map_or(0, |n| n.load(Ordering::SeqCst))
}

/// `listingServer`: counts the dataset listings asked of it, per project, each
/// taking `delay`. BROKEN's first listing fails.
async fn listing_server(delay: Duration) -> (Client, Hits) {
    let h: Hits = Default::default();
    let seen = h.clone();
    let c = client(Arc::new(move |m, path, _| {
        let rest = path.trim_start_matches("/public/api/projects/");
        let (project, tail) = rest.split_once('/').unwrap_or((rest, ""));
        if *m == Method::GET && tail == "datasets/" {
            let n = seen.lock().unwrap().entry(project.to_string()).or_default().clone();
            let n = n.fetch_add(1, Ordering::SeqCst) + 1;
            // The fake answers synchronously: a blocking wait, its thread's
            // queued tasks handed to another meanwhile (only with a delay: the
            // tests without one run on a single thread).
            if !delay.is_zero() {
                tokio::task::block_in_place(|| std::thread::sleep(delay));
            }
            if project == "BROKEN" && n == 1 {
                return (StatusCode::BAD_REQUEST, r#"{"message":"boom"}"#).into_response();
            }
            return body(r#"[{"name":"clients","type":"PostgreSQL","params":{"connection":"pg"}}]"#);
        }
        body("{}")
    }))
    .await;
    (c, h)
}

/// The flow, the column index, a panel: all within the minute, one listing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_dataset_listing_is_read_once_and_shared() {
    let (c, h) = listing_server(Duration::from_millis(30)).await;
    let readers: Vec<_> = (0..5).map(|_| c.list_datasets("P")).collect();
    for got in futures::future::join_all(readers).await {
        got.unwrap();
    }
    c.project_connections("P").await.unwrap();
    assert_eq!(hits(&h, "P"), 1, "listings read");
}

/// A creation copies a definition and strips it: what one reader does to its
/// copy must not reach the next.
#[tokio::test]
async fn each_reader_gets_its_own_copy_of_the_listing() {
    let (c, _) = listing_server(Duration::ZERO).await;
    let mut first = c.list_datasets("P").await.unwrap();
    first[0].remove("params");
    first[0].insert("name".into(), "changed".into());
    let second = c.list_datasets("P").await.unwrap();
    assert!(second[0]["name"] == "clients" && second[0].contains_key("params"), "second reader sees {:?}", second[0]);
}

/// Whatever this client writes to a project, the next reader sees the project
/// after it — and only that project pays for it.
#[tokio::test]
async fn a_write_forgets_its_projects_listing() {
    let (c, h) = listing_server(Duration::ZERO).await;
    c.list_datasets("P").await.unwrap();
    c.list_datasets("Q").await.unwrap();
    c.put::<Value>("/projects/P/datasets/clients", &[], &serde_json::json!({})).await.unwrap();
    c.list_datasets("P").await.unwrap();
    c.list_datasets("Q").await.unwrap();
    assert!(hits(&h, "P") == 2 && hits(&h, "Q") == 1, "P read {} times, Q {}, want 2 and 1", hits(&h, "P"), hits(&h, "Q"));
}

/// A reload is how someone says the project changed in DSS's own interface,
/// where this client saw no write.
#[tokio::test]
async fn a_fresh_read_reads_the_listing_again() {
    let (c, h) = listing_server(Duration::ZERO).await;
    c.list_datasets("P").await.unwrap();
    fresh(c.list_datasets("P")).await.unwrap();
    c.list_datasets("P").await.unwrap();
    assert_eq!(hits(&h, "P"), 2, "listings read");
}

/// A failure is answered to whoever was waiting on it and not kept: the next
/// reader tries again.
#[tokio::test]
async fn a_failed_listing_is_not_kept() {
    let (c, h) = listing_server(Duration::ZERO).await;
    assert!(c.list_datasets("BROKEN").await.is_err(), "want the first listing's error");
    c.list_datasets("BROKEN").await.expect("second listing");
    assert_eq!(hits(&h, "BROKEN"), 2, "listings read");
}

/// The reader that started the read leaving must not fail those waiting on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_leaving_does_not_fail_the_others() {
    let (c, h) = listing_server(Duration::from_millis(50)).await;
    let left = tokio::time::timeout(Duration::from_millis(10), c.list_datasets("P")).await;
    assert!(left.is_err(), "the reader that left should see its own cancellation");
    c.list_datasets("P").await.expect("a reader waiting on the same read");
    assert_eq!(hits(&h, "P"), 1, "listings read");
}

/// The flow's summaries keep what it reads of a definition and nothing else,
/// from the same shared listing as the whole definitions.
#[tokio::test]
async fn a_summary_keeps_only_what_the_flow_reads() {
    let c = client(Arc::new(|_, _, _| {
        body(r#"[{"name":"a","type":"Snowflake","managed":true,"params":{"connection":"snow","table":"A"},"schema":{"columns":[{"name":"id"}]},
                  "checks":[{"x":1}],"metrics":{"probes":[]},"flowOptions":{"rebuildBehavior":"NORMAL"},"tags":["t"]}]"#)
    }))
    .await;
    let got = c.list_dataset_summaries("P").await.unwrap();
    let keys: Vec<&str> = got[0].keys().map(String::as_str).collect();
    assert_eq!(keys, ["name", "type", "managed", "params", "schema", "tags"]);
    assert_eq!(got[0]["params"]["table"], "A");
    assert!(c.list_datasets("P").await.unwrap()[0].contains_key("flowOptions"), "the whole definitions lost a field");
}
