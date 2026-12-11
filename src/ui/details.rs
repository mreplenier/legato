//! What the inspector says about each object, read before anyone selects one.
//!
//! The inspector used to read a dataset's definition and metrics on selection,
//! and its build history on the first one: the panel opened with half its
//! lines and grew the rest a moment later, on every new object. The
//! definitions now travel with the flow — the listing they come from is
//! already read for the types — and what costs a request per dataset, the
//! metrics, is read here for the whole project at once, started by the flow
//! fetch itself and kept.
//!
//! One job per project and instance, shared: the page asks for it right after
//! the flow, and a second ask while it runs waits on the same reading rather
//! than starting another five hundred requests.

use crate::i18n::tr;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::Method;
use axum::response::Response;
use futures::StreamExt;
use serde::Serialize;

use super::loading::Progress;
use super::{CACHE_TTL, FireOnDrop, Params, Server, Signal, bad, elapsed_ms, fail, not_allowed, ok, param, project_key, within};
use crate::dss::build::DatasetMetrics;
use crate::dss::timing::{ObjectTiming, Timing};
use crate::dss::{self, Client};
use crate::model::{Detail, Graph, Node, NodeKind};

/// What the inspector shows about one object beyond the flow.
#[derive(Serialize, Clone, Debug, Default)]
pub(crate) struct NodeDetails {
    /// A dataset's lines when the flow did not carry them — an object of
    /// another project, whose definition is not in this listing.
    #[serde(skip_serializing_if = "no_lines")]
    pub details: Option<Vec<Detail>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<DatasetMetrics>,
    /// The object's line in the recent build history, which is the only source
    /// of an average over several builds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing: Option<ObjectTiming>,
    /// Why the definition could not be read, said in its place.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unread: String,
}

fn no_lines(d: &Option<Vec<Detail>>) -> bool {
    d.as_ref().is_none_or(Vec::is_empty)
}

/// Every object's details, by flow id.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DetailsResponse {
    pub project: String,
    pub nodes: HashMap<String, NodeDetails>,
    #[serde(rename = "readMs")]
    pub read_ms: i64,
}

pub(crate) struct DetailsJob {
    done: Signal,
    end: Mutex<Option<Ended>>,
    /// Stops the reading when a fresher one replaces it: a refresh in the
    /// middle of a thousand-dataset read would otherwise run two of them side
    /// by side, and the one nobody will ever ask for again would hold half the
    /// slots.
    abort: Mutex<Option<tokio::task::AbortHandle>>,
    /// How far the reading has got, for the loading indicator.
    pub prog: Arc<Progress>,
    client: Client,
    project: String,
    graph: Arc<Graph>,
    /// What the reading has got to so far. A click does not wait for the
    /// thousandth dataset to learn about the one it selected: it answers from
    /// here, or reads that one dataset itself, ahead of the rest.
    got: Mutex<Got>,
    /// Fired once the build history has been read, or has failed.
    timed: Signal,
}

struct Ended {
    at: Instant,
    resp: Arc<DetailsResponse>,
    /// The build history exactly as read, before any metric was added to it:
    /// the durations view starts from it rather than reading the same twenty
    /// jobs again. `None` when the history could not be read.
    timing: Option<Timing>,
}

#[derive(Default)]
struct Got {
    nodes: HashMap<String, NodeDetails>,
    /// Every dataset someone has started reading — a worker or a click —
    /// fired once it is in `nodes`. Whoever comes second waits on it rather
    /// than asking DSS a second time.
    claimed: HashMap<String, Signal>,
}

/// How long a reading of the whole project may run.
const DETAILS_DEADLINE: Duration = Duration::from_secs(5 * 60);

impl DetailsJob {
    fn finished_at(&self) -> Option<Instant> {
        self.end.lock().unwrap().as_ref().map(|e| e.at)
    }

    /// Running, or finished recently enough to answer from.
    fn usable(&self) -> bool {
        self.finished_at().is_none_or(|at| at.elapsed() <= CACHE_TTL)
    }

    /// Takes a dataset for reading. The first to ask gets a signal to fire once
    /// done; anyone after gets the first one's, to wait on.
    fn claim(&self, id: &str) -> Result<Signal, Signal> {
        let mut got = self.got.lock().unwrap();
        if let Some(sig) = got.claimed.get(id) {
            return Err(sig.clone());
        }
        let sig = Signal::default();
        got.claimed.insert(id.to_string(), sig.clone());
        Ok(sig)
    }

