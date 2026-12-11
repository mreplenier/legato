//! timing_test.go, ported: what the project's builds cost, and the chain a
//! whole build waits on.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse;

use super::*;
use crate::dss::build::DatasetMetrics;
use crate::dss::fake::{body, client};
use crate::model::{Edge, Node, NodeKind};

fn node(id: &str, kind: NodeKind) -> Node {
    Node { id: id.into(), name: id.into(), kind, ..Default::default() }
}

fn durations(pairs: &[(&str, i64)]) -> HashMap<String, i64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

/// A diamond: two branches between the same two ends, one of them slow. The
/// whole build waits on the slow one, and that is the only place making
/// something faster makes the build faster.
fn timing_graph() -> Graph {
    use NodeKind::{Dataset as DS, Recipe as RC};
    let nodes = vec![
        node("src", DS), node("r_fast", RC), node("fast", DS), node("r_slow", RC), node("slow", DS), node("r_join", RC), node("out", DS),
    ];
    let edges = [
        ("src", "r_fast"), ("r_fast", "fast"), ("src", "r_slow"), ("r_slow", "slow"),
        ("fast", "r_join"), ("slow", "r_join"), ("r_join", "out"),
    ];
    Graph::new("TEST", nodes, edges.iter().map(|(a, b)| Edge::new(*a, *b)).collect())
}

#[test]
fn critical_path_follows_the_slow_branch() {
    let (path, total) = critical_path(&timing_graph(), &durations(&[("src", 1000), ("fast", 2000), ("slow", 30000), ("out", 5000)]));
    assert_eq!(path.join(" → "), "src → r_slow → slow → r_join → out");
    // 1000 + 30000 + 5000: the recipes have no duration of their own, which is
    // right — what takes time is writing the object.
    assert_eq!(total, 36000);
}

/// The longest chain of durations, not the longest chain of objects: a build
/// waits on time, not on steps.
#[test]
fn critical_path_is_not_simply_the_longest_chain() {
    let nodes = ["a", "b", "c", "d", "z"].iter().map(|id| node(id, NodeKind::Dataset)).collect();
    // a → b → c → z is three short steps; a → d → z has one very long one.
    let edges = [("a", "b"), ("b", "c"), ("c", "z"), ("a", "d"), ("d", "z")].iter().map(|(a, b)| Edge::new(*a, *b)).collect();
    let g = Graph::new("TEST", nodes, edges);
    let (path, total) = critical_path(&g, &durations(&[("a", 1), ("b", 1), ("c", 1), ("d", 900), ("z", 1)]));
    assert_eq!(path.join(" → "), "a → d → z", "the slow branch, not the longest");
    assert_eq!(total, 902);
}

#[test]
fn critical_path_of_a_project_never_built_is_empty() {
    assert_eq!(critical_path(&timing_graph(), &HashMap::new()), (vec![], 0));
}

/// The Rust's own case before the port: a branch that ends early can still be
/// the most expensive.
#[test]
fn the_critical_path_is_the_most_expensive_chain() {
    let n = |id: &str| Node { id: id.into(), ..Default::default() };
    let g = Graph::new("P", vec![n("a"), n("b"), n("c"), n("d")], vec![Edge::new("a", "b"), Edge::new("a", "c"), Edge::new("c", "d")]);
    assert_eq!(critical_path(&g, &durations(&[("a", 1), ("b", 10), ("c", 3), ("d", 3)])), (vec!["a".to_string(), "b".to_string()], 11));
}

/// The durations are read out of the same payload the live build panel reads,
/// so they have to survive the same shape: activities under globalState, naming
/// what they wrote with a reference object.
#[tokio::test]
async fn timings_read_the_nested_activity_shape() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/jobs/") {
            return body(r#"[{"id":"j1","state":"DONE","stableState":true,"startTime":1000,"endTime":1900}]"#);
        }
        body(
            r#"{"baseStatus":{"jobId":"j1","state":"DONE"},"globalState":{"activities":{
              "compute_clients_NP":{"state":"DONE","startTime":1000,"endTime":1600,
                "def":{"targets":[{"projectKey":"P","type":"DATASET","id":"clients"}]}}}}}"#,
        )
    }))
    .await;
    let tm = c.timings("P", 0).await.unwrap();
    assert!(tm.objects.len() == 1 && tm.objects[0].r#ref == "clients" && tm.objects[0].last_ms == 600, "objets = {:?}", tm.objects);
}

