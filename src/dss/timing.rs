//! How long things take: what each object of the flow last cost to build, what a
//! full run costs, and the chain that decides when it finishes.
//!
//! Durations come from the project's past jobs — each activity names what it
//! wrote and when it started and ended — and, on an explicit request, from each
//! dataset's own metrics, which reach the objects the job history does not.

use crate::i18n::tr;
use std::collections::HashMap;

use anyhow::Result;
use futures::future::join_all;
use serde::Serialize;
use serde_json::Value;

use super::build::{DatasetMetrics, activity_target, find_activities};
use super::{Client, escape, first_non_empty};
use crate::model::Graph;

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn is_zero_u(n: &usize) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What the project's builds cost.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub project: String,
    /// How many past builds were read, and the span they cover in ms: an average
    /// over three builds from this morning and one over twenty from last month
    /// are different claims.
    pub jobs: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub window: i64,
    #[serde(serialize_with = "super::null_empty")]
    pub objects: Vec<ObjectTiming>,
    /// How many objects got their duration from their own metrics.
    #[serde(skip_serializing_if = "is_zero_u")]
    pub from_metrics: usize,
    /// How many datasets still have no duration after everything that was asked:
    /// a total that covers a third of a project and looks like a whole one is the
    /// sort of number people plan around.
    #[serde(skip_serializing_if = "is_zero_u")]
    pub unread: usize,
    /// In words, what the total covers.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub coverage: String,
    /// What one full run costs, as the sum of what each object last took; the
    /// critical chain and its length are what to compare it against.
    pub total: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub critical: Vec<String>,
    #[serde(rename = "criticalMs", skip_serializing_if = "is_zero")]
    pub critical_ms: i64,
}

/// One object's durations.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectTiming {
    pub r#ref: String,
    pub runs: usize,
    #[serde(rename = "lastMs")]
    pub last_ms: i64,
    #[serde(rename = "meanMs")]
    pub mean_ms: i64,
    #[serde(rename = "maxMs")]
    pub max_ms: i64,
    /// When the most recent of those runs finished.
    #[serde(skip_serializing_if = "is_zero")]
    pub last_at: i64,
    /// The duration is its last build's, read from its own metrics: one value,
    /// so no mean and no maximum — a mean repeating it would present one
    /// measurement as an average of measurements.
    #[serde(skip_serializing_if = "is_false")]
    pub from_metric: bool,
}

/// One past job.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct JobSummary {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub start: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub end: i64,
}

fn sv<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for k in path {
        cur = cur.get(*k).unwrap_or(&Value::Null);
    }
    cur.as_str().unwrap_or("")
}

fn iv(v: &Value, path: &[&str]) -> i64 {
    let mut cur = v;
    for k in path {
        cur = cur.get(*k).unwrap_or(&Value::Null);
    }
    cur.as_i64().or_else(|| cur.as_f64().map(|f| f as i64)).unwrap_or(0)
}

fn first_non_zero(values: &[i64]) -> i64 {
    values.iter().copied().find(|v| *v != 0).unwrap_or(0)
}

/// How many past builds are read at most.
const MAX_TIMING_JOBS: usize = 20;

impl Client {
    /// The project's past jobs, newest first by start time: the order DSS lists
    /// them in is not documented and has changed. Fields have moved between the
    /// entry and a nested `def` across versions, so all spellings are read.
    pub async fn list_jobs(&self, project_key: &str) -> Result<Vec<JobSummary>> {
        let raw: Vec<Value> = self.get(&format!("/projects/{}/jobs/", escape(project_key)), &[]).await?;
        let mut out: Vec<JobSummary> = raw
            .iter()
            .filter_map(|e| {
                let id = first_non_empty(&[sv(e, &["id"]), sv(e, &["jobId"]), sv(e, &["def", "id"]), sv(e, &["baseStatus", "jobId"])]);
                if id.is_empty() {
                    return None;
                }
                Some(JobSummary {
                    id: id.into(),
                    name: first_non_empty(&[sv(e, &["def", "name"]), sv(e, &["name"])]).into(),
                    state: first_non_empty(&[sv(e, &["stableState"]), sv(e, &["state"]), sv(e, &["baseStatus", "state"])]).to_uppercase(),
                    start: first_non_zero(&[iv(e, &["startTime"]), iv(e, &["baseStatus", "startTime"])]),
                    end: first_non_zero(&[iv(e, &["endTime"]), iv(e, &["baseStatus", "endTime"])]),
                })
            })
            .collect();
        out.sort_by(|a, b| b.start.cmp(&a.start));
        Ok(out)
    }