    /// Everything the inspector shows that the flow does not carry. Every
    /// failure is local: a dataset whose metrics cannot be read has a note
    /// saying so, and a project without a build history has no durations.
    ///
    /// The progress counts one step per dataset and one for the build history,
    /// which is what the reading costs in requests give or take the
    /// definitions.
    async fn read(self: &Arc<Self>) -> (DetailsResponse, Option<Timing>) {
        let start = Instant::now();
        let deadline = tokio::time::Instant::now() + DETAILS_DEADLINE;
        let datasets: Vec<Node> = self.graph.nodes.iter().filter(|n| n.kind == NodeKind::Dataset).cloned().collect();
        self.prog.add_total(datasets.len() as i64 + 1);

        let history = async {
            let _timed = FireOnDrop(self.timed.clone());
            let timing = self.client.timings(&self.project, 0).await;
            self.prog.step(timing.is_ok());
            match timing {
                Ok(t) => {
                    let mut got = self.got.lock().unwrap();
                    for o in &t.objects {
                        got.nodes.entry(o.r#ref.clone()).or_default().timing = Some(o.clone());
                    }
                    Some(t)
                }
                Err(e) => {
                    self.prog.set_note(tr(format!("build history unreadable: {e:#}"), format!("historique des builds illisible : {e:#}")));
                    None
                }
            }
        };
        // One reading per dataset, from a fixed set of workers rather than one
        // task each. The client's ceiling would hold the instance to the same
        // load either way, but a thousand reads waiting on it are a thousand
        // places ahead of any other background read that starts after this
        // one — the code index, or this project's next reading after a refresh.
        let reads = datasets.into_iter().map(|n| {
            let job = self.clone();
            async move {
                if let Ok(mine) = job.claim(&n.id) {
                    job.read_dataset(&n, mine).await;
                }
            }
        });
        let metrics = futures::stream::iter(reads).buffer_unordered(dss::DEFAULT_CONCURRENCY).collect::<Vec<()>>();
        let history = tokio::time::timeout_at(deadline, async { tokio::join!(history, metrics).0 }).await.ok().flatten();

        // A dataset a click took over is the click's to finish, and the answer
        // is not complete until it has.
        let pending: Vec<Signal> = self.got.lock().unwrap().claimed.values().cloned().collect();
        for sig in pending {
            let _ = tokio::time::timeout_at(deadline, sig.wait()).await;
        }
        let nodes = self.got.lock().unwrap().nodes.clone();
        (DetailsResponse { project: self.project.clone(), nodes, read_ms: elapsed_ms(start) }, history)
    }

    /// One dataset's metrics, and its definition when the flow did not carry
    /// it, then fires `done`.
    async fn read_dataset(&self, n: &Node, done: Signal) {
        let _done = FireOnDrop(done);
        let owner = if n.foreign_project.is_empty() { self.project.as_str() } else { n.foreign_project.as_str() };
        let name = n.id.strip_prefix(&format!("{owner}.")).unwrap_or(&n.id).to_string();
        let metrics = self.client.dataset_metrics(owner, &name).await;
        let (mut details, mut unread) = (None, String::new());
        if n.details.is_none() {
            match self.client.dataset_settings(owner, &name).await {
                Ok(settings) => details = Some(settings.details()),
                Err(e) => unread = tr(format!("unreadable: {e:#}"), format!("illisible : {e:#}")),
            }
        }
        self.prog.step(unread.is_empty() && !metrics.unreadable);
        // The first one is named, the inspector says the rest object by object.
        if !unread.is_empty() {
            self.prog.set_note(tr(format!("{name}: definition {unread}"), format!("{name} : définition {unread}")));
        } else if metrics.unreadable {
            self.prog.set_note(format!("{name} : {}", metrics.note));
        }
        let mut got = self.got.lock().unwrap();
        let d = got.nodes.entry(n.id.clone()).or_default();
        d.metrics = Some(metrics);
        d.details = details;
        d.unread = unread;
    }

    /// One object's details, without waiting for the rest of the project: what
    /// the reading already has, or the dataset read now, in the lane of what
    /// someone is waiting on. A recipe's details are its line in the build
    /// history, which is the reading's very first request.
    async fn object(self: &Arc<Self>, id: &str) -> Option<NodeDetails> {
        if let Some(n) = self.graph.node(id).filter(|n| n.kind == NodeKind::Dataset) {
            match self.claim(id) {
                Ok(mine) => {
                    // A task of its own rather than this request's: whoever
                    // waits on this claim — the reading itself, at its end —
                    // must not see it abandoned because the page moved on to
                    // another object.
                    let (job, n) = (self.clone(), n.clone());
                    let read = tokio::spawn(async move {
                        let _ = tokio::time::timeout(Duration::from_secs(60), job.read_dataset(&n, mine)).await;
                    });
                    let _ = read.await;
                }
                Err(theirs) => theirs.wait().await,
            }
        }
        self.timed.wait().await;
        self.got.lock().unwrap().nodes.get(id).cloned()
    }

    /// Waits for the reading to end, however it ends.
    pub(crate) async fn finished(&self) {
        self.done.wait().await
    }

    /// What a finished reading knows that the durations view would otherwise
    /// read again: the build history, as a copy the caller may write to, and
    /// every metric that could be read. `None` while it runs.
    pub(crate) fn history(&self) -> Option<(Timing, HashMap<String, DatasetMetrics>)> {
        let end = self.end.lock().unwrap();
        let end = end.as_ref()?;
        let timing = end.timing.clone()?;
        // A metric that could not be read is read again rather than reported
        // as unread on the strength of an earlier failure.
        let metrics = end
            .resp
            .nodes
            .iter()
            .filter_map(|(id, d)| d.metrics.as_ref().filter(|m| m.note.is_empty()).map(|m| (id.clone(), m.clone())))
            .collect();
        Some((timing, metrics))
    }
}

impl Server {
    /// The reading for this project, started unless a running or recent one
    /// exists. `fresh` starts one regardless: a flow read again means the
    /// project may have changed, and its details with it.
    pub(crate) fn start_details(&self, key: &str, client: &Client, project: &str, graph: Arc<Graph>, fresh: bool) -> Arc<DetailsJob> {
        let mut c = self.cache.write().unwrap();
        if let Some(job) = c.details.get(key)
            && !fresh
            && job.usable()
        {
            return job.clone();
        }
        let job = Arc::new(DetailsJob {
            done: Signal::default(),
            end: Mutex::new(None),
            abort: Mutex::new(None),
            prog: Arc::new(Progress::new()),
            client: client.clone(),
            project: project.to_string(),
            graph,
            got: Mutex::new(Got::default()),
            timed: Signal::default(),
        });
        if let Some(old) = c.details.get(key)
            && old.finished_at().is_none()
            && let Some(abort) = old.abort.lock().unwrap().take()
        {
            abort.abort();
        }
        c.details.insert(key.to_string(), job.clone());
        drop(c);

        // Not the request's task: the flow request that starts this is over
        // long before it is, and the page that asks next should find it done.
        // And in the background lane, since nobody is waiting on it yet and a
        // click meanwhile is.
        let worker = job.clone();
        let task = tokio::spawn(dss::background(async move {
            let _done = FireOnDrop(worker.done.clone());
            let (resp, timing) = worker.read().await;
            worker.prog.finish();
            *worker.end.lock().unwrap() = Some(Ended { at: Instant::now(), resp: Arc::new(resp), timing });
        }));
        *job.abort.lock().unwrap() = Some(task.abort_handle());
        job
    }

