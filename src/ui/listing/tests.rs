//! The server's listing_test.go, ported: the projects read ahead at start
//! answer the first request only, and never with a failure.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::http::StatusCode;
use axum::response::IntoResponse;

use crate::dss::fake::{body, fake_dss};
use crate::ui::Server;
use crate::ui::tests::{call, config_for, live_with};

/// The read ahead serving starts, in a task of its own, once it has started.
async fn read_ahead(s: &Server) -> Arc<super::Early> {
    for _ in 0..200 {
        if let Some(e) = s.lists.0.lock().unwrap().get("dev").cloned() {
            return e;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("no read ahead started");
}

/// The listing read at start is the first request's answer, and only the
/// first's: the next asks the instance again, since the page asking means it
/// wants to know now.
#[tokio::test]
async fn the_listing_read_ahead_serves_the_first_request_only() {
    let reads = Arc::new(AtomicUsize::new(0));
    let r = reads.clone();
    let dss = fake_dss(Arc::new(move |_, path, _| {
        if path.ends_with("/auth/info") {
            body(r#"{"authIdentifier":"me"}"#)
        } else if path.ends_with("/projects/") {
            let n = r.fetch_add(1, Ordering::SeqCst) + 1;
            body(&format!(r#"[{{"projectKey":"P{n}"}}]"#))
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live_with(config_for(&dss)).await;
    read_ahead(&s).await;
    let (_, first) = call(&s, &url, axum::http::Method::GET, "/api/projects", None).await;
    assert!(first.contains(r#""P1""#) && reads.load(Ordering::SeqCst) == 1, "first request read again ({} reads): {first}", reads.load(Ordering::SeqCst));
    let (_, second) = call(&s, &url, axum::http::Method::GET, "/api/projects", None).await;
    assert!(second.contains(r#""P2""#), "second request was served the early listing: {second}");
}

/// A read ahead that failed is not the page's answer: its own request reads
/// again, so a failure it shows is one that happened when it asked.
#[tokio::test]
async fn a_failed_read_ahead_is_read_again() {
    let fail = Arc::new(AtomicBool::new(true));
    let f = fail.clone();
    let dss = fake_dss(Arc::new(move |_, path, _| {
        if path.ends_with("/projects/") {
            if f.load(Ordering::SeqCst) {
                return (StatusCode::SERVICE_UNAVAILABLE, "down").into_response();
            }
            body(r#"[{"projectKey":"P"}]"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live_with(config_for(&dss)).await;
    let early = read_ahead(&s).await;
    early.done.wait().await;
    fail.store(false, Ordering::SeqCst);
    let (status, text) = call(&s, &url, axum::http::Method::GET, "/api/projects", None).await;
    assert!(status == StatusCode::OK && text.contains(r#""P""#), "status {status}: {text}");
}
