//! build_test.go and joberror_test.go, ported: a job read across the shapes
//! DSS answers with, and why a build failed, from the step's own message or
//! from its log.

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_json::json;

use super::*;
use crate::config::{Instance, Role};
use crate::dss::Options;
use crate::dss::fake::{body, client, fake_dss_q};

/// `jobClient`: a DSS answering `answer` to every job read.
async fn job_of(answer: &'static str) -> Job {
    let c = client(Arc::new(move |_, path, _| {
        if path.contains("/jobs/") { body(answer) } else { StatusCode::NOT_FOUND.into_response() }
    }))
    .await;
    c.job("P", "j1").await.expect("job")
}

/// The shape a real instance answers with: the activities nested under
/// globalState, and each one naming what it writes with a reference object
/// rather than a bare name.
#[tokio::test]
async fn job_reads_activities_nested_under_global_state() {
    let job = job_of(
        r#"{
      "baseStatus": {"jobId":"Build_2026","state":"RUNNING"},
      "globalState": {"activities": {
        "compute_clients_NP": {"state":"DONE",
          "def":{"targets":[{"projectKey":"P","type":"DATASET","id":"clients"}]}},
        "compute_scores_NP": {"state":"RUNNING",
          "def":{"targets":[{"projectKey":"P","type":"DATASET","id":"scores"}]}}
      }}}"#,
    )
    .await;
    assert!(job.state == "RUNNING" && !job.done, "état = {:?} done={}", job.state, job.done);
    assert_eq!(job.activities.len(), 2, "étapes (note: {:?})", job.note);
    let (a, b) = (&job.activities[0], &job.activities[1]);
    assert!(a.target == "clients" && a.done, "première étape = {a:?}");
    assert!(b.target == "scores" && !b.done, "seconde étape = {b:?}");
    assert!(job.finished == 1 && job.total == 2, "avancement = {}/{}", job.finished, job.total);
    assert_eq!(job.note, "", "rien à signaler");
}

/// The flat shape, which is what this client read before and must keep reading.
#[tokio::test]
async fn job_still_reads_activities_at_the_top_level() {
    let job = job_of(r#"{"baseStatus":{"state":"DONE"}, "activities":{"a1":{"state":"DONE","targetDataset":"clients"}}}"#).await;
    assert!(job.activities.len() == 1 && job.activities[0].target == "clients", "étapes = {:?}", job.activities);
    assert!(job.done && !job.failed, "done={} failed={}", job.done, job.failed);
}

/// A list instead of a map: the id comes off the activity, and the order it was
/// sent in is kept.
#[tokio::test]
async fn job_reads_activities_sent_as_a_list() {
    let job = job_of(
        r#"{"state":"RUNNING","globalState":{"activities":[
      {"activityId":"build_a","state":"DONE","target":"a"},
      {"activityId":"build_b","state":"WAITING","target":"b"}]}}"#,
    )
    .await;
    let a = &job.activities;
    assert!(a.len() == 2 && a[0].id == "build_a" && a[1].target == "b", "étapes = {a:?}");
}

/// An object built in another project is keyed in the flow the way the graph
/// keys it, PROJECT.name — otherwise the step lands on no card at all.
#[tokio::test]
async fn job_prefixes_a_foreign_target() {
    let job = job_of(
        r#"{"state":"RUNNING","activities":{"a1":{"state":"RUNNING",
      "def":{"targets":[{"projectKey":"AUTRE","type":"DATASET","id":"clients"}]}}}}"#,
    )
    .await;
    assert_eq!(job.activities[0].target, "AUTRE.clients");
}

