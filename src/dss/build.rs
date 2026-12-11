//! Building, and what a build left behind: its steps, its failure, the metrics
//! DSS computed.
//!
//! Everything else this client does asks Dataiku a question; this tells it to
//! run recipes, on a cluster, for as long as that takes. So it is the one place
//! where the published REST API is used rather than the endpoints the Python
//! client happens to call: /projects/{key}/jobs/ carries a stability contract.
//!
//! The job payload is read as a JSON value rather than through structs: no two
//! versions agree on where the steps are or how a target is spelt, and a field
//! that turned out to be an object where a string was expected must cost that
//! field, never the reading of everything around it.

use crate::i18n::tr;
use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Client, escape, first_non_empty};
use crate::model::NodeKind;

/// How far upstream a build goes, named for what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildMode {
    /// The object and nothing else, whatever state its inputs are in.
    #[serde(rename = "NON_RECURSIVE_FORCED_BUILD")]
    Only,
    /// Upstream, building whatever is missing or out of date on the way.
    #[serde(rename = "RECURSIVE_BUILD")]
    Missing,
    /// Every dependency whether it needs it or not: on a real project, hours.
    #[serde(rename = "RECURSIVE_FORCED_BUILD")]
    All,
}

impl BuildMode {
    /// An unknown mode is refused rather than defaulted: guessing here would
    /// mean running the wrong amount of compute.
    pub fn parse(s: &str) -> Result<BuildMode> {
        Ok(match s {
            "NON_RECURSIVE_FORCED_BUILD" => BuildMode::Only,
            "RECURSIVE_BUILD" => BuildMode::Missing,
            "RECURSIVE_FORCED_BUILD" => BuildMode::All,
            _ => bail!("mode de build inconnu: {s:?}"),
        })
    }

    pub fn recursive(self) -> bool {
        self != BuildMode::Only
    }

    /// DSS's word for the mode, which is also what the page sends.
    pub fn as_str(self) -> &'static str {
        match self {
            BuildMode::Only => "NON_RECURSIVE_FORCED_BUILD",
            BuildMode::Missing => "RECURSIVE_BUILD",
            BuildMode::All => "RECURSIVE_FORCED_BUILD",
        }
    }
}

/// One object to build. DSS takes the project key on each entry, which is what
/// lets a build reach an object in another project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildTarget {
    pub project_key: String,
    pub id: String,
    #[serde(rename = "type")]
    pub r#type: String,
    pub partition: String,
}

/// What DSS calls the kind of object in a job request. A recipe has none: you
/// do not build a recipe, you build what it writes.
pub fn build_target_type(kind: NodeKind) -> Option<&'static str> {
    Some(match kind {
        NodeKind::Dataset => "DATASET",
        NodeKind::ManagedFolder => "MANAGED_FOLDER",
        NodeKind::SavedModel => "SAVED_MODEL",
        NodeKind::ModelEvaluationStore => "MODEL_EVALUATION_STORE",
        NodeKind::StreamingEndpoint => "STREAMING_ENDPOINT",
        _ => return None,
    })
}

