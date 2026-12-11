//! The local application: a small JSON API over the DSS client, plus the
//! embedded frontend that consumes it.
//!
//! Everything heavy happens on this side. The frontend receives node positions
//! that are already final and only paints them, which is the whole reason a
//! large flow stays interactive here when it does not in a browser-side layout
//! engine.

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
mod page;
mod prefs;
mod presence;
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

use crate::i18n::tr;
use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use serde::Serialize;
use serde::de::DeserializeOwned;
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
    /// Guards the API. A local HTTP server is reachable from any page the user
    /// has open in a browser; requiring a header that only our own page knows
    /// blocks that, because a cross-origin request cannot set a custom header
    /// without a CORS preflight, which we never approve.
    token: String,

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
    presence: presence::Presence,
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
        let raw: [u8; 32] = rand::random();
        Ok(Server(Arc::new(Inner {
            token: hex::encode(raw),
            store: store.map(Arc::new),
            cfg: Mutex::new(Configured { cfg, clients: HashMap::new() }),
            cache: RwLock::new(Caches::default()),
            sql_refused: Default::default(),
            who: Default::default(),
            vars: Default::default(),
            search: Default::default(),
            prefs: Default::default(),
            presence: Default::default(),
            lists: Default::default(),
            exports: Default::default(),
            hist: Default::default(),
        })))
    }

    /// The session token the frontend must present.
    pub fn token(&self) -> &str {
        &self.token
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

    /// The HTTP routes.
    pub fn router(&self) -> Router {
        let api = Router::new()
            .route("/api/instances", get(handle_instances))
            .route("/api/projects", get(listing::handle_projects))
            .route("/api/flow", get(flow::handle_flow))
            .route("/api/flow/details", any(details::handle_flow_details))
            .route("/api/flow/loading", any(loading::handle_flow_loading))
            .route("/api/flow/stale", get(changes::handle_flow_stale))
            .route("/api/subflow", any(flow::handle_subflow))
            .route("/api/columns", get(flow::handle_columns))
            .route("/api/build", any(flow::handle_build))
            .route("/api/job", get(flow::handle_job))
            .route("/api/dataset", any(datasets::handle_dataset))
            .route("/api/dataset/rename", any(datasets::handle_dataset_rename))
            .route("/api/recipe", any(recipes::handle_recipe))
            .route("/api/recipe/rename", any(datasets::handle_recipe_rename))
            .route("/api/recipe/settings", any(recipes::handle_recipe_settings))
            .route("/api/recipe/schema", any(recipes::handle_recipe_schema))
            .route("/api/recipe/inputs", any(recipes::handle_recipe_inputs))
            .route("/api/recipe/format", any(editor::handle_format))
            .route("/api/recipe/scope", any(editor::handle_scope))
            .route("/api/sql/lint", any(editor::handle_lint))
            .route("/api/search/code", get(search::handle_code_search))
            .route("/api/variables", any(variables::handle_variables))
            .route("/api/dataset/data", get(rows::handle_dataset_data))
            .route("/api/dataset/count", get(rows::handle_dataset_count))
            .route("/api/diff/data", get(rows::handle_data_diff))
            .route("/api/recipe/run", any(run::handle_recipe_run))
            .route("/api/console", any(run::handle_console))
            .route("/api/console/run", any(run::handle_console_run))
            .route("/api/console/table", any(run::handle_console_table))
            .route("/api/scenarios", get(scenarios::handle_scenarios))
            .route("/api/scenario", any(scenarios::handle_scenario))
            .route("/api/scenario/run", any(scenarios::handle_scenario_run))
            .route("/api/scenario/create", any(scenarios::handle_scenario_create))
            .route("/api/changes", get(changes::handle_changes))
            .route("/api/create", any(create::handle_create))
            .route("/api/create/draft", any(create::handle_draft))
            .route("/api/dataset/schema", any(create::handle_dataset_schema))
            .route("/api/delete", any(remove::handle_remove))
            .route("/api/delete/plan", any(remove::handle_removal_plan))
            .route("/api/zone", any(remove::handle_zone))
            .route("/api/zone/move", any(remove::handle_zone_move))
            .route("/api/zone/plan", any(remove::handle_zone_plan))
            .route("/api/storage", any(storage::handle_storage))
            .route("/api/storage/plan", any(storage::handle_storage_plan))
            .route("/api/diff", any(diff::handle_diff))
            .route("/api/diff/recipe", any(diff::handle_recipe_diff))
            .route("/api/diff/dataset", any(diff::handle_dataset_diff))
            .route("/api/diff/scenario", any(diff::handle_scenario_diff))
            .route("/api/column-lineage", any(lineage::handle_column_lineage))
            .route("/api/doc/export", any(docexport::handle_doc_export))
            .route("/api/doc/open", any(docexport::handle_doc_open))
            .route("/api/history", any(history::handle_history))
            .route("/api/history/diff", any(history::handle_history_diff))
            .route("/api/history/restore", any(history::handle_history_restore))
            .route("/api/settings", any(settings::handle_settings))
            .route("/api/settings/test", any(settings::handle_test_connection))
            .route("/api/settings/snowflake-test", any(settings::handle_snowflake_test))
            .route("/api/tour", any(tour::handle_tour))
            .route("/api/timing", any(timing::handle_timing))
            .route("/api/prefs", any(prefs::handle_prefs))
            .route_layer(middleware::from_fn_with_state(self.clone(), guard));
        Router::new()
            .route("/", get(page::handle_index))
            .route("/static/{*path}", get(page::handle_static))
            .route("/api/session", get(presence::handle_session))
            .merge(api)
            .with_state(self.clone())
    }

    /// Runs the HTTP server until `stop` completes.
    pub async fn serve(&self, ln: tokio::net::TcpListener, stop: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        self.warm();
        let me = self.clone();
        axum::serve(ln, self.router())
            .with_graceful_shutdown(async move {
                stop.await;
                // Graceful shutdown waits for every connection, and a held
                // session never ends on its own: it is closed here, which also
                // tells its page rather than leaving it talking to a closed port.
                me.presence.close_all();
            })
            .await?;
        Ok(())
    }
}

