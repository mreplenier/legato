//! A client for the Dataiku DSS public API, and every read built on it.
//!
//! Authentication is HTTP Basic with the API key as the username and an empty
//! password, which is the documented scheme for DSS 12.
//!
//! DSS documents neither rate limits nor pagination, and its list endpoints
//! return complete arrays. Since reading a project means one request per
//! recipe, this client imposes its own concurrency ceiling rather than trusting
//! an undocumented absence of limits.
//!
//! Some endpoints this tool needs (the flow graph, flow zones, project
//! settings) are called by Dataiku's own Python client but are absent from the
//! published REST reference, so they carry no stability contract. They are
//! marked as such at each call site.
//!
//! Where the Go client threads a `context.Context` through every call, this one
//! relies on what async Rust gives for free: a caller that gives up drops the
//! future, and everything it was waiting on — the semaphore slot, the request,
//! the retry sleep — goes with it. The two context values the Go client carried
//! (a background read, a fresh read) are task-locals, see `background`.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::config::Instance;

mod flow;
pub mod build;
pub mod codesearch;
pub mod coltrace;
pub mod coltracesite;
pub mod completion;
pub mod scope;
pub mod sqllint;
pub mod sqlcols;
pub mod storage;
pub mod sqlexpr;
pub mod sqlformat;
pub mod sqlrules;
pub mod sqltext;
#[cfg(test)]
pub(crate) mod golden;
#[cfg(test)]
pub(crate) mod fake;
mod listing;
mod recipememo;

pub mod create;
pub mod data;
pub mod datadiff;
pub mod datasets;
pub mod delete;
pub mod diff;
pub mod draft;
pub mod history;
pub mod projects;
pub mod rowfilter;
pub mod sampleprofile;
pub mod scenariodiff;
pub mod scenariomap;
pub mod scenarios;
pub mod schema;
pub mod script;
pub mod sqlerror;
pub mod tablesql;
pub mod timeline;
pub mod timing;
pub mod variables;
pub mod zones;

pub use data::QueryTarget;
pub use flow::*;
pub use listing::*;
pub use projects::Column;

/// A JSON object read from DSS and written back with only the changed fields
/// replaced: see the round-trip rule. Keys keep the order DSS sent them in.
pub type Obj = serde_json::Map<String, Value>;

/// The in-flight request ceiling for one instance. Eight is high enough to read
/// a large project quickly and low enough not to look like an attack to an
/// instance that is also serving its web UI.
pub const DEFAULT_CONCURRENCY: usize = 8;

/// Something that reads a query's rows from a database without going through
/// DSS: the same question, asked of the warehouse itself.
pub trait DirectRunner: Send + Sync {
    fn rows<'a>(&'a self, sql: &'a str, limit: i64) -> futures::future::BoxFuture<'a, Result<Rows>>;
    /// What the panel says the rows were read from.
    fn describe(&self) -> String;
}

/// The rows a query answered, with whether more were left unread and the
/// columns typed as DSS would type them.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub more: bool,
    pub schema: Vec<Column>,
}

/// Routes a connection's queries straight to its database; `None` for one DSS
/// keeps answering for.
pub type DirectRoute = Arc<dyn Fn(&QueryTarget) -> Option<Arc<dyn DirectRunner>> + Send + Sync>;

/// Talks to one DSS instance. Cheap to clone: clones share the connection pool,
/// the concurrency ceiling and the shared listings.
#[derive(Clone)]
pub struct Client(Arc<Inner>);

pub struct Inner {
    instance: Instance,
    api_key: String,
    /// The instance URL plus /public/api, no trailing slash.
    base: String,
    http: reqwest::Client,
    sem: Arc<Semaphore>,
    /// The part of `sem` that background reads may hold. It is smaller than
    /// `sem`, and that difference is what keeps a click answering in one round
    /// trip while a prefetch reads a thousand datasets: without it, the click
    /// queues behind every one of them.
    bg: Arc<Semaphore>,
    listings: listing::Listings,
    recipes: recipememo::RecipeMemo,
    /// How many times a request is retried after a transport error or a 5xx.
    /// Only idempotent verbs are retried.
    max_retries: u32,
    direct: Mutex<Option<DirectRoute>>,
}

impl std::ops::Deref for Client {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

/// How a client is built; `Options::default()` is what the app uses.
#[derive(Clone, Debug)]
pub struct Options {
    pub concurrency: usize,
    pub timeout: Duration,
    pub max_retries: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { concurrency: DEFAULT_CONCURRENCY, timeout: Duration::from_secs(60), max_retries: 3 }
    }
}