/// Where a build has got to.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Job {
    pub id: String,
    pub state: String,
    /// Derived rather than reported, so that every caller agrees on what a
    /// state means.
    pub done: bool,
    pub failed: bool,
    /// The steps the job breaks down into — one per recipe it runs. Empty when
    /// the instance does not report them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<Activity>,
    pub finished: usize,
    pub total: usize,
    /// What could not be read of this job: a build whose steps came back empty
    /// looks exactly like one that has not started, and the difference is the
    /// whole answer someone is looking at the panel for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Why a failed job failed, filled by `explain_failure`: the log it may read
    /// is a second request nobody needs while the job still runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// One step of a job: a recipe being run to write something.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Activity {
    pub id: String,
    /// What it writes, when DSS says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    pub state: String,
    pub done: bool,
    pub failed: bool,
    /// The message DSS attached to a failed step, when it attached one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl Client {
    /// Asks DSS to build the given objects and returns the job's id. It does not
    /// wait: a build of anything real outlasts an HTTP request.
    pub async fn start_build(&self, project_key: &str, targets: &[BuildTarget], mode: BuildMode) -> Result<String> {
        if targets.is_empty() {
            bail!("{}", tr("nothing to build", "rien à construire"));
        }
        let path = format!("/projects/{}/jobs/", escape(project_key));
        let body = serde_json::json!({"type": mode, "outputs": targets});
        let resp: Value = self.post(&path, &[], Some(&body)).await?;
        let id = first_non_empty(&[sv(&resp, "id"), sv(&resp, "jobId")]);
        if id.is_empty() {
            bail!("{}", tr("DSS accepted the build without returning a job id", "DSS a accepté le build sans renvoyer d'identifiant de job"));
        }
        Ok(id.into())
    }

    /// How a build is getting on: the state, which every version spells the same
    /// way, and the steps, searched for since no two versions agree on them.
    pub async fn job(&self, project_key: &str, job_id: &str) -> Result<Job> {
        let path = format!("/projects/{}/jobs/{}/", escape(project_key), escape(job_id));
        let raw: Value = self.get(&path, &[]).await?;
        if !raw.is_object() {
            bail!("{}", tr(format!("unreadable answer for job {job_id}"), format!("réponse du job {job_id} illisible")));
        }
        let base = raw.get("baseStatus").cloned().unwrap_or(Value::Null);
        let state = first_non_empty(&[state_of(&base, "state"), state_of(&raw, "state")]).to_uppercase();
        let (activities, note) = read_activities(&raw, project_key);
        let mut job = Job {
            id: first_non_empty(&[sv(&base, "jobId"), sv(&raw, "id"), sv(&raw, "jobId"), job_id]).into(),
            total: activities.len(),
            finished: activities.iter().filter(|a| a.done).count(),
            activities,
            note,
            ..Default::default()
        };
        (job.done, job.failed) = finished(&state);
        job.state = state;
        Ok(job)
    }
}

/// The string at a key of a JSON value, or "".
fn sv<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A state as text: `true` is not a state, and a state invented from it would
/// be believed.
fn state_of<'a>(v: &'a Value, key: &str) -> &'a str {
    sv(v, key)
}

/// Pulls a job's steps out of its payload, wherever they are: at the top level
/// on some versions, under `globalState` or `baseStatus` on others, as a map or
/// a list. Breadth-first, so the shallowest wins, and bounded, because it runs
/// on every poll of a payload whose shape is not known. The second return is
/// the field names the payload did carry.
pub(crate) fn find_activities(raw: &Value) -> (Vec<(String, Value)>, Vec<String>) {
    let Some(top) = raw.as_object() else { return (Vec::new(), Vec::new()) };
    let mut fields: Vec<String> = top.keys().cloned().collect();
    fields.sort();
    const MAX_DEPTH: usize = 5;
    const MAX_OBJECTS: usize = 400;
    let mut level = vec![top];
    let mut seen = 0;
    for _ in 0..MAX_DEPTH {
        if level.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for obj in level {
            let blobs = obj.get("activities").map(activities_in).unwrap_or_default();
            if !blobs.is_empty() {
                return (blobs, fields);
            }
            // Sorted, so that two payloads with the same shape are walked in the
            // same order.
            let mut keys: Vec<&String> = obj.keys().collect();
            keys.sort();
            for k in keys {
                let Some(child) = obj[k].as_object().filter(|c| !c.is_empty()) else { continue };
                seen += 1;
                if seen > MAX_OBJECTS {
                    return (Vec::new(), fields);
                }
                next.push(child);
            }
        }
        level = next;
    }
    (Vec::new(), fields)
}

