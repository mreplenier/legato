//! client_test.go, ported (its flow-adapter cases are in `flow`): how the
//! client speaks to DSS — the key, the paths, the errors, the retries, the
//! concurrency ceiling and the background lane.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse;
use base64::Engine;

use super::*;
use crate::config::{Instance, Role};
use crate::dss::fake::{body, client};
use crate::dss::projects::DuplicateOptions;

/// A client on `answer` with `opts`.
async fn client_with(answer: fake::Fake, opts: Options) -> Client {
    let url = fake::fake_dss(answer).await;
    Client::new(Instance { name: "test".into(), url, role: Role::design(), api_key: "test-key".into(), ..Default::default() }, opts).unwrap()
}

#[tokio::test]
async fn auth_uses_the_api_key_as_username_with_a_blank_password() {
    let got = Arc::new(Mutex::new(String::new()));
    let seen = got.clone();
    let app = axum::Router::new().fallback(move |req: axum::extract::Request| {
        let seen = seen.clone();
        async move {
            *seen.lock().unwrap() = req.headers().get("authorization").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
            "[]"
        }
    });
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(ln, app).await.unwrap() });
    let c = Client::new(Instance { name: "test".into(), url, role: Role::design(), api_key: "test-key".into(), ..Default::default() }, Options::default()).unwrap();
    c.list_projects().await.unwrap();
    let auth = got.lock().unwrap().clone();
    let encoded = auth.strip_prefix("Basic ").unwrap_or_else(|| panic!("want Basic auth, got {auth:?}"));
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), "test-key:");
}

/// The path of every request, kept.
async fn path_keeping(answer: &'static str) -> (Client, Arc<Mutex<String>>) {
    let got = Arc::new(Mutex::new(String::new()));
    let seen = got.clone();
    let c = client(Arc::new(move |_, path, _| {
        *seen.lock().unwrap() = path.to_string();
        body(answer)
    }))
    .await;
    (c, got)
}

#[tokio::test]
async fn requests_target_the_public_api_base() {
    let (c, path) = path_keeping("[]").await;
    c.list_projects().await.unwrap();
    assert_eq!(*path.lock().unwrap(), "/public/api/projects/");
}

/// The flow graph endpoint needs its trailing slash; DSS answers 404 without
/// it, which is an easy regression to introduce while tidying path building.
#[tokio::test]
async fn the_flow_graph_path_keeps_its_trailing_slash() {
    let (c, path) = path_keeping(r#"{"nodes":{}}"#).await;
    c.flow_graph("MYPROJ").await.unwrap();
    assert_eq!(*path.lock().unwrap(), "/public/api/projects/MYPROJ/flow/graph/");
}

/// A DSS answering `status` and `message` to everything, counting the calls.
async fn failing(status: StatusCode, message: &'static str, opts: Options) -> (Client, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    let c = client_with(
        Arc::new(move |_, _, _| {
            n.fetch_add(1, Ordering::SeqCst);
            (status, message).into_response()
        }),
        opts,
    )
    .await;
    (c, calls)
}