/// How many of n slots background reads may hold: all but two, so that there
/// is always room for what someone is waiting on, and at least one, so that a
/// client limited to a single request still reads.
fn background_share(n: usize) -> usize {
    n.saturating_sub(2).max(1)
}

tokio::task_local! {
    static BACKGROUND: bool;
    static FRESH: bool;
}

/// Runs `f` as a read nobody is waiting on yet — a prefetch, an index being
/// filled. Its requests share a smaller ceiling than the client's, so that they
/// never hold every slot and a request made for a click is served next instead
/// of after all of them.
pub async fn background<F: Future>(f: F) -> F::Output {
    BACKGROUND.scope(true, f).await
}

pub fn is_background() -> bool {
    BACKGROUND.try_with(|b| *b).unwrap_or(false)
}

/// Runs `f` with dataset listings read again rather than reused: an explicit
/// reload is how someone says the project changed behind this client's back.
pub async fn fresh<F: Future>(f: F) -> F::Output {
    FRESH.scope(true, f).await
}

pub fn is_fresh() -> bool {
    FRESH.try_with(|b| *b).unwrap_or(false)
}

/// Carries the current task's lane into a spawned one, which does not inherit
/// task-locals.
pub fn keep_lane<F: Future>(f: F) -> impl Future<Output = F::Output> {
    let bg = is_background();
    let fresh = is_fresh();
    BACKGROUND.scope(bg, FRESH.scope(fresh, f))
}

/// A non-2xx response from DSS.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub method: String,
    pub path: String,
    /// DSS's own message when the body parsed as its error envelope, otherwise
    /// the truncated raw body.
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "dss: {} {}: {} {}", self.method, self.path, self.status, self.message)
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn not_found(&self) -> bool {
        self.status == 404
    }
    /// A 401 or 403. Distinguishing it matters: a 403 means the key lacks a
    /// permission to request, not a bug to fix.
    pub fn forbidden(&self) -> bool {
        self.status == 401 || self.status == 403
    }
}

/// The DSS error inside `err`, through any context added on the way.
pub fn api_error(err: &anyhow::Error) -> Option<&ApiError> {
    err.chain().find_map(|e| e.downcast_ref::<ApiError>())
}

/// Whether err is a 404 from DSS, which callers use to tell "this project has
/// no such object" from "the request failed".
pub fn is_not_found(err: &anyhow::Error) -> bool {
    api_error(err).is_some_and(|e| e.not_found())
}

pub fn is_forbidden(err: &anyhow::Error) -> bool {
    api_error(err).is_some_and(|e| e.forbidden())
}

/// A transport error with what is at the bottom of it: reqwest's own words are
/// "error sending request", and the reason — a refused connection, a
/// certificate — is only in its sources.
pub(crate) fn with_cause(e: &dyn std::error::Error) -> String {
    let mut root = e.source();
    while let Some(next) = root.and_then(|r| r.source()) {
        root = Some(next);
    }
    match root {
        Some(r) => format!("{e}: {r}"),
        None => e.to_string(),
    }
}

/// Path segments keep what Go's url.PathEscape keeps, so that both clients
/// send DSS byte-identical paths.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b':')
    .remove(b'=')
    .remove(b'@');

/// Encodes one path segment. Recipe and dataset names have carried characters
/// that need escaping, and building paths by concatenation invites subtle
/// breakage.
pub fn escape(segment: &str) -> String {
    utf8_percent_encode(segment, SEGMENT).to_string()
}

pub fn unescape(segment: &str) -> String {
    percent_encoding::percent_decode_str(segment).decode_utf8_lossy().into_owned()
}

/// A query string, in the order given.
pub type Query<'a> = &'a [(&'a str, &'a str)];