/// The aggregation: the last run, the mean, the max, and a total that is what
/// one full run costs.
#[tokio::test]
async fn timings_add_up_the_recent_builds() {
    // Two finished jobs and one that failed. The failed one must not count: its
    // steps say how long they took before it stopped.
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/jobs/") {
            return body(
                r#"[{"id":"j3","stableState":"FAILED","startTime":3000,"endTime":3900},
                    {"id":"j2","stableState":"DONE","startTime":2000,"endTime":2900},
                    {"id":"j1","stableState":"DONE","startTime":1000,"endTime":1900}]"#,
            );
        }
        let detail = |id| match id {
            "j1" => r#"{"activities":{
              "a1":{"targetDataset":"clients","state":"DONE","startTime":1000,"endTime":1600},
              "a2":{"targetDataset":"scores","state":"DONE","startTime":1600,"endTime":1900}}}"#,
            "j2" => r#"{"activities":{
              "a1":{"targetDataset":"clients","state":"DONE","startTime":2000,"endTime":2400},
              "a2":{"targetDataset":"scores","state":"DONE","startTime":2400,"endTime":2900}}}"#,
            _ => r#"{"activities":{
              "a1":{"targetDataset":"clients","state":"DONE","startTime":3000,"endTime":3900}}}"#,
        };
        match ["j1", "j2", "j3"].into_iter().find(|id| path.contains(&format!("/jobs/{id}/"))) {
            Some(id) => body(detail(id)),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }))
    .await;
    let tm = c.timings("P", 0).await.unwrap();
    assert_eq!(tm.jobs, 2, "builds retenus, attendait les 2 terminés");
    let clients = tm.objects.iter().find(|o| o.r#ref == "clients").unwrap();
    // Last is j2's 400, mean of 400 and 600 is 500, max is 600.
    assert!(clients.last_ms == 400 && clients.mean_ms == 500 && clients.max_ms == 600 && clients.runs == 2, "clients = {clients:?}");
    // Slowest first, and the total is what one full run costs.
    assert_eq!(tm.objects[0].r#ref, "scores", "le plus lent d'abord");
    assert_eq!(tm.total, 900, "500 + 400");
}

/// The shape a real instance sends: `stableState` is a boolean, and the state
/// is named by `state`.
#[tokio::test]
async fn list_jobs_reads_the_real_listing_shape() {
    let c = client(Arc::new(|_, _, _| {
        body(
            r#"[{"id":"j2","state":"DONE","stableState":true,"startTime":2000,"endTime":2900},
                {"id":"j1","state":"RUNNING","stableState":false,"startTime":1000}]"#,
        )
    }))
    .await;
    let jobs = c.list_jobs("P").await.unwrap();
    assert_eq!(jobs.len(), 2);
    // The state comes from the field that names one; `true` never becomes a state.
    assert!(jobs[0].state == "DONE" && jobs[1].state == "RUNNING", "états = {:?} et {:?}", jobs[0].state, jobs[1].state);
}

/// A job that cannot be read costs that job, not the answer.
#[tokio::test]
async fn timings_survive_an_unreadable_job() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/jobs/") {
            body(
                r#"[{"id":"good","stableState":"DONE","startTime":2000,"endTime":2900},
                    {"id":"bad","stableState":"DONE","startTime":1000,"endTime":1900}]"#,
            )
        } else if path.contains("/jobs/good/") {
            body(r#"{"activities":{"a":{"targetDataset":"clients","state":"DONE","startTime":2000,"endTime":2500}}}"#)
        } else {
            (StatusCode::INTERNAL_SERVER_ERROR, r#"{"message":"boom"}"#).into_response()
        }
    }))
    .await;
    let tm = c.timings("P", 0).await.unwrap();
    assert!(tm.objects.len() == 1 && tm.objects[0].last_ms == 500, "objets = {:?}", tm.objects);
}

#[test]
fn humanise_reads_like_someone_saying_it() {
    for (ms, want) in [(0, ""), (450, "450 ms"), (1500, "1.5 s"), (2500, "2.5 s"), (65_000, "1 min 05 s"), (90_000, "1 min 30 s"), (7_500_000, "2 h 05 min")] {
        assert_eq!(humanise(ms), want, "humanise({ms})");
    }
}

/// The durations view covers every dataset with its metrics, and the
/// inspector's prefetch has usually read them all already: those are taken as
/// they are, and only the rest cost a request.
#[tokio::test]
async fn add_metrics_reads_only_what_it_was_not_given() {
    let asked = Arc::new(Mutex::new(HashSet::new()));
    let seen = asked.clone();
    let c = client(Arc::new(move |_, path, _| {
        seen.lock().unwrap().insert(path.to_string());
        body(r#"{"metrics":[{"metric":{"id":"reporting:BUILD_DURATION"},"lastValues":[{"value":"700"}]}]}"#)
    }))
    .await;
    let mut tm = Timing {
        objects: vec![ObjectTiming { r#ref: "clients".into(), runs: 2, last_ms: 400, ..Default::default() }],
        total: 400,
        ..Default::default()
    };
    let have = HashMap::from([("scores".to_string(), DatasetMetrics { build_ms: 300, ..Default::default() })]);
    let datasets: Vec<String> = ["clients", "scores", "ventes"].iter().map(|s| s.to_string()).collect();
    c.add_metrics("P", &mut tm, &datasets, &have).await;

    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked, HashSet::from(["/public/api/projects/P/datasets/ventes/metrics/last/NP".to_string()]), "ventes seul");
    assert!(
        tm.total == 400 + 300 + 700 && tm.from_metrics == 2 && tm.unread == 0,
        "total {}, {} par les métriques, {} illisibles",
        tm.total,
        tm.from_metrics,
        tm.unread
    );
}
