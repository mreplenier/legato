//! The server's details_test.go, ported: what the inspector shows of each
//! object, read with the flow or once for the whole project, and the indicator
//! of those readings.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_json::{Value, json};

use crate::dss::fake::{Fake, body, fake_dss};
use crate::ui::loading::{Progress, details_label};
use crate::ui::tests::{config_for, get, live_with};

const THREE: &str = r#"{"nodes":{
 "a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["r"]},
 "r":{"ref":"r","type":"RUNNABLE_RECIPE","predecessors":["a"],"successors":["b"]},
 "b":{"ref":"b","type":"COMPUTABLE_DATASET","predecessors":["r"],"successors":[]}}}"#;

/// `detailsDSS`: two datasets and a recipe between them. The listing carries
/// only a: b's definition has to be read on its own, the shape of an object
/// the listing does not hold. Metrics reads are counted.
fn details_dss(metrics: Arc<AtomicUsize>) -> Fake {
    Arc::new(move |_, path, _| {
        if path.ends_with("/flow/zones/") || path.ends_with("/recipes/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(THREE)
        } else if path.ends_with("/P/datasets/") {
            body(r#"[{"name":"a","type":"PostgreSQL","shortDesc":"Les clients","params":{"connection":"pg","schema":"dku","table":"A"}}]"#)
        } else if path.ends_with("/datasets/b") {
            body(r#"{"name":"b","type":"Filesystem","params":{"connection":"fs","path":"/data/b"}}"#)
        } else if path.ends_with("/metrics/last/NP") {
            metrics.fetch_add(1, Ordering::SeqCst);
            body(r#"{"metrics":[{"metric":{"id":"records:COUNT_RECORDS"},"lastValues":[{"value":"42"}]}]}"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

async fn details_server(metrics: Arc<AtomicUsize>) -> (crate::ui::Server, String) {
    live_with(config_for(&fake_dss(details_dss(metrics)).await)).await
}

/// The definition comes with the flow: selecting a dataset has nothing left
/// to ask for its address.
#[tokio::test]
async fn the_flow_carries_each_datasets_lines() {
    let (s, url) = details_server(Default::default()).await;
    let (status, flow) = get(&s, &url, "/api/flow?project=P&instance=dev").await;
    assert_eq!(status, StatusCode::OK, "{flow}");
    let a = flow["nodes"].as_array().and_then(|n| n.iter().find(|n| n["id"] == "a")).cloned().unwrap_or_default();
    let want = json!([
        {"label": "Connexion", "value": "pg"},
        {"label": "Table", "value": "dku.A"},
        {"label": "Description", "value": "Les clients", "kind": "prose"},
    ]);
    assert_eq!(a["details"], want, "a = {a}");
}

/// The metrics are read once for the project, started by the flow fetch, and
/// a second ask shares that reading instead of starting another.
#[tokio::test]
async fn details_are_read_once_for_the_whole_project() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (s, url) = details_server(hits.clone()).await;
    get(&s, &url, "/api/flow?project=P&instance=dev").await;
    let mut resp = Value::Null;
    for _ in 0..2 {
        let (status, v) = get(&s, &url, "/api/flow/details?project=P&instance=dev").await;
        assert_eq!(status, StatusCode::OK, "{v}");
        resp = v;
    }
    assert_eq!(hits.load(Ordering::SeqCst), 2, "metrics read, want once per dataset");
    let (a, b) = (&resp["nodes"]["a"], &resp["nodes"]["b"]);
    assert_eq!(a["metrics"]["records"], 42, "a = {a}");
    // a's lines came with the flow and are not repeated; b's could only be
    // read on their own, and are here.
    assert!(a.get("details").is_none(), "a's details repeated: {a}");
    assert!(b["details"].as_array().is_some_and(|d| d.len() == 2 && d[1]["value"] == "/data/b"), "b = {b}");
    assert!(resp["nodes"].get("r").is_none(), "a recipe has no metrics to read, and no history here");
}

/// The indicator reads the counters of the readings the flow fetch started,
/// and what could not be read is said rather than counted as done: this
/// instance has neither a build history nor a Git repository to give.
#[tokio::test]
async fn loading_says_how_far_each_reading_got() {
    let (s, url) = details_server(Default::default()).await;
    get(&s, &url, "/api/flow?project=P&instance=dev").await;
    get(&s, &url, "/api/flow/details?project=P&instance=dev").await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let tasks = loop {
        let (status, v) = get(&s, &url, "/api/flow/loading?project=P&instance=dev").await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let tasks = v["tasks"].as_array().cloned().unwrap_or_default();
        if !tasks.iter().any(|t| t["running"] == true) || std::time::Instant::now() > deadline {
            break tasks;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(tasks.len(), 2, "tasks = {tasks:?}");
    let (details, history) = (&tasks[0], &tasks[1]);
    assert!(
        details["id"] == "details" && details["running"] == false && details["done"] == 3 && details["total"] == 3 && details["failed"] == 1,
        "details = {details}, want 3/3 with the build history failed"
    );
    assert!(details["note"].as_str().unwrap_or("").contains("historique des builds"), "details note = {}", details["note"]);
    assert!(history["id"] == "history" && history["running"] == false && history["note"].as_str().unwrap_or("").contains("Git"), "history = {history}, want stopped on the repository");
}

/// A project nothing was started for has nothing to report, rather than
/// readings shown as waiting that nothing will fill.
#[tokio::test]
async fn loading_is_empty_before_the_flow() {
    let (s, url) = details_server(Default::default()).await;
    let (status, v) = get(&s, &url, "/api/flow/loading?project=P&instance=dev").await;
    assert!(status == StatusCode::OK && v["tasks"].as_array().is_none_or(Vec::is_empty), "status {status}, tasks {}", v["tasks"]);
}

/// A click on one object does not wait for the whole project: here b's
/// metrics never come while a is asked for, and a is answered anyway — read
/// once, not once by the click and again by the reading.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn one_object_is_answered_before_the_project() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let a_hits = Arc::new(AtomicUsize::new(0));
    let (g, hits) = (gate.clone(), a_hits.clone());
    let dss = fake_dss(Arc::new(move |_, path, _| {
        if path.ends_with("/flow/zones/") || path.ends_with("/recipes/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(THREE)
        } else if path.ends_with("/P/datasets/") {
            body(r#"[{"name":"a","type":"PostgreSQL"},{"name":"b","type":"PostgreSQL"}]"#)
        } else if path.ends_with("/datasets/b/metrics/last/NP") {
            // Held until released: the fake answers synchronously, so its
            // thread's queued tasks are handed off meanwhile.
            tokio::task::block_in_place(|| {
                let (lock, cv) = &*g;
                let mut open = lock.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
            });
            body(r#"{"metrics":[]}"#)
        } else if path.ends_with("/datasets/a/metrics/last/NP") {
            hits.fetch_add(1, Ordering::SeqCst);
            body(r#"{"metrics":[{"metric":{"id":"records:COUNT_RECORDS"},"lastValues":[{"value":"7"}]}]}"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let release = || {
        let (lock, cv) = &*gate;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    };
    let (s, url) = live_with(config_for(&dss)).await;
    get(&s, &url, "/api/flow?project=P&instance=dev").await;
    let one = tokio::time::timeout(Duration::from_secs(5), get(&s, &url, "/api/flow/details?project=P&instance=dev&object=a")).await;
    let Ok((_, resp)) = one else {
        release();
        panic!("one object waited for the whole project");
    };
    assert_eq!(resp["nodes"]["a"]["metrics"]["records"], 7, "a = {}", resp["nodes"]["a"]);
    assert!(resp["nodes"].get("b").is_none(), "the answer for a carried b");

    release();
    let (_, full) = get(&s, &url, "/api/flow/details?project=P&instance=dev").await;
    assert_eq!(full["nodes"]["a"]["metrics"]["records"], 7, "the project's answer lost a: {}", full["nodes"]["a"]);
    assert_eq!(a_hits.load(Ordering::SeqCst), 1, "a's metrics read, want once");
}

/// Readings that take turns in the background lane each count their own
/// turn: the history queued behind the metrics says so, and its clock does not
/// run while it waits.
#[test]
fn a_reading_queued_behind_another_does_not_count_its_wait() {
    let p = Progress::new();
    p.wait(details_label());
    std::thread::sleep(Duration::from_millis(150));
    let task = p.task("history", "Historique Git");
    assert!(task.waiting == details_label() && task.elapsed_ms <= 100, "while queued: {task:?}, want waiting on the metrics with the clock stopped");
    p.resume();
    std::thread::sleep(Duration::from_millis(30));
    p.finish();
    let task = p.task("history", "Historique Git");
    assert!(task.waiting.is_empty() && task.elapsed_ms >= 25 && task.elapsed_ms < 150, "after: {task:?}, want ~30 ms of reading and no wait");
}