/// The activities container, a map from activity id to activity or a list.
fn activities_in(raw: &Value) -> Vec<(String, Value)> {
    match raw {
        Value::Object(by_id) => {
            let mut ids: Vec<&String> = by_id.keys().collect();
            ids.sort();
            ids.into_iter().map(|id| (id.clone(), by_id[id].clone())).collect()
        }
        Value::Array(list) => list
            .iter()
            .enumerate()
            .map(|(i, blob)| {
                let id = first_non_empty(&[sv(blob, "activityId"), sv(blob, "id")]);
                (if id.is_empty() { format!("#{}", i + 1) } else { id.to_string() }, blob.clone())
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// What an activity says it writes — a bare name, or an object naming the
/// project and the id — as the flow graph names it: bare in its own project,
/// prefixed when it belongs to another. A real instance answers with the id
/// already prefixed by its own project, which matched no card until stripped.
fn object_ref(v: Option<&Value>, project_key: &str) -> String {
    let (project, id) = match v {
        Some(Value::String(s)) => ("", s.as_str()),
        Some(o @ Value::Object(_)) => (sv(o, "projectKey"), first_non_empty(&[sv(o, "id"), sv(o, "name"), sv(o, "ref")])),
        _ => ("", ""),
    };
    if id.is_empty() {
        return String::new();
    }
    let id = if project_key.is_empty() { id } else { id.strip_prefix(&format!("{project_key}.")).unwrap_or(id) };
    if !project.is_empty() && project != project_key && !id.contains('.') {
        return format!("{project}.{id}");
    }
    id.to_string()
}

/// The one object a step writes, by its name in the flow: the first of them,
/// since what this answers is "where is the build right now".
pub(crate) fn activity_target(a: &Value, project_key: &str) -> String {
    let def = a.get("def").cloned().unwrap_or(Value::Null);
    let mut refs: Vec<Option<&Value>> = vec![
        a.get("targetDataset"),
        a.get("target"),
        a.get("targetRef"),
        def.get("targetDataset"),
        def.get("target"),
    ];
    let lists = [a.get("targets"), def.get("targets")];
    for l in lists.iter().flatten() {
        if let Some(arr) = l.as_array() {
            refs.extend(arr.iter().map(Some));
        }
    }
    refs.into_iter().map(|r| object_ref(r, project_key)).find(|r| !r.is_empty()).unwrap_or_default()
}

/// A failure message whichever way it is spelt: a string, or an object
/// carrying it under one of the names DSS uses for a message. Anything else
/// reads as no message.
fn failure_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().into(),
        Some(o @ Value::Object(_)) => {
            let msg = first_non_empty(&[sv(o, "detailedMessage"), sv(o, "message"), sv(o, "title")]).trim();
            // The exception class says what kind of error it was, and on its own
            // it is still more than nothing.
            if msg.is_empty() { sv(o, "clazz").trim().into() } else { msg.into() }
        }
        _ => String::new(),
    }
}

/// The activities as a list in a fixed order, so the panel does not reshuffle on
/// every poll, and what could not be read, said out loud.
fn read_activities(raw: &Value, project_key: &str) -> (Vec<Activity>, String) {
    let (blobs, fields) = find_activities(raw);
    if blobs.is_empty() {
        let mut note = tr("DSS did not break this build down into steps: only its state is followed.", "DSS n'a pas détaillé ce build en étapes : seul son état est suivi.").to_string();
        if !fields.is_empty() {
            let fields = fields.join(", ");
            note += &tr(format!(" The answer only carried: {fields}."), format!(" La réponse ne portait que : {fields}."));
        }
        return (Vec::new(), note);
    }
    let mut out = Vec::with_capacity(blobs.len());
    for (id, a) in blobs {
        if !a.is_object() {
            continue;
        }
        let state = first_non_empty(&[state_of(&a, "state"), state_of(&a, "activityState")]).to_uppercase();
        let mut act = Activity { id, target: activity_target(&a, project_key), state, ..Default::default() };
        (act.done, act.failed) = finished(&act.state);
        if act.failed {
            act.error = ["firstFailure", "failure", "error", "errorMessage"]
                .iter()
                .map(|k| failure_text(a.get(*k)))
                .find(|m| !m.is_empty())
                .unwrap_or_default();
        }
        // A step DSS skipped did not run and did not fail.
        if act.state.contains("SKIP") {
            act.done = true;
            act.failed = false;
        }
        out.push(act);
    }
    // Steps without a target are followed all the same, but cannot be put on
    // the flow, and a canvas that lights nothing while a build runs through it
    // would look like a build going nowhere.
    if !out.is_empty() && out.iter().all(|a| a.target.is_empty()) {
        let n = out.len();
        return (
            out,
            tr(
                format!("DSS does not say what the {n} steps of this build write: the progress is followed, not its place on the flow."),
                format!("DSS ne dit pas ce que les {n} étapes de ce build écrivent : la progression est suivie, pas sa place sur le flow."),
            ),
        );
    }
    (out, String::new())
}

/// What a job or activity state means, saying as little as it can get away
/// with. Only a state that plainly names a failure is one: a build wrongly shown
/// as still going is corrected by the next poll, one wrongly shown as failed
/// sends someone looking for a problem that does not exist.
pub fn finished(state: &str) -> (bool, bool) {
    let u = state.replace('_', "").to_uppercase();
    if u.contains("FAIL") || u.contains("ABORT") || u.contains("ERROR") {
        return (true, true);
    }
    if u == "DONE" || u == "SUCCESS" || u.contains("SUCCEED") || u.contains("FINISHED") {
        return (true, false);
    }
    (false, false)
}

// ---- why a build failed --------------------------------------------------------

/// Why a build failed, read from what the instance said: the message DSS
/// attached to the failed step when there is one, otherwise the end of that
/// step's log. The answer says which.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Failure {
    /// The step that failed and what it was writing; empty when the job failed
    /// as a whole.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub activity: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// The error itself; `source` says whether DSS said it ("job") or it is the
    /// last line of the log that reads as an error ("log") — a reading.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// The end of the step's log, as written: an error line is rarely the whole
    /// story.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// How much of a log is kept: a stack trace's head and the lines before it.
const LOG_TAIL_LINES: usize = 40;

impl Client {
    /// Why a failed job failed. It never fails itself: what it could not read
    /// goes in the note, next to whatever it could.
    pub async fn explain_failure(&self, project_key: &str, job: &Job) -> Option<Failure> {
        if !job.failed {
            return None;
        }
        let mut f = Failure::default();
        if let Some(a) = job.activities.iter().find(|a| a.failed) {
            f.activity = a.id.clone();
            f.target = a.target.clone();
            f.message = a.error.clone();
        }
        if !f.message.is_empty() {
            f.source = "job".into();
        }
        match self.job_log(project_key, &job.id, &f.activity).await {
            Err(e) => {
                if f.message.is_empty() {
                    f.note = tr(format!("DSS did not say why this build failed, and its log could not be read: {e:#}"), format!("DSS n'a pas dit pourquoi ce build a échoué, et son log n'a pas pu être lu : {e:#}"));
                }
            }
            Ok(log) => {
                let (tail, err_line) = log_tail(&log, LOG_TAIL_LINES);
                if f.message.is_empty() && !err_line.is_empty() {
                    f.message = short_class(&err_line);
                    f.source = "log".into();
                }
                if f.message.is_empty() && tail.is_empty() {
                    f.note = tr("DSS did not say why this build failed, and its log is empty.", "DSS n'a pas dit pourquoi ce build a échoué, et son log est vide.").into();
                }
                f.log = tail;
            }
        }
        Some(f)
    }

    /// A job's log: one activity's when one is named, the whole job's otherwise.
    /// Plain text, not JSON.
    pub async fn job_log(&self, project_key: &str, job_id: &str, activity: &str) -> Result<String> {
        let path = format!("/projects/{}/jobs/{}/log/", escape(project_key), escape(job_id));
        let q: &[(&str, &str)] = if activity.is_empty() { &[] } else { &[("activity", activity)] };
        let raw = self.get_bytes(&path, q).await?;
        Ok(String::from_utf8_lossy(&raw).into_owned())
    }
}

/// The end of a log, and the last of its lines that reads as an error — a
/// marker match, not an understanding: the line someone would scroll to.
pub fn log_tail(log: &str, n: usize) -> (Vec<String>, String) {
    let text = log.replace("\r\n", "\n");
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return (Vec::new(), String::new());
    }
    let err_line = (0..lines.len())
        .rev()
        .find(|&i| looks_like_error(lines[i]))
        .map(|i| format!("{}{}", lines[i].trim(), continuation(&lines[i + 1..])))
        .unwrap_or_default();
    let start = lines.len().saturating_sub(n);
    (lines[start..].iter().map(|l| l.to_string()).collect(), err_line)
}

/// The rest of an error message that runs over several lines, as a database's
/// does. It stops at the next log entry, at the stack trace, and after a few
/// lines in any case.
fn continuation(after: &[&str]) -> String {
    let mut b = String::new();
    for (i, l) in after.iter().enumerate() {
        let t = l.trim();
        if i == 3 || t.is_empty() || t.starts_with('[') || t.starts_with("at ") || looks_like_error(l) {
            break;
        }
        b.push('\n');
        b.push_str(t);
    }
    b
}

/// An exception named with its package, at the start of a line.
static JAVA_CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[a-z_][a-z0-9_]*\.)+([A-Z][A-Za-z0-9_$]*(?:Exception|Error)):").unwrap());

