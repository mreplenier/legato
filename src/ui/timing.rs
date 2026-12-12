//! Where a project's build time goes.
//!
//! The durations come from DSS's own job history; the critical path needs the
//! flow as well, and that is the only reason this is not purely a pass-through.
//! The graph comes from the cache the flow view already filled, so asking for
//! the timings of a project that is on screen costs the job history and
//! nothing else.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::Serialize;
use tokio::time::{Instant, timeout_at};

use super::{Server, project_key};
use crate::dss::Client;
use crate::dss::timing::{Timing, critical_path, humanise};
use crate::model::{Graph, NodeKind};

/// The history, ready to paint.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TimingResponse {
    #[serde(flatten)]
    pub timing: Timing,
    // Said here rather than composed twice in the window: the same sentence goes
    // in the pill, the panel and the legend.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub total_text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub critical_text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub window_text: String,
    /// The longest single duration, which is what a heat scale is drawn
    /// against.
    #[serde(skip_serializing_if = "is_zero")]
    pub slowest: i64,
    /// This answer includes the per-dataset metrics.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deep: bool,
    /// The same answer rolled up, for the zoom where the cards are gone and the
    /// zone boxes are all there is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<ZoneTiming>,
}

/// One zone's share of the night.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ZoneTiming {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub total: i64,
    /// Share of the project's total, 0..1 — what the box fills itself to.
    pub share: f64,
    /// How much of the longest chain runs inside this zone: the number that
    /// says which zone to work on, whatever the rest of them cost.
    #[serde(skip_serializing_if = "is_zero")]
    pub critical: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub critical_text: String,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl Server {
    /// The durations of `project`'s last `jobs` builds (0: DSS's default),
    /// each dataset's metrics on top when `deep`, the critical path and the
    /// zones' shares.
    pub(crate) async fn timing(&self, client: &Client, project: &str, jobs: usize, deep: bool) -> anyhow::Result<TimingResponse> {
        // The metrics of each dataset on top of the history: without them the
        // durations view's total covers only the objects of the last twenty builds
        // and still reads as the cost of a whole run. Not the default, since
        // nothing else asks for it.
        let deadline = Instant::now() + Duration::from_secs(if deep { 600 } else { 120 });

        // The inspector's prefetch has already read the default history and every
        // dataset's metrics. A deep reading waits for it rather than doubling it,
        // and a shallow one takes it only if it is done.
        let mut found = None;
        if jobs == 0
            && let Some(job) = self.recent_details(&project_key(client, project))
        {
            if deep {
                let _ = timeout_at(deadline, job.finished()).await;
            }
            found = job.history();
        }
        let (mut timing, have) = match found {
            Some(f) => f,
            None => match timeout_at(deadline, client.timings(project, jobs)).await {
                Ok(Ok(t)) => (t, HashMap::new()),
                Ok(Err(e)) => return Err(e),
                Err(_) => anyhow::bail!("context deadline exceeded"),
            },
        };

        // The flow, for the critical path and, when deep, for which datasets to
        // ask: a project without history still has objects whose metrics say
        // something.
        let graph = timeout_at(deadline, self.graph_for(client, project)).await.ok().and_then(Result::ok);
        let mut datasets = 0;
        if let Some(g) = &graph {
            let refs: Vec<String> =
                g.nodes.iter().filter(|n| n.kind != NodeKind::Recipe && n.foreign_project.is_empty()).map(|n| n.id.clone()).collect();
            datasets = refs.len();
            if deep {
                let _ = timeout_at(deadline, client.add_metrics(project, &mut timing, &refs, &have)).await;
            }
        }
        timing.describe(datasets);

        let durations: HashMap<String, i64> = timing.objects.iter().map(|o| (o.r#ref.clone(), o.last_ms)).collect();
        let slowest = timing.objects.iter().map(|o| o.last_ms).max().unwrap_or(0).max(0);
        if let Some(g) = &graph
            && !durations.is_empty()
        {
            (timing.critical, timing.critical_ms) = critical_path(g, &durations);
        }
        let zones = zone_timings(graph.as_deref(), &timing, &durations);
        Ok(TimingResponse {
            total_text: humanise(timing.total),
            critical_text: humanise(timing.critical_ms),
            window_text: humanise(timing.window),
            timing,
            slowest,
            deep,
            zones,
        })
    }
}

/// The durations rolled up per flow zone: at the scale people reorganise a
/// project at, which part of it is the night.
fn zone_timings(graph: Option<&Graph>, timing: &Timing, durations: &HashMap<String, i64>) -> Vec<ZoneTiming> {
    let Some(graph) = graph.filter(|_| timing.total != 0) else {
        return vec![];
    };
    let on_path: HashSet<&String> = timing.critical.iter().collect();
    let mut totals: HashMap<&str, (i64, i64)> = HashMap::new();
    for n in &graph.nodes {
        let d = durations.get(&n.id).copied().unwrap_or(0);
        if d == 0 {
            continue;
        }
        let t = totals.entry(&n.zone).or_default();
        t.0 += d;
        if on_path.contains(&n.id) {
            t.1 += d;
        }
    }
    let mut out: Vec<ZoneTiming> = totals
        .into_iter()
        .map(|(id, (total, critical))| ZoneTiming {
            id: id.to_string(),
            name: graph.zones.iter().find(|z| z.id == id).map(|z| z.name.clone()).unwrap_or_default(),
            total,
            share: total as f64 / timing.total as f64,
            critical,
            text: humanise(total),
            critical_text: if critical > 0 { humanise(critical) } else { String::new() },
        })
        .collect();
    // Heaviest first, so a caller that only shows a few shows the ones that
    // matter. Ties by id, where Go's order was the map's.
    out.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.id.cmp(&b.id)));
    out
}
