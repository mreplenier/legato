//! What the native window asks of DSS, in process: the flow laid out, its
//! caches, the readings started with it, and every action, each a method of
//! `Server`. The window receives node positions that are already final and only
//! paints them.

pub(crate) mod changes;
pub(crate) mod create;
pub(crate) mod datasets;
pub(crate) mod details;
pub(crate) mod diff;
pub(crate) mod docexport;
pub(crate) mod editor;
pub(crate) mod flow;
pub(crate) mod history;
pub(crate) mod lineage;
pub(crate) mod listing;
pub(crate) mod loading;
mod prefs;
pub(crate) mod recipes;
pub(crate) mod remove;
pub(crate) mod rows;
pub(crate) mod run;
pub(crate) mod scenarios;
mod search;
pub(crate) mod settings;
mod snowflake;
pub(crate) mod storage;
pub(crate) mod timing;
pub(crate) mod tour;
pub(crate) mod variables;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use reqwest::StatusCode;
use serde::Serialize;
use tokio::sync::watch;

use crate::config::{Config, Instance, Secrets};
use crate::dss::{self, Client};
use crate::secret::Store;

pub use flow::{FlowNode, FlowResponse, FlowStats};

/// How long a fetched flow is reused. A flow's shape changes when someone
/// edits the project, which is minutes-to-hours work, so a short TTL keeps the
/// view fresh without making navigation feel sluggish.
pub const CACHE_TTL: Duration = Duration::from_secs(60);

/// The local application server. Cheap to clone: clones share everything.
#[derive(Clone)]
pub struct Server(Arc<Inner>);

pub struct Inner {
    /// API keys and the GitLab token. May be absent, which the settings panel
    /// surfaces as "keys entered here will not be kept".
    store: Option<Arc<Store>>,

    /// The configuration and the clients built from it, together: replacing
    /// one must drop the other in the same critical section, or a request in
    /// flight could pick up a client for an instance that no longer exists.
    cfg: Mutex<Configured>,

    /// Computed layouts, column indexes and inspector readings, by
    /// "instance/project". Fetching a flow costs a round trip to DSS, so a
    /// repeat visit to the same project should be instant.
    cache: RwLock<Caches>,

    /// The connections whose query API refused the key, by instance and
    /// connection: a right that is missing now is missing on the next read
    /// too, and asking again would add a round trip to every filtered read
    /// before it falls back to DSS anyway.
    sql_refused: Mutex<HashMap<String, String>>,

    who: changes::Whoamis,
    /// Each project's variables, for the recipe editor's lookups.
    vars: variables::VarCache,
    /// One code index per instance. Separate from the caches because it is
    /// filled in the background and outlives the request that started it.
    search: search::SearchStore,
    pub(crate) prefs: prefs::Prefs,
    lists: listing::Listings,
    exports: docexport::Exports,
    hist: history::Histories,
}

struct Configured {
    cfg: Config,
    clients: HashMap<String, Client>,
}

#[derive(Default)]
struct Caches {
    flows: HashMap<String, flow::CachedFlow>,
    columns: HashMap<String, flow::CachedColumns>,
    details: HashMap<String, Arc<details::DetailsJob>>,
}

impl std::ops::Deref for Server {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Server {
    /// Builds a server. `store` may be absent, in which case secrets are read
    /// from the environment and the config file only.
    pub fn new(cfg: Config, store: Option<Store>) -> Result<Server> {
        Ok(Server(Arc::new(Inner {
            store: store.map(Arc::new),
            cfg: Mutex::new(Configured { cfg, clients: HashMap::new() }),
            cache: RwLock::new(Caches::default()),
            sql_refused: Default::default(),
            who: Default::default(),
            vars: Default::default(),
            search: Default::default(),
            prefs: Default::default(),
            lists: Default::default(),
            exports: Default::default(),
            hist: Default::default(),
        })))
    }

    fn secrets(&self) -> Option<&dyn Secrets> {
        self.store.as_deref().map(|s| s as &dyn Secrets)
    }

    pub(crate) fn config(&self) -> Config {
        self.cfg.lock().unwrap().cfg.clone()
    }