/// Drops the package from an exception that opens a message: thirty characters
/// of nothing in front, in a panel 286 px wide. The log keeps the whole name.
fn short_class(msg: &str) -> String {
    JAVA_CLASS.replace_all(msg, "$1:").into_owned()
}

fn looks_like_error(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty()
        && !t.starts_with("at ")
        && ["[ERROR]", " ERROR ", "Exception:", "Error:", "Caused by:"].iter().any(|m| t.contains(m))
}

// ---- what DSS last computed about a dataset ------------------------------------
//
// When it was built, how long it took, how many rows are in it — from DSS
// itself, per object, rather than reconstructed from the job history, which
// covers the last twenty builds of a project. The endpoint takes the partition
// as its last segment, and `NP` is what a non-partitioned dataset is called.
// An absent value is absent, never zero.

/// The handful of last-computed values worth putting on screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetMetrics {
    /// When the last build started, in epoch milliseconds; zero without metric.
    #[serde(skip_serializing_if = "is_zero")]
    pub built_at: i64,
    #[serde(rename = "buildMs", skip_serializing_if = "is_zero")]
    pub build_ms: i64,
    /// "ok" or "failed" — about the *last build*, not whether the data is still
    /// current, which nothing here can say.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub built: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub warnings: i64,
    pub warnings_present: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub records: i64,
    pub records_present: bool,
    /// Why there is nothing, rather than an empty answer read as "never built".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The request itself failed, which the note alone does not tell.
    #[serde(skip)]
    pub unreadable: bool,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl DatasetMetrics {
    pub fn is_empty(&self) -> bool {
        self.built_at == 0 && self.build_ms == 0 && self.built.is_empty() && !self.warnings_present && !self.records_present
    }
}