/// What the window says when the steps are not there to be read. The empty
/// list and the silence look the same on screen, so the difference is said.
#[tokio::test]
async fn job_says_when_it_found_no_activities() {
    let job = job_of(r#"{"baseStatus":{"jobId":"j1","state":"RUNNING"},"globalState":{"jobId":"j1"}}"#).await;
    assert!(job.activities.is_empty(), "étapes = {:?}", job.activities);
    assert!(job.note.contains("baseStatus, globalState"), "note = {:?}, attendait les champs que DSS a bien envoyés", job.note);
    assert_eq!(job.state, "RUNNING", "l'état doit survivre à des étapes illisibles");
}

/// Steps that do not say what they write are still steps: the progress is
/// followed, and what cannot be put on the flow is said.
#[tokio::test]
async fn job_says_when_activities_name_no_target() {
    let job = job_of(r#"{"state":"RUNNING","activities":{"a1":{"state":"DONE"},"a2":{"state":"RUNNING"}}}"#).await;
    assert!(job.finished == 1 && job.total == 2, "avancement = {}/{}", job.finished, job.total);
    assert!(job.note.contains("2 étapes"), "note = {:?}", job.note);
}

/// A field whose shape this client does not know costs that field, not the
/// activity around it: the state of the step is what the panel is for.
#[tokio::test]
async fn job_keeps_an_activity_whose_target_is_an_unknown_shape() {
    let job = job_of(r#"{"state":"RUNNING","activities":{"a1":{"state":"RUNNING","target":[1,2], "targetDataset":"clients"}}}"#).await;
    assert!(job.activities.len() == 1 && job.activities[0].target == "clients", "étapes = {:?}", job.activities);
}

// joberror_test.go: saying why a build failed.

const FAILED_JOB: &str = r#"{
  "baseStatus": {"jobId":"Build_1","state":"FAILED"},
  "globalState": {"activities": {
    "compute_a_NP": {"state":"DONE", "def":{"targets":[{"projectKey":"P","id":"a"}]}},
    "compute_b_NP": {"state":"FAILED", "def":{"targets":[{"projectKey":"P","id":"b"}]}%s}
  }}}"#;

/// `failedJobClient`: one failed job and, under /log/, the given log — or a 403
/// when log is empty, the way an instance that refuses the read answers. The
/// activity the log was asked for is kept.
async fn failed_job_client(extra: &str, log: &'static str) -> (Client, Arc<Mutex<String>>) {
    let job = FAILED_JOB.replace("%s", extra);
    let asked = Arc::new(Mutex::new(String::new()));
    let seen = asked.clone();
    let url = fake_dss_q(Arc::new(move |_, path, q, _| {
        if path.ends_with("/log/") {
            *seen.lock().unwrap() = q.get("activity").cloned().unwrap_or_default();
            if log.is_empty() {
                return (StatusCode::FORBIDDEN, r#"{"message":"log indisponible"}"#).into_response();
            }
            return ([("content-type", "text/plain")], log).into_response();
        }
        if path.contains("/jobs/") { body(&job) } else { StatusCode::NOT_FOUND.into_response() }
    }))
    .await;
    let c = Client::new(Instance { name: "test".into(), url, role: Role::design(), api_key: "k".into(), ..Default::default() }, Options::default())
        .unwrap();
    (c, asked)
}

async fn failure(c: &Client) -> Option<Failure> {
    let job = c.job("P", "Build_1").await.unwrap();
    c.explain_failure("P", &job).await
}

/// The step's own message, when the job carries one, wins over anything read
/// from the log — and the log is still kept under it.
#[tokio::test]
async fn a_failure_is_read_from_the_step_first() {
    let (c, asked) =
        failed_job_client(r#", "firstFailure": {"clazz":"java.sql.SQLException","message":"invalid identifier 'X'"}"#, "INFO start\n[ERROR] boom\n").await;
    let f = failure(&c).await.unwrap();
    assert!(f.source == "job" && f.message == "invalid identifier 'X'", "échec = {f:?}");
    let asked = asked.lock().unwrap().clone();
    assert!(f.activity == "compute_b_NP" && f.target == "b" && asked == "compute_b_NP", "étape = {:?} → {:?}, log demandé pour {asked:?}", f.activity, f.target);
    assert_eq!(f.log.len(), 2, "log = {:?}", f.log);
}

/// Without a message in the job, the last line of the step's log that reads as
/// an error is the message, said to come from the log — with the lines that
/// continue it, since a database's error says what is wrong on the second one.
#[tokio::test]
async fn a_failure_falls_back_on_the_log() {
    let log = "[INFO] Running compute_b_NP\n[ERROR] [dku.flow] - Activity failed\ncom.dataiku.dip.exceptions.DKUSQLException: SQL compilation error\ninvalid identifier 'X'\n\tat com.dataiku.X.run(X.java:12)\n[INFO] Done\n\n";
    let (c, _) = failed_job_client("", log).await;
    let f = failure(&c).await.unwrap();
    assert!(f.source == "log" && f.message == "DKUSQLException: SQL compilation error\ninvalid identifier 'X'", "échec = {f:?}");
    assert!(f.log.len() == 6 && f.log[5] == "[INFO] Done", "log = {:?}", f.log);
}

/// A log that cannot be read is said, never replaced by a reason made up.
#[tokio::test]
async fn an_unreadable_log_is_said() {
    let (c, _) = failed_job_client("", "").await;
    let f = failure(&c).await.unwrap();
    assert!(f.message.is_empty() && f.note.contains("log n'a pas pu être lu"), "échec = {f:?}");
}

/// A log with no line that reads as an error gives its tail and no message:
/// its last line is as often "Done" as anything useful.
#[test]
fn a_log_without_an_error_gives_no_message() {
    let (tail, msg) = log_tail("a\nb\nc\n", 2);
    assert!(msg.is_empty() && tail == ["b", "c"], "tail={tail:?} msg={msg:?}");
}

/// A message spelled as a plain string is read as well as one in an object.
#[tokio::test]
async fn a_step_message_may_be_a_string() {
    let (c, _) = failed_job_client(r#", "errorMessage": "Table not found""#, "x").await;
    let job = c.job("P", "Build_1").await.unwrap();
    assert_eq!(job.activities[1].error, "Table not found", "étapes = {:?}", job.activities);
}

/// A running job is not explained.
#[tokio::test]
async fn a_running_job_has_no_failure() {
    let (c, _) = failed_job_client("", "").await;
    let f = c.explain_failure("P", &Job::default()).await;
    assert!(f.is_none(), "échec = {f:?}");
}

// The Rust's own cases before the port.

#[test]
fn activities_are_found_wherever_the_version_puts_them() {
    let raw = json!({"baseStatus": {"state": "RUNNING", "globalState": {"x": 1}},
        "nested": {"deeper": {"activities": {"b_NP": {"state": "DONE", "targetDataset": {"projectKey": "P", "id": "P.out"}},
                                            "a_NP": {"activityState": "FAILED", "target": "Q.x", "firstFailure": {"clazz": "Boom"}}}}}});
    let (acts, note) = read_activities(&raw, "P");
    assert_eq!(note, "");
    assert_eq!(acts.iter().map(|a| (a.id.as_str(), a.target.as_str(), a.failed)).collect::<Vec<_>>(),
        vec![("a_NP", "Q.x", true), ("b_NP", "out", false)]);
    assert_eq!(acts[0].error, "Boom");
    let (none, note) = read_activities(&json!({"state": "RUNNING", "z": 1}), "P");
    assert!(none.is_empty() && note.ends_with("La réponse ne portait que : state, z."));
}

#[test]
fn a_log_says_its_last_error_and_what_follows_it() {
    let log = "[INFO] start\n[ERROR] com.dataiku.dip.DKUSQLException: SQL compilation error: line 4\ninvalid identifier 'X'\n\tat foo\n\n";
    let (tail, err) = log_tail(log, 2);
    assert_eq!(tail.len(), 2);
    assert_eq!(err, "[ERROR] com.dataiku.dip.DKUSQLException: SQL compilation error: line 4\ninvalid identifier 'X'");
    assert_eq!(short_class("com.dataiku.dip.DKUSQLException: x"), "DKUSQLException: x");
    assert_eq!(finished("FAILED"), (true, true));
    assert_eq!(finished("RUNNING"), (false, false));
    assert_eq!(finished("DONE"), (true, false));
}
