//! One dataset listing per project, shared by everything that reads it.
//!
//! The listing carries every dataset's definition whole, schemas included,
//! which makes it the heaviest read of a project — and the flow, the column
//! index, a dataset's settings, a column trail, a removal plan, a draft and a
//! comparison all want it. Read separately, opening a project and then a panel
//! or two paid for it three or four times within a minute.
//!
//! Three rules keep the shared copy honest:
//!
//! - It is kept as the bytes DSS sent and decoded again for each reader. The
//!   definitions are maps, and a creation copies one and strips it; a decoded
//!   copy handed to two readers would let one's edits show in the other's.
//! - Any write this client makes to a project forgets that project's listing,
//!   before the write is even answered.
//! - A write made elsewhere is only seen once the copy ages out, or when a
//!   reader asks for a fresh one: reloading the flow does, through `fresh`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};

use super::{Client, Obj, escape, is_fresh, keep_lane};

/// How long a project's dataset listing is reused. The flow on screen is cached
/// as long, and a listing older than the flow drawn from it would be answering
/// about a project the user is no longer looking at.
pub const LISTING_TTL: Duration = Duration::from_secs(60);

type ListingResult = Result<Arc<Vec<u8>>, Arc<String>>;

struct Listing {
    read: Shared<BoxFuture<'static, ListingResult>>,
    /// When the read finished and whether it failed; `None` while it runs.
    done: Arc<Mutex<Option<(Instant, bool)>>>,
}

#[derive(Default)]
pub(crate) struct Listings {
    by_proj: Mutex<HashMap<String, Arc<Listing>>>,
}

impl Client {
    /// Every dataset definition of a project, as DSS lists them. The listing is
    /// shared: a recent one is decoded again rather than read again, and a
    /// reader arriving while it is being read waits for that read.
    pub async fn list_datasets(&self, project_key: &str) -> Result<Vec<Obj>> {
        let raw = self.dataset_listing(project_key).await?;
        Ok(serde_json::from_slice(&raw)?)
    }

    async fn dataset_listing(&self, project_key: &str) -> Result<Arc<Vec<u8>>> {
        let read = {
            let mut by_proj = self.listings.by_proj.lock().unwrap();
            if is_fresh() {
                // An explicit reload says the project changed behind this
                // client's back, and that goes for the recipes a trail kept.
                self.recipes.forget(project_key);
            }
            let stale = match by_proj.get(project_key) {
                None => true,
                Some(_) if is_fresh() => true,
                Some(l) => match *l.done.lock().unwrap() {
                    Some((at, failed)) => failed || at.elapsed() > LISTING_TTL,
                    None => false,
                },
            };
            if stale {
                let done = Arc::new(Mutex::new(None));
                let (client, key, mark) = (self.clone(), project_key.to_string(), done.clone());
                // Spawned rather than awaited in place: others may be waiting on
                // this read, and the first of them going away must not fail the
                // rest. Its lane is kept, so a prefetch's listing is still one.
                let task = tokio::spawn(keep_lane(async move {
                    let path = format!("/projects/{}/datasets/", escape(&key));
                    let got = tokio::time::timeout(Duration::from_secs(120), client.get_bytes(&path, &[]))
                        .await
                        .unwrap_or_else(|_| Err(anyhow!("dss: GET {path}: timed out")));
                    *mark.lock().unwrap() = Some((Instant::now(), got.is_err()));
                    got.map(Arc::new).map_err(|e| Arc::new(format!("{e:#}")))
                }));
                let read = async move { task.await.unwrap_or_else(|e| Err(Arc::new(e.to_string()))) }.boxed().shared();
                by_proj.insert(project_key.to_string(), Arc::new(Listing { read, done }));
            }
            by_proj[project_key].read.clone()
        };
        read.await.map_err(|e| anyhow!("{e}"))
    }

    /// Drops the listing of a project and what trails kept of its recipes. A
    /// read still running is dropped too: it may have been answered before the
    /// write landed, and the next reader starts its own.
    pub(crate) fn forget_project(&self, project_key: &str) {
        self.listings.by_proj.lock().unwrap().remove(project_key);
        self.recipes.forget(project_key);
    }
}

#[cfg(test)]
mod tests;