    /// The reading of this project that is running or recent enough to answer
    /// from, without starting one.
    pub(crate) fn recent_details(&self, key: &str) -> Option<Arc<DetailsJob>> {
        self.cache.read().unwrap().details.get(key).filter(|job| job.usable()).cloned()
    }

    pub(crate) fn details_job(&self, key: &str) -> Option<Arc<DetailsJob>> {
        self.cache.read().unwrap().details.get(key).cloned()
    }
}

/// The project's details, waiting for the reading the flow fetch started when
/// it is still running.
pub(crate) async fn handle_flow_details(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    let project = param(&q, "project").trim().to_string();
    if project.is_empty() {
        return bad(tr("project parameter required", "paramètre project requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.details(&client, &project, param(&q, "object")).await {
        Ok(Some(resp)) => ok(&*resp),
        Ok(None) => ok(&serde_json::Value::Null),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// What the inspector says of a project's objects beyond the flow — the
    /// metrics, the last builds — read once per project in the background.
    /// With `object`, only that one, without waiting for the rest. `None`
    /// when the reading ended without an answer.
    pub(crate) async fn details(&self, client: &Client, project: &str, object: &str) -> anyhow::Result<Option<Arc<DetailsResponse>>> {
        let s = self;
        let key = project_key(client, project);
        let mut job = match s.recent_details(&key) {
            Some(job) => job,
            None => {
                let graph = within(60, s.graph_for(client, project)).await?;
                s.start_details(&key, client, project, graph, false)
            }
        };

        // One object, for the inspector open on it: not worth waiting for
        // the whole project.
        if !object.is_empty() {
            let mut resp = DetailsResponse { project: project.to_string(), ..Default::default() };
            if let Some(d) = job.object(object).await {
                resp.nodes.insert(object.to_string(), d);
            }
            return Ok(Some(Arc::new(resp)));
        }

        // A refresh in the meantime aborts this reading and starts another;
        // what the aborted one managed is half an answer, so the wait moves
        // on to the one that replaced it.
        loop {
            job.done.wait().await;
            match s.details_job(&key) {
                Some(next) if !Arc::ptr_eq(&next, &job) => job = next,
                _ => return Ok(job.end.lock().unwrap().as_ref().map(|e| e.resp.clone())),
            }
        }
    }
}

#[cfg(test)]
mod tests;
