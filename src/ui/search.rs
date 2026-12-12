//! Searching the code of a whole instance.
//!
//! The index is per instance and built once, in the background, off each
//! project's recipe listing — which says which recipes are code. The first
//! search starts it and answers from what has arrived; the ones after answer
//! from more. Blocking until a thousand recipes have been read would put a
//! minute between a question and its first word, for an answer that is
//! perfectly usable at nine hundred as long as it says so.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};


use super::{Server, within};
use crate::dss::{self, Client};
use crate::dss::codesearch::{CodeIndex, CodeResult, SearchOptions};

/// How long an index is reused. Long, because code changes when someone edits
/// it and an edit made here updates the index in place; what this covers is
/// edits made elsewhere.
const CODE_INDEX_TTL: Duration = Duration::from_secs(30 * 60);

/// Bounds a background fill, so a cancelled or unreachable instance cannot
/// leave a task reading forever.
const INDEX_BUDGET: Duration = Duration::from_secs(10 * 60);

struct SearchIndex {
    ix: Arc<CodeIndex>,
    started: Instant,
    fill: tokio::task::AbortHandle,
}

#[derive(Default)]
pub(crate) struct SearchStore(Mutex<HashMap<String, SearchIndex>>);

impl SearchStore {
    /// The instance's index, or `None` when there is none, when the one there
    /// has gone stale, or when a fresh one was asked for. It registers
    /// nothing: an index is only installed once there is something to fill it
    /// with, so a failed first search cannot leave an empty one behind to be
    /// served for the next half hour.
    fn lookup(&self, instance: &str, fresh: bool) -> Option<Arc<CodeIndex>> {
        let by = self.0.lock().unwrap();
        by.get(instance).filter(|cur| !fresh && cur.started.elapsed() < CODE_INDEX_TTL).map(|cur| cur.ix.clone())
    }

    /// Puts an index in place and stops whatever was filling the one it
    /// replaces. The index and its fill go in together, so that a second
    /// request never sees one without the other.
    fn install(&self, instance: &str, ix: Arc<CodeIndex>, fill: tokio::task::AbortHandle) {
        let mut by = self.0.lock().unwrap();
        if let Some(cur) = by.insert(instance.to_string(), SearchIndex { ix, started: Instant::now(), fill }) {
            cur.fill.abort();
        }
    }

    /// Drops every index, which a settings change has to do: they are keyed by
    /// instance name and their contents depend on the URL and the key behind
    /// it.
    pub fn forget(&self) {
        for (_, cur) in self.0.lock().unwrap().drain() {
            cur.fill.abort();
        }
    }

    /// The instance's index if it has one, without starting anything. It is
    /// how a save updates the index it may not have built.
    pub fn known(&self, instance: &str) -> Option<Arc<CodeIndex>> {
        self.0.lock().unwrap().get(instance).map(|cur| cur.ix.clone())
    }
}

impl Server {
    /// `q` in the code of every recipe of the instance, answered from its
    /// index as it stands — started here when there is none, or a fresh one
    /// when `fresh`.
    pub(crate) async fn code_search(&self, client: &Client, q: &str, fresh: bool) -> anyhow::Result<CodeResult> {
        let instance = client.instance().name.clone();
        let ix = match self.search.lookup(&instance, fresh) {
            Some(ix) => ix,
            None => {
                // What to read, fetched *before* anything is registered: a
                // failure here must leave the store as it was, or the next
                // half hour of searches answers out of an index nothing will
                // ever fill.
                let (refs, lost) = within(180, client.instance_code_refs(0)).await?;
                let ix = Arc::new(CodeIndex::new());
                // A project that could not be read is a hole in every search
                // from now on, and there is no other screen that would say
                // so: the code search is the only thing here that reads the
                // whole instance.
                for l in &lost {
                    ix.mark_unread(&l.r#ref, &l.reason);
                }
                // Detached from the request: the fill outlives the search
                // that started it, which is the whole point of answering from
                // a partial index. In the background lane: every recipe of
                // the instance is read here, and a click meanwhile should not
                // wait for a slot behind them.
                let (filler, c) = (ix.clone(), client.clone());
                let fill = tokio::spawn(dss::background(async move {
                    let _ = tokio::time::timeout(INDEX_BUDGET, filler.fill(&c, refs)).await;
                }));
                self.search.install(&instance, ix.clone(), fill.abort_handle());
                ix
            }
        };
        Ok(ix.search(q.trim(), SearchOptions::default()))
    }
}