#[tokio::test]
async fn an_api_error_carries_its_status_and_message() {
    let (c, _) = failing(StatusCode::FORBIDDEN, r#"{"message":"not authorized to read project"}"#, Options::default()).await;
    let err = c.flow_graph("SECRET").await.expect_err("want an error for a 403");
    assert!(is_forbidden(&err), "is_forbidden should be true for a 403, got {err:#}");
    assert!(!is_not_found(&err), "is_not_found should be false for a 403");
    assert!(format!("{err:#}").contains("not authorized to read project"), "error should quote the DSS message, got {err:#}");
}

#[tokio::test]
async fn not_found_is_distinguishable() {
    let (c, _) = failing(StatusCode::NOT_FOUND, r#"{"message":"no such project"}"#, Options::default()).await;
    let err = c.flow_graph("GONE").await.unwrap_err();
    assert!(is_not_found(&err), "want a not-found error, got {err:#}");
}

/// A proxy in front of DSS answers with HTML, not JSON. Reporting its first
/// line beats reporting an empty message.
#[tokio::test]
async fn a_non_json_error_body_is_summarised() {
    let opts = Options { max_retries: 0, ..Default::default() };
    let (c, _) = failing(StatusCode::BAD_GATEWAY, "<html>\n<head><title>502 Bad Gateway</title></head>\n</html>", opts).await;
    let err = format!("{:#}", c.list_projects().await.expect_err("want an error for a 502"));
    assert!(err.contains("<html>"), "want the body's first line in the message, got {err:?}");
    assert!(!err.contains("Bad Gateway</title>"), "message should stop at the first line, got {err:?}");
}

#[tokio::test]
async fn server_errors_are_retried_then_succeed() {
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    let c = client(Arc::new(move |_, _, _| {
        if n.fetch_add(1, Ordering::SeqCst) + 1 < 3 {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        body(r#"[{"projectKey":"OK"}]"#)
    }))
    .await;
    let projects = c.list_projects().await.expect("should have succeeded after retries");
    assert!(projects.len() == 1 && projects[0].key == "OK", "unexpected result: {projects:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 3, "attempts");
}

/// POST is used for actions such as commit and duplicate, where retrying an
/// ambiguous failure could apply the action twice.
#[tokio::test]
async fn a_post_is_not_retried() {
    let (c, calls) = failing(StatusCode::INTERNAL_SERVER_ERROR, "", Options::default()).await;
    let opts = DuplicateOptions { target_project_key: "DST".into(), ..Default::default() };
    assert!(c.duplicate("SRC", &opts).await.is_err(), "want an error");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "POST should be attempted once");
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    let (c, calls) = failing(StatusCode::FORBIDDEN, "", Options::default()).await;
    assert!(c.list_projects().await.is_err(), "want an error");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "a 403 should not be retried");
}

/// Requests in flight and the most there ever were, for the paths `counted`
/// says; each one waits `hold`. The fake answers synchronously, so the wait
/// blocks its thread: `block_in_place` hands that thread's queued tasks to
/// another, or one stuck behind the wait would never run.
struct InFlight {
    now: AtomicUsize,
    peak: AtomicUsize,
}

async fn in_flight_server(opts: Options, counted: fn(&str) -> bool, hold: Arc<dyn Fn() + Send + Sync>) -> (Client, Arc<InFlight>) {
    let f = Arc::new(InFlight { now: AtomicUsize::new(0), peak: AtomicUsize::new(0) });
    let seen = f.clone();
    let c = client_with(
        Arc::new(move |_, path, _| {
            if counted(path) {
                let n = seen.now.fetch_add(1, Ordering::SeqCst) + 1;
                seen.peak.fetch_max(n, Ordering::SeqCst);
                tokio::task::block_in_place(|| hold());
                seen.now.fetch_sub(1, Ordering::SeqCst);
            }
            body(r#"{"nodes":{}}"#)
        }),
        opts,
    )
    .await;
    (c, f)
}

/// Mirroring a project means one request per recipe, so the ceiling has to
/// hold even when many calls are issued at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn the_concurrency_ceiling_is_respected() {
    let opts = Options { concurrency: 3, ..Default::default() };
    let (c, f) = in_flight_server(opts, |_| true, Arc::new(|| std::thread::sleep(Duration::from_millis(20)))).await;
    let reads: Vec<_> = (0..20)
        .map(|i| {
            let c = c.clone();
            async move { c.flow_graph(&format!("P{i}")).await }
        })
        .collect();
    futures::future::join_all(reads).await;
    let peak = f.peak.load(Ordering::SeqCst);
    assert!(peak <= 3, "peak in-flight requests = {peak}, want at most 3");
    assert!(peak >= 2, "peak in-flight requests = {peak}, requests do not appear to run concurrently");
}

/// A prefetch reads a thousand datasets; a click made meanwhile has to be
/// answered in one round trip, not after all of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 16)]
async fn background_reads_leave_room_for_a_foreground_one() {
    let released = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let gate = released.clone();
    let hold = Arc::new(move || {
        let (lock, cv) = &*gate;
        let mut open = lock.lock().unwrap();
        while !*open {
            open = cv.wait(open).unwrap();
        }
    });
    let (c, f) = in_flight_server(Options::default(), |path| path.contains("/BG"), hold).await;
    let share = background_share(DEFAULT_CONCURRENCY);
    let bg: Vec<_> = (0..50)
        .map(|i| {
            let c = c.clone();
            tokio::spawn(background(async move { c.flow_graph(&format!("BG{i}")).await }))
        })
        .collect();
    // Wait for the background lane to be full.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while f.now.load(Ordering::SeqCst) < share && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let fg = tokio::time::timeout(Duration::from_secs(1), c.flow_graph("FG")).await;
    {
        let (lock, cv) = &*released;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
    for t in bg {
        let _ = t.await;
    }
    fg.expect("a foreground read behind fifty background ones timed out").unwrap();
    let peak = f.peak.load(Ordering::SeqCst);
    assert!(peak <= share, "background reads in flight = {peak}, want at most {share}");
}

#[tokio::test]
async fn cancellation_stops_retrying() {
    let (c, _) = failing(StatusCode::INTERNAL_SERVER_ERROR, "", Options::default()).await;
    let start = std::time::Instant::now();
    let _ = tokio::time::timeout(Duration::from_millis(50), c.list_projects()).await;
    // Three retries with the real backoff would take well over a second.
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(900), "cancellation should cut retries short, took {elapsed:?}");
}

#[test]
fn a_missing_api_key_is_reported_clearly() {
    let inst = Instance { name: "nokey-test".into(), url: "https://example.com".into(), role: Role::design(), ..Default::default() };
    let err = Client::new(inst, Options::default()).err().expect("want an error when no key is available");
    assert!(format!("{err:#}").contains("LEGATO_NOKEY_TEST_API_KEY"), "error should name the environment variable to set, got {err:#}");
}

#[test]
fn the_api_key_falls_back_to_the_environment() {
    // A variable no other test reads: setting it races with nothing.
    unsafe { std::env::set_var("LEGATO_ENVKEY_TEST_API_KEY", "from-env") };
    let inst = Instance { name: "envkey-test".into(), url: "https://example.com".into(), role: Role::design(), ..Default::default() };
    let (key, source) = inst.resolve_api_key(None).unwrap();
    assert_eq!(key, "from-env");
    assert!(source.contains("LEGATO_ENVKEY_TEST_API_KEY"), "source should name the env var, got {source:?}");
}

#[tokio::test]
async fn projects_are_sorted_by_key() {
    let (c, _) = path_keeping(r#"[{"projectKey":"ZETA"},{"projectKey":"ALPHA"},{"projectKey":"MID"}]"#).await;
    let keys: Vec<String> = c.list_projects().await.unwrap().into_iter().map(|p| p.key).collect();
    assert_eq!(keys, ["ALPHA", "MID", "ZETA"]);
}

#[tokio::test]
async fn a_project_carries_its_last_modification() {
    let (c, _) = path_keeping(
        r#"[{"projectKey":"A","ownerLogin":"u02210","ownerDisplayName":"ZIED Hermi","versionTag":{"versionNumber":4,"lastModifiedOn":1700000000000}},
            {"projectKey":"B"}]"#,
    )
    .await;
    let got = c.list_projects().await.unwrap();
    assert_eq!(got[0].modified_on, 1700000000000);
    assert_eq!(got[0].owner_name, "ZIED Hermi");
    assert_eq!(got[1].modified_on, 0, "B has no versionTag and must stay undated");
}

// The Rust's own cases before the port.

#[test]
fn segments_escape_as_go_does() {
    assert_eq!(escape("a b/c?d"), "a%20b%2Fc%3Fd");
    assert_eq!(escape("x$&+:=@-_.~"), "x$&+:=@-_.~");
    assert_eq!(escape("é"), "%C3%A9");
}

#[test]
fn a_write_names_its_project() {
    assert_eq!(project_of("/projects/P%20Q/datasets/x").as_deref(), Some("P Q"));
    assert_eq!(project_of("/projects/"), None);
    assert_eq!(project_of("/admin/x"), None);
}

#[test]
fn error_messages_prefer_the_envelope() {
    assert_eq!(error_message(br#"{"message":"m","errorType":"t"}"#), "m");
    assert_eq!(error_message(br#"{"errorType":"t"}"#), "t");
    assert_eq!(error_message(b"<html>\n<body>"), "<html>");
    assert_eq!(error_message(b""), "(empty response)");
}

#[test]
fn backoff_has_a_ceiling() {
    assert_eq!(backoff(1), Duration::from_millis(250));
    assert_eq!(backoff(3), Duration::from_secs(1));
    assert_eq!(backoff(12), Duration::from_secs(4));
}

#[test]
fn the_background_lane_keeps_two_slots_free() {
    assert_eq!(background_share(8), 6);
    assert_eq!(background_share(1), 1);
    assert_eq!(background_share(2), 1);
}