/// Reads a response body up to `cap` bytes: a misconfigured URL can land on
/// something that streams indefinitely, and an unbounded read would exhaust
/// memory rather than fail.
pub(crate) async fn read_capped(mut res: reqwest::Response, cap: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(res.content_length().map(|n| (n as usize).min(cap)).unwrap_or(4096));
    while let Some(chunk) = res.chunk().await? {
        let room = cap - out.len();
        if chunk.len() >= room {
            out.extend_from_slice(&chunk[..room]);
            break;
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Decodes a JSON body, an empty one as the type's default.
pub(crate) fn decode<T: DeserializeOwned + Default>(raw: &[u8]) -> Result<T> {
    if raw.is_empty() {
        return Ok(T::default());
    }
    Ok(serde_json::from_slice(raw)?)
}

impl Client {
    /// Builds a client for an instance, resolving its key from the environment
    /// or the config file.
    pub fn new(inst: Instance, opts: Options) -> Result<Client> {
        let (key, _) = inst.resolve_api_key(None)?;
        Client::with_key(inst, &key, opts)
    }

    /// Builds a client with an already-resolved key, for callers that hold a
    /// secret store and have applied their own precedence rules.
    pub fn with_key(inst: Instance, api_key: &str, opts: Options) -> Result<Client> {
        if api_key.is_empty() {
            anyhow::bail!("instance {:?}: empty API key", inst.name);
        }
        if inst.url.is_empty() {
            anyhow::bail!("instance {:?} has no URL", inst.name);
        }
        let http = reqwest::Client::builder()
            .timeout(opts.timeout)
            .danger_accept_invalid_certs(inst.insecure_skip_verify)
            // DSS keeps connections alive well; a generous idle pool keeps the
            // ceiling from being throttled by the transport instead.
            .pool_max_idle_per_host(DEFAULT_CONCURRENCY * 2)
            .build()?;
        let n = opts.concurrency.max(1);
        Ok(Client(Arc::new(Inner {
            base: format!("{}/public/api", inst.url.trim_end_matches('/')),
            instance: inst,
            api_key: api_key.to_string(),
            http,
            sem: Arc::new(Semaphore::new(n)),
            bg: Arc::new(Semaphore::new(background_share(n))),
            listings: Default::default(),
            recipes: Default::default(),
            max_retries: opts.max_retries,
            direct: Mutex::new(None),
        })))
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    /// Routes the queries of some connections straight to their database.
    /// Every read that goes through DSS's query API follows it, so the choice
    /// is made once, here, and never per feature.
    pub fn set_direct(&self, route: Option<DirectRoute>) {
        *self.direct.lock().unwrap() = route;
    }

    pub fn direct_for(&self, target: &QueryTarget) -> Option<Arc<dyn DirectRunner>> {
        let route = self.direct.lock().unwrap().clone()?;
        route(target)
    }

    /// Some connection is set to be read directly, whichever it is.
    pub fn has_direct(&self) -> bool {
        self.direct.lock().unwrap().is_some()
    }

    /// What answers a target's queries instead of DSS, if anything.
    pub fn direct_name(&self, target: &QueryTarget) -> String {
        self.direct_for(target).map(|r| r.describe()).unwrap_or_default()
    }

    pub(crate) async fn get<T: DeserializeOwned + Default>(&self, path: &str, query: Query<'_>) -> Result<T> {
        decode(&self.request(reqwest::Method::GET, path, query, None).await?)
            .with_context(|| format!("dss: decoding GET {path}"))
    }

    pub(crate) async fn get_bytes(&self, path: &str, query: Query<'_>) -> Result<Vec<u8>> {
        self.request(reqwest::Method::GET, path, query, None).await
    }

    pub(crate) async fn post<T: DeserializeOwned + Default>(
        &self,
        path: &str,
        query: Query<'_>,
        body: Option<&(impl Serialize + ?Sized)>,
    ) -> Result<T> {
        let body = body.map(serde_json::to_vec).transpose()?;
        decode(&self.request(reqwest::Method::POST, path, query, body).await?)
            .with_context(|| format!("dss: decoding POST {path}"))
    }

    pub(crate) async fn put<T: DeserializeOwned + Default>(
        &self,
        path: &str,
        query: Query<'_>,
        body: &(impl Serialize + ?Sized),
    ) -> Result<T> {
        let body = serde_json::to_vec(body)?;
        decode(&self.request(reqwest::Method::PUT, path, query, Some(body)).await?)
            .with_context(|| format!("dss: decoding PUT {path}"))
    }

    /// A DELETE carries no body: DSS takes what is to be deleted in the path
    /// and its options in the query string.
    pub(crate) async fn del(&self, path: &str, query: Query<'_>) -> Result<()> {
        self.request(reqwest::Method::DELETE, path, query, None).await.map(|_| ())
    }

    /// Takes a slot of the ceiling for a whole sequence of attempts, so that
    /// retries cannot push past it. A background read takes its own lane's slot
    /// first: the waiters on `sem` are then at most that lane's width, so a
    /// foreground request never queues behind a prefetch.
    pub(crate) async fn slot(&self) -> (Option<tokio::sync::SemaphorePermit<'_>>, tokio::sync::SemaphorePermit<'_>) {
        let bg = if is_background() { Some(self.bg.acquire().await.expect("semaphore closed")) } else { None };
        let main = self.sem.acquire().await.expect("semaphore closed");
        (bg, main)
    }

    /// The same slot as `slot`, owned, for a stream whose body outlives the
    /// call that started it.
    pub(crate) async fn owned_slot(&self) -> OwnedSlot {
        let bg = if is_background() { Some(self.bg.clone().acquire_owned().await.expect("semaphore closed")) } else { None };
        let main = self.sem.clone().acquire_owned().await.expect("semaphore closed");
        OwnedSlot { _bg: bg, _main: main }
    }

    pub(crate) fn url(&self, path: &str, query: Query<'_>) -> String {
        let mut target = format!("{}{}", self.base, path);
        if !query.is_empty() {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in query {
                ser.append_pair(k, v);
            }
            target.push('?');
            target.push_str(&ser.finish());
        }
        target
    }

    pub(crate) fn authed(&self, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
        // API key as username, empty password.
        self.http.request(method, url).basic_auth(&self.api_key, Some("")).header("Accept", "application/json")
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        query: Query<'_>,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let _slot = self.slot().await;

        // A write forgets the listing of its project on both sides: before, so
        // that no reader starting meanwhile is handed the old one as current,
        // and after, so that a read that started meanwhile — and may have been
        // answered before the write landed — is not kept either.
        let writes = method != reqwest::Method::GET && method != reqwest::Method::HEAD;
        let _forget = writes.then(|| self.forget_on_drop(path));
        let target = self.url(path, query);
        let idempotent = matches!(method, reqwest::Method::GET | reqwest::Method::PUT | reqwest::Method::HEAD);

        let mut last_err = anyhow!("dss: {method} {path}: no attempt made");
        for attempt in 0..=self.max_retries {
            if attempt > 0 {
                tokio::time::sleep(backoff(attempt)).await;
            }
            let mut req = self.authed(method.clone(), &target);
            if let Some(b) = &body {
                req = req.header("Content-Type", "application/json").body(b.clone());
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = anyhow!("dss: {method} {path}: {}", with_cause(&e));
                    if idempotent {
                        continue;
                    }
                    return Err(last_err);
                }
            };
            let status = resp.status().as_u16();
            let payload = match read_capped(resp, 256 << 20).await {
                Ok(p) => p,
                Err(e) => {
                    last_err = anyhow!("dss: reading {method} {path}: {e:#}");
                    if idempotent {
                        continue;
                    }
                    return Err(last_err);
                }
            };
            if (200..300).contains(&status) {
                return Ok(payload);
            }
            let api = ApiError {
                status,
                method: method.to_string(),
                path: path.to_string(),
                message: error_message(&payload),
            };
            // 429 is not documented for DSS but costs nothing to honour if a
            // reverse proxy in front of it starts sending them.
            let retry = status == 429 || (500..600).contains(&status);
            last_err = api.into();
            if retry && idempotent {
                continue;
            }
            return Err(last_err);
        }
        Err(last_err)
    }

    /// A guard that forgets the listing of the project a write is aimed at now
    /// and once more when dropped.
    fn forget_on_drop(&self, path: &str) -> ForgetGuard {
        let key = project_of(path);
        if let Some(k) = &key {
            self.forget_project(k);
        }
        ForgetGuard { client: self.clone(), key }
    }
}

pub(crate) struct OwnedSlot {
    _bg: Option<tokio::sync::OwnedSemaphorePermit>,
    _main: tokio::sync::OwnedSemaphorePermit,
}

struct ForgetGuard {
    client: Client,
    key: Option<String>,
}

impl Drop for ForgetGuard {
    fn drop(&mut self) {
        if let Some(k) = &self.key {
            self.client.forget_project(k);
        }
    }
}

/// The project a /projects/KEY/... path is aimed at.
fn project_of(path: &str) -> Option<String> {
    let rest = path.strip_prefix("/projects/")?;
    let key = rest.split('/').next().unwrap_or("");
    (!key.is_empty()).then(|| unescape(key))
}

/// Grows exponentially with a ceiling, keeping a retry storm from hammering an
/// instance that is already struggling.
fn backoff(attempt: u32) -> Duration {
    let ms = 250u64.saturating_mul(1 << (attempt - 1).min(16));
    Duration::from_millis(ms.min(4000))
}

/// DSS's error text out of a failure body, falling back to a truncated copy of
/// whatever came back — an HTML error page from a proxy in front of DSS is a
/// common and confusing case, and its first line is more useful than nothing.
pub fn error_message(payload: &[u8]) -> String {
    if payload.is_empty() {
        return "(empty response)".into();
    }
    if let Ok(Value::Object(env)) = serde_json::from_slice::<Value>(payload) {
        for key in ["message", "detailedMessage", "errorType"] {
            if let Some(s) = env.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                return s.to_string();
            }
        }
    }
    let text = String::from_utf8_lossy(payload);
    let mut text = text.trim();
    if let Some(i) = text.find(['\r', '\n']).filter(|&i| i > 0) {
        text = &text[..i];
    }
    const LIMIT: usize = 300;
    if text.len() > LIMIT {
        let mut end = LIMIT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        return format!("{}…", &text[..end]);
    }
    text.to_string()
}

// --- small helpers for reading the maps DSS answers with ---------------------

/// The string at `key`, empty when absent or not a string.
pub fn str_of<'a>(m: &'a Obj, key: &str) -> &'a str {
    m.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The object at `key`.
pub fn obj_of<'a>(m: &'a Obj, key: &str) -> Option<&'a Obj> {
    m.get(key).and_then(Value::as_object)
}