    /// A cached DSS client for an instance.
    pub(crate) fn client(&self, name: &str) -> Result<Client> {
        let mut c = self.cfg.lock().unwrap();
        let inst = c.cfg.instance(name)?;
        // Resolved by canonical name rather than by the requested one, so that
        // "" and "dev" share a client instead of building two.
        if let Some(client) = c.clients.get(&inst.name) {
            return Ok(client.clone());
        }
        let (key, _) = inst.resolve_api_key(self.secrets())?;
        let client = Client::with_key(inst.clone(), &key, dss::Options::default())?;
        client.set_direct(self.snowflake_route(&c.cfg.snowflake));
        c.clients.insert(inst.name.clone(), client.clone());
        Ok(client)
    }
}

/// A failure in DSS's own words rather than a generic one, with what to do
/// about it.
#[derive(Serialize, Default)]
pub(crate) struct ErrorResponse {
    pub error: String,
    /// An actionable next step when one can be inferred. A permission failure
    /// in this tool almost always means a specific right to request, and saying
    /// which one saves a support round trip.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

/// A failure reaching DSS, with the status and hint its kind calls for: a
/// refused right says which one to ask for.
pub(crate) fn failure(err: &anyhow::Error, msg: String) -> (StatusCode, ErrorResponse) {
    let mut status = StatusCode::BAD_GATEWAY;
    let mut resp = ErrorResponse { error: msg, hint: String::new() };
    if dss::is_forbidden(err) {
        status = StatusCode::FORBIDDEN;
        resp.hint = "The API key lacks permission. Reading a flow needs READ_CONF on the project.".into();
    } else if dss::is_not_found(err) {
        status = StatusCode::NOT_FOUND;
        resp.hint = "Check the project key: DSS keys are case-sensitive and usually uppercase.".into();
    }
    (status, resp)
}

impl ErrorResponse {
    /// The failure as the window says it: the message, then the hint.
    pub(crate) fn said(&self) -> String {
        if self.hint.is_empty() { self.error.clone() } else { format!("{} — {}", self.error, self.hint) }
    }
}

/// DSS's own words for a failure, without the method and path this client
/// puts in front of them for its log.
pub(crate) fn dss_message(err: &anyhow::Error) -> String {
    dss::api_error(err).map(|e| e.message.clone()).unwrap_or_else(|| format!("{err:#}"))
}

/// `f`, given up on after `secs`: what a request context's deadline was to the
/// Go client.
/// Opens `url` with whatever the system opens links with.
pub fn open_in_browser(url: &str) -> Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    cmd.arg(url).spawn()?;
    Ok(())
}

pub(crate) async fn within<T>(secs: u64, f: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(Duration::from_secs(secs), f).await.unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
}

/// The time now as RFC 3339, in local time, as Go's time.RFC3339 writes it.
pub(crate) fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Something that happens once and can be waited for: a closed channel.
#[derive(Clone)]
pub struct Signal(Arc<watch::Sender<bool>>);

impl Default for Signal {
    fn default() -> Self {
        Signal(Arc::new(watch::channel(false).0))
    }
}

impl Signal {
    pub fn fire(&self) {
        self.0.send_replace(true);
    }
    pub async fn wait(&self) {
        let mut rx = self.0.subscribe();
        let _ = rx.wait_for(|v| *v).await;
    }
}

/// Fires its signal however the task holding it ends — finished, failed or
/// aborted — as a deferred close does.
pub(crate) struct FireOnDrop(pub Signal);

impl Drop for FireOnDrop {
    fn drop(&mut self) {
        self.0.fire();
    }
}

// ---- instances ----

/// One configured instance, as the window sees it.
#[derive(Serialize, Clone, Debug)]
pub struct InstanceInfo {
    pub name: String,
    pub url: String,
    pub role: String,
    pub writable: bool,
    #[serde(rename = "hasKey")]
    pub has_key: bool,
    /// Where a working key came from, which matters when several are
    /// configured and one of them is stale.
    #[serde(rename = "keySource", skip_serializing_if = "String::is_empty")]
    pub key_source: String,
}

/// The configured instances, and which one opens by default.
#[derive(Serialize, Clone, Debug)]
pub struct InstanceListing {
    pub instances: Vec<InstanceInfo>,
    pub default: String,
}

impl Server {
    fn instance_listing(&self) -> InstanceListing {
        let cfg = self.config();
        let instances = cfg
            .instances
            .iter()
            .map(|inst| {
                let (has_key, key_source) = match inst.resolve_api_key(self.secrets()) {
                    Ok((_, source)) => (true, source),
                    Err(_) => (false, String::new()),
                };
                InstanceInfo {
                    name: inst.name.clone(),
                    url: inst.url.clone(),
                    role: inst.role.as_str().to_string(),
                    writable: inst.writable(),
                    has_key,
                    key_source,
                }
            })
            .collect();
        InstanceListing { instances, default: cfg.default_instance }
    }

    /// `comparableInstances`: the others, those with a key that works.
    pub(crate) fn comparable(&self, current: &str) -> Vec<String> {
        self.instance_listing().instances.into_iter().filter(|i| i.name != current && i.has_key).map(|i| i.name).collect()
    }
}

/// Why an instance may not be written to from here, or `None` when it may: a
/// design node is where a project is edited, and an automation node is where a
/// bundle is run.
pub(crate) fn read_only(inst: &Instance) -> Option<String> {
    (!inst.writable()).then(|| format!("L'instance {} est en lecture seule (rôle {}).", inst.name, inst.role.as_str()))
}

/// A name usable as a path segment on every system: what is not plain ASCII
/// becomes `_`, and leading or trailing dots go. Instance names come from the
/// configuration and project keys from DSS; neither may climb out of a folder.
pub(crate) fn safe_name(name: &str) -> String {
    name.trim_matches('.').chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect()
}

/// The key every per-project cache is held under.
pub(crate) fn project_key(client: &Client, project: &str) -> String {
    format!("{}/{}", client.instance().name, project)
}

pub(crate) fn elapsed_ms(since: Instant) -> i64 {
    since.elapsed().as_millis() as i64
}

#[cfg(test)]
pub(crate) mod tests;