/// Binds a loopback listener. Binding to 127.0.0.1 rather than to all
/// interfaces keeps the API off the network entirely; port 0 lets the OS pick
/// a free port so two instances of the tool can run side by side.
pub async fn listen(port: u16) -> Result<tokio::net::TcpListener> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    tokio::net::TcpListener::bind(addr).await.map_err(|e| anyhow!("listening on {addr}: {e}"))
}

fn same_token(got: &str, want: &str) -> bool {
    // Constant time over the expected length, so that a wrong guess does not
    // say how much of it was right.
    let (a, b) = (got.as_bytes(), want.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn local_origin(origin: &str) -> bool {
    origin.starts_with("http://127.0.0.1:") || origin.starts_with("http://localhost:")
}

/// Enforces the session token and rejects cross-origin callers.
async fn guard(State(s): State<Server>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let got = headers.get("X-Legato-Token").and_then(|v| v.to_str().ok()).unwrap_or("");
    if !same_token(got, &s.token) {
        return plain(StatusCode::FORBIDDEN, "invalid or missing session token");
    }
    // A browser sets Origin on cross-origin requests. Anything other than our
    // own origin is refused outright.
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
        && !origin.is_empty()
        && !local_origin(origin)
    {
        return plain(StatusCode::FORBIDDEN, "cross-origin requests are not allowed");
    }
    next.run(req).await
}

/// A text answer, as Go's http.Error writes one.
pub(crate) fn plain(status: StatusCode, msg: &str) -> Response {
    let mut resp = (status, format!("{msg}\n")).into_response();
    resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    resp.headers_mut().insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    resp
}

/// A JSON response.
pub(crate) fn json<T: Serialize + ?Sized>(status: StatusCode, body: &T) -> Response {
    match serde_json::to_vec(body) {
        Ok(mut raw) => {
            raw.push(b'\n');
            let mut resp = (status, raw).into_response();
            resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
            resp
        }
        Err(e) => {
            crate::journal!("ui: encoding response: {e}");
            plain(StatusCode::INTERNAL_SERVER_ERROR, "encoding response")
        }
    }
}

pub(crate) fn ok<T: Serialize + ?Sized>(body: &T) -> Response {
    json(StatusCode::OK, body)
}

/// The shape the frontend expects for a failure, so that it can show DSS's own
/// message instead of a generic one.
#[derive(Serialize, Default)]
pub(crate) struct ErrorResponse {
    pub error: String,
    /// An actionable next step when one can be inferred. A permission failure
    /// in this tool almost always means a specific right to request, and saying
    /// which one saves a support round trip.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

pub(crate) fn refuse(status: StatusCode, msg: impl Into<String>) -> Response {
    json(status, &ErrorResponse { error: msg.into(), hint: String::new() })
}

pub(crate) fn bad(msg: impl Into<String>) -> Response {
    refuse(StatusCode::BAD_REQUEST, msg)
}

pub(crate) fn not_allowed(allow: &'static str) -> Response {
    let mut resp = refuse(StatusCode::METHOD_NOT_ALLOWED, tr("method not allowed", "méthode non autorisée"));
    resp.headers_mut().insert(header::ALLOW, HeaderValue::from_static(allow));
    resp
}

/// A failure reaching DSS, with the status and hint its kind calls for.
pub(crate) fn fail(err: &anyhow::Error) -> Response {
    fail_as(err, format!("{err:#}"))
}

/// A failure reaching DSS told in other words, keeping the status and hint of
/// what it was.
pub(crate) fn fail_as(err: &anyhow::Error, msg: String) -> Response {
    let (status, resp) = failure(err, msg);
    json(status, &resp)
}

/// What `fail_as` answers, for a caller that is not a route.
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
    /// The failure as the page says it: the message, then the hint.
    pub(crate) fn said(&self) -> String {
        if self.hint.is_empty() { self.error.clone() } else { format!("{} — {}", self.error, self.hint) }
    }
}

/// DSS's own words for a failure, without the method and path this client
/// puts in front of them for its log.
pub(crate) fn dss_message(err: &anyhow::Error) -> String {
    dss::api_error(err).map(|e| e.message.clone()).unwrap_or_else(|| format!("{err:#}"))
}

/// A request body, or the refusal to send for one that does not parse.
pub(crate) fn body<T: DeserializeOwned>(raw: &Bytes) -> std::result::Result<T, Response> {
    serde_json::from_slice(raw).map_err(|e| bad(tr(format!("unreadable request body: {e}"), format!("corps de requête illisible: {e}"))))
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

/// A query parameter, trimmed of nothing: Go's `q.Get`.
pub(crate) type Params = axum::extract::Query<HashMap<String, String>>;

pub(crate) fn param<'a>(q: &'a HashMap<String, String>, key: &str) -> &'a str {
    q.get(key).map(String::as_str).unwrap_or("")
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

/// One configured instance, as the frontend sees it.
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

/// What /api/instances answers, and what the page is stamped with at load.
#[derive(Serialize, Clone, Debug)]
pub struct InstanceListing {
    pub instances: Vec<InstanceInfo>,
    pub default: String,
}

async fn handle_instances(State(s): State<Server>) -> Response {
    ok(&s.instance_listing())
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

pub(crate) fn header_str<'a>(h: &'a HeaderMap, name: impl header::AsHeaderName) -> &'a str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

pub(crate) fn elapsed_ms(since: Instant) -> i64 {
    since.elapsed().as_millis() as i64
}

#[cfg(test)]
pub(crate) mod tests;