/// The array at `key`, empty when absent.
pub fn arr_of<'a>(m: &'a Obj, key: &str) -> &'a [Value] {
    m.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

pub fn bool_of(m: &Obj, key: &str) -> bool {
    m.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn f64_of(m: &Obj, key: &str) -> f64 {
    m.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// The object at a path of keys.
pub fn obj_at<'a>(m: &'a Obj, path: &[&str]) -> Option<&'a Obj> {
    path.iter().try_fold(m, |cur, k| obj_of(cur, k))
}

/// The string at a path of keys.
pub fn str_at<'a>(m: &'a Obj, path: &[&str]) -> &'a str {
    match path.split_last() {
        Some((last, init)) => obj_at(m, init).map(|o| str_of(o, last)).unwrap_or(""),
        None => "",
    }
}

/// The mutable object at `key`, created when absent or not an object.
pub fn obj_entry<'a>(m: &'a mut Obj, key: &str) -> &'a mut Obj {
    let v = m.entry(key.to_string()).or_insert_with(|| Value::Object(Obj::new()));
    if !v.is_object() {
        *v = Value::Object(Obj::new());
    }
    v.as_object_mut().unwrap()
}

pub fn first_non_empty<'a>(values: &[&'a str]) -> &'a str {
    values.iter().copied().find(|v| !v.is_empty()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_escape_as_go_does() {
        assert_eq!(escape("a b/c?d"), "a%20b%2Fc%3Fd");
        assert_eq!(escape("x$&+:=@-_.~"), "x$&+:=@-_.~");
        assert_eq!(escape("é"), "%C3%A9");
    }

    #[test]
    fn a_write_names_its_project() {
        assert_eq!(project_of("/projects/P%20Q/datasets/x").as_deref(), Some("P Q"));
        assert_eq!(project_of("/projects/"), None);
        assert_eq!(project_of("/admin/x"), None);
    }

    #[test]
    fn error_messages_prefer_the_envelope() {
        assert_eq!(error_message(br#"{"message":"m","errorType":"t"}"#), "m");
        assert_eq!(error_message(br#"{"errorType":"t"}"#), "t");
        assert_eq!(error_message(b"<html>\n<body>"), "<html>");
        assert_eq!(error_message(b""), "(empty response)");
    }

    #[test]
    fn backoff_has_a_ceiling() {
        assert_eq!(backoff(1), Duration::from_millis(250));
        assert_eq!(backoff(3), Duration::from_secs(1));
        assert_eq!(backoff(12), Duration::from_secs(4));
    }

    #[test]
    fn the_background_lane_keeps_two_slots_free() {
        assert_eq!(background_share(8), 6);
        assert_eq!(background_share(1), 1);
        assert_eq!(background_share(2), 1);
    }
}

/// Reads a field that DSS may send as `null` as its default, which is what Go's
/// decoder did and what every reader here expects.
pub(crate) fn nullable<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    use serde::Deserialize;
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// The first of `keys` that holds a non-empty string.
pub fn first_string<'a>(m: &'a Obj, keys: &[&str]) -> &'a str {
    keys.iter().map(|k| str_of(m, k)).find(|s| !s.is_empty()).unwrap_or("")
}

/// Writes an empty list as `null`, as the Go client did for a list it never
/// appended to: the page tells "nothing read" from "read, and empty" that way
/// in a few places, and it is kept so that it never has to wonder.
pub(crate) fn null_empty<S: serde::Serializer, T: Serialize>(v: &[T], s: S) -> std::result::Result<S::Ok, S::Error> {
    if v.is_empty() { s.serialize_none() } else { v.serialize(s) }
}