    /// What each object one job wrote took, and when the job's last step ended.
    async fn job_durations(&self, project_key: &str, job_id: &str) -> Result<(HashMap<String, i64>, i64)> {
        let raw: Value = self.get(&format!("/projects/{}/jobs/{}/", escape(project_key), escape(job_id)), &[]).await?;
        let mut out: HashMap<String, i64> = HashMap::new();
        let mut last = 0;
        for (_, a) in find_activities(&raw).0 {
            let target = activity_target(&a, project_key);
            let (start, end) = (iv(&a, &["startTime"]), iv(&a, &["endTime"]));
            if target.is_empty() || start <= 0 || end <= start {
                continue;
            }
            // The longest, when an object was written more than once in the same
            // job: what it costs to build, not what a retry of it cost.
            let d = out.entry(target).or_insert(0);
            *d = (*d).max(end - start);
            last = last.max(end);
        }
        Ok((out, last))
    }

    /// The durations of the last builds that finished, read together. A job that
    /// failed halfway says how long its steps took before it stopped, which is
    /// not how long they take.
    pub async fn timings(&self, project_key: &str, want: usize) -> Result<Timing> {
        let want = if want == 0 || want > MAX_TIMING_JOBS { MAX_TIMING_JOBS } else { want };
        let done: Vec<JobSummary> =
            self.list_jobs(project_key).await?.into_iter().filter(|j| j.state == "DONE" || j.state == "SUCCESS").take(want).collect();
        let mut out = Timing { project: project_key.into(), jobs: done.len(), ..Default::default() };
        if done.is_empty() {
            return Ok(out);
        }
        out.window = done[0].end - done[done.len() - 1].start;
        let runs = join_all(done.iter().map(|j| self.job_durations(project_key, &j.id))).await;
        #[derive(Default)]
        struct Acc {
            runs: usize,
            sum: i64,
            max: i64,
            last: i64,
            last_at: i64,
        }
        let mut by_ref: HashMap<String, Acc> = HashMap::new();
        // Newest first, so the first duration seen for an object is its last.
        for (durations, at) in runs.into_iter().flatten() {
            for (r, d) in durations {
                let a = by_ref.entry(r).or_default();
                a.runs += 1;
                a.sum += d;
                a.max = a.max.max(d);
                if a.last == 0 {
                    a.last = d;
                    a.last_at = at;
                }
            }
        }
        for (r, a) in by_ref {
            out.total += a.last;
            out.objects.push(ObjectTiming {
                r#ref: r,
                runs: a.runs,
                last_ms: a.last,
                mean_ms: a.sum / a.runs as i64,
                max_ms: a.max,
                last_at: a.last_at,
                from_metric: false,
            });
        }
        sort_timings(&mut out.objects);
        Ok(out)
    }