impl Client {
    /// The last computed values for one dataset. A failure costs the metrics and
    /// nothing else.
    pub async fn dataset_metrics(&self, project_key: &str, name: &str) -> DatasetMetrics {
        let path = format!("/projects/{}/datasets/{}/metrics/last/NP", escape(project_key), escape(name));
        let resp: Value = match self.get(&path, &[]).await {
            Ok(v) => v,
            Err(e) => {
                return DatasetMetrics { note: tr(format!("unreadable metrics: {e:#}"), format!("métriques illisibles : {e:#}")), unreadable: true, ..Default::default() };
            }
        };
        let mut out = DatasetMetrics::default();
        for m in resp.get("metrics").and_then(Value::as_array).into_iter().flatten() {
            let Some(last) = m.get("lastValues").and_then(Value::as_array).and_then(|l| l.first()) else { continue };
            let v = sv(last, "value").trim();
            if v.is_empty() {
                continue;
            }
            let id = m.get("metric").map(|x| sv(x, "id")).unwrap_or("");
            match id {
                "reporting:BUILD_START_DATE" => out.built_at = parse_metric_time(v, last.get("computed").and_then(Value::as_i64).unwrap_or(0)),
                "reporting:BUILD_DURATION" => out.build_ms = v.parse().unwrap_or(0),
                "reporting:BUILD_SUCCESS" => out.built = if v == "true" { "ok" } else { "failed" }.into(),
                "reporting:WARNING_COUNT" => {
                    if let Ok(n) = v.parse() {
                        out.warnings = n;
                        out.warnings_present = true;
                    }
                }
                "records:COUNT_RECORDS" => {
                    if let Ok(n) = v.parse() {
                        out.records = n;
                        out.records_present = true;
                    }
                }
                _ => {}
            }
        }
        if out.is_empty() {
            out.note = tr(
                "no build metric: this object was never built from this instance, or its metrics are not computed.",
                "aucune métrique de build : cet objet n'a jamais été construit depuis cette instance, ou ses métriques ne sont pas calculées.",
            )
            .into();
        }
        out
    }
}

/// The build date arrives as an ISO instant; the fallback is the moment the
/// metric was computed, which for a build metric is the build itself.
fn parse_metric_time(v: &str, computed: i64) -> i64 {
    chrono::DateTime::parse_from_rfc3339(v).map(|t| t.timestamp_millis()).unwrap_or(computed)
}

/// The job as a failure-explained answer, for callers that always want both.
pub async fn job_with_failure(c: &Client, project_key: &str, job_id: &str) -> Result<Job> {
    let mut job = c.job(project_key, job_id).await.map_err(|e| anyhow!(e))?;
    job.failure = c.explain_failure(project_key, &job).await;
    Ok(job)
}

#[cfg(test)]
mod tests;