    /// Fills in the objects the job history did not reach, from each dataset's
    /// own metrics — one read per dataset, which is why nothing calls it on its
    /// own: it is what an explicit, armed action asks for. `have` is the metrics
    /// already read. An object timed by the history keeps that timing: the two
    /// agree, and the history carries a mean and a maximum.
    pub async fn add_metrics(&self, project_key: &str, t: &mut Timing, datasets: &[String], have: &HashMap<String, DatasetMetrics>) {
        let known: std::collections::HashSet<&String> = t.objects.iter().map(|o| &o.r#ref).collect();
        let missing: Vec<String> = datasets.iter().filter(|d| !known.contains(d)).cloned().collect();
        let found = join_all(missing.iter().map(|r| async move {
            match have.get(r) {
                Some(m) => m.clone(),
                None => self.dataset_metrics(project_key, r).await,
            }
        }))
        .await;
        for (r, m) in missing.iter().zip(found) {
            if m.build_ms <= 0 {
                continue;
            }
            t.objects.push(ObjectTiming {
                r#ref: r.clone(),
                runs: 1,
                last_ms: m.build_ms,
                last_at: m.built_at,
                from_metric: true,
                ..Default::default()
            });
            t.total += m.build_ms;
            t.from_metrics += 1;
        }
        sort_timings(&mut t.objects);
        t.unread = missing.len() - t.from_metrics;
    }
}

impl Timing {
    /// In words, what the total covers, once everything that was going to be
    /// read has been.
    pub fn describe(&mut self, datasets: usize) {
        let timed = self.objects.len();
        self.coverage = if timed == 0 {
            tr(
                "no build read: this project has no history, and none of its objects carries a duration metric.",
                "aucun build lu : ce projet n'a pas d'historique, et aucun de ses objets ne porte de métrique de durée.",
            )
            .into()
        } else if self.from_metrics > 0 {
            let (builds, jobs, metrics) = (timed - self.from_metrics, self.jobs, self.from_metrics);
            let mut s = tr(
                format!("{timed} objects timed: {builds} by the last {jobs} builds, {metrics} by their metrics."),
                format!("{timed} objets datés : {builds} par les {jobs} derniers builds, {metrics} par leurs métriques."),
            );
            if self.unread > 0 {
                let n = self.unread;
                s += &tr(format!(" {n} were never built or carry no metric."), format!(" {n} n'ont jamais été construits ou ne portent pas de métrique."));
            }
            s
        } else if datasets > timed {
            let (jobs, rest) = (self.jobs, datasets - timed);
            tr(
                format!("{timed} objects timed, those the last {jobs} builds touched. The rest of the project — {rest} objects — was not in them: this total does not cover a full run."),
                format!("{timed} objets datés, ceux que les {jobs} derniers builds ont touchés. Le reste du projet — {rest} objets — n'y était pas : ce total ne couvre pas un run complet."),
            )
        } else {
            tr(format!("{timed} objects timed, over the last {} builds.", self.jobs), format!("{timed} objets datés, sur les {} derniers builds.", self.jobs))
        };
    }
}

/// Slowest first: the list is read to find where the time goes.
fn sort_timings(objects: &mut [ObjectTiming]) {
    objects.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then_with(|| a.r#ref.cmp(&b.r#ref)));
}

/// The longest chain of durations through the flow: a full build finishes when
/// its slowest chain does, so this is the only part of the flow where making
/// something faster makes the build faster. One pass in topological order.
pub fn critical_path(g: &Graph, durations: &HashMap<String, i64>) -> (Vec<String>, i64) {
    // A cycle means the flow is not a flow: refusing beats a loop travelled once.
    let Some(order) = topological(g) else { return (Vec::new(), 0) };
    let mut up: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &g.edges {
        up.entry(e.to.as_str()).or_default().push(e.from.as_str());
    }
    let mut cost: HashMap<&str, i64> = HashMap::new();
    let mut from: HashMap<&str, &str> = HashMap::new();
    let (mut best, mut best_cost) = ("", 0);
    for r in order {
        let (mut best_in, mut best_pred) = (0, "");
        for &pred in up.get(r).map(Vec::as_slice).unwrap_or(&[]) {
            let c = cost.get(pred).copied().unwrap_or(0);
            if c > best_in {
                best_in = c;
                best_pred = pred;
            }
        }
        let c = best_in + durations.get(r).copied().unwrap_or(0);
        cost.insert(r, c);
        from.insert(r, best_pred);
        if c > best_cost {
            best = r;
            best_cost = c;
        }
    }
    if best_cost == 0 {
        return (Vec::new(), 0);
    }
    let mut path = Vec::new();
    let mut r = best;
    while !r.is_empty() {
        path.push(r.to_string());
        r = from.get(r).copied().unwrap_or("");
    }
    path.reverse();
    (path, best_cost)
}

/// The graph ordered so every object comes after what it depends on, seeded in
/// the graph's own node order so the same graph gives the same path twice.
fn topological(g: &Graph) -> Option<Vec<&str>> {
    let mut indegree: HashMap<&str, usize> = g.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut down: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &g.edges {
        down.entry(e.from.as_str()).or_default().push(e.to.as_str());
        *indegree.entry(e.to.as_str()).or_default() += 1;
    }
    let mut queue: std::collections::VecDeque<&str> =
        g.nodes.iter().filter(|n| indegree[n.id.as_str()] == 0).map(|n| n.id.as_str()).collect();
    let mut out = Vec::with_capacity(g.nodes.len());
    while let Some(r) = queue.pop_front() {
        out.push(r);
        for &next in down.get(r).map(Vec::as_slice).unwrap_or(&[]) {
            let d = indegree.get_mut(next).unwrap();
            *d -= 1;
            if *d == 0 {
                queue.push_back(next);
            }
        }
    }
    (out.len() == g.nodes.len()).then_some(out)
}

/// A duration said out loud, the same sentence in the panel, the inspector and
/// the legend.
pub fn humanise(ms: i64) -> String {
    match ms {
        ..=0 => String::new(),
        1..=999 => format!("{ms} ms"),
        1000..=59_999 => format!("{:.1} s", ms as f64 / 1000.0),
        60_000..=3_599_999 => format!("{} min {:02} s", ms / 60_000, (ms % 60_000) / 1000),
        _ => format!("{} h {:02} min", ms / 3_600_000, (ms % 3_600_000) / 60_000),
    }
}

#[cfg(test)]
mod tests;
