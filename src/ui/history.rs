//! An object's history, from the project's Git repository: the saves that
//! touched it, who made them, which were deployed, and what each changed.
//!
//! The project's log names no files, so an object's commits are only found by
//! asking the log filtered on each of its files: two requests a recipe, more
//! across renames. That reading is done in the background for every object as
//! soon as the flow is read, so that the Historique tab opens on an answer.
//!
//! It is kept by the commit it was read at, never by age. Opening a history
//! asks for the newest commit; when it is still the one the cache was read at,
//! the cache is the answer. When the project has moved, the diff between the
//! two commits names the files that changed, and only the objects living in
//! those files are read again.
//!
//! The objects are also kept on disk between sessions: what they hold is tied
//! to a commit, so it can be kept without ever being guessed at. The project's
//! log, where the bundles are, and who is who are read again each session: a
//! bundle is a tag, and tagging moves no commit.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use futures::StreamExt;
use serde::{Deserialize, Serialize};

use super::loading::{Progress, details_label};
use super::recipes::uneditable;
use super::{ErrorResponse, Params, Server, bad, failure, json, ok, param, project_key, safe_name, within};
use crate::dss::history::{Commit, FilePatch, GitPatch, object_files, reverse_file};
use crate::dss::timeline::timeline_people;
use crate::dss::{self, Client};
use crate::model::{Graph, NodeKind};

/// How many of an object's commits are kept.
const HISTORY_OBJECT_COUNT: usize = 30;

/// How far back the project's log is read for a bundle.
const HISTORY_BUNDLE_SCAN: usize = 200;

/// Every project's history, by instance/project, and where it is kept
/// between sessions — nowhere, by default.
#[derive(Default)]
pub(crate) struct Histories {
    by: Mutex<HashMap<String, ProjectHistory>>,
    dir: Mutex<Option<PathBuf>>,
}

#[derive(Default)]
struct ProjectHistory {
    /// The newest commit the rest was read at; empty until read.
    head: String,
    /// The project's own log, where the bundles are; `None` until read.
    log: Option<Arc<Vec<Commit>>>,
    log_err: String,
    people: Option<Arc<BTreeMap<String, String>>>,
    objects: HashMap<String, Arc<ObjectHistory>>,
    /// A background reading is under way, so a second flow fetch does not
    /// start another.
    filling: bool,
    /// The copy on disk has been looked at, found or not; `stored` is what it
    /// holds, so that a reading that changed nothing does not write it again.
    loaded: bool,
    stored: (String, usize),
    /// The latest background reading's progress, kept once it is over so the
    /// loading indicator can still say how it ended.
    prog: Option<Arc<Progress>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ObjectHistory {
    #[serde(default)]
    commits: Vec<Commit>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    more: bool,
}

fn object_key(kind: &str, name: &str) -> String {
    format!("{kind}:{name}")
}

/// What one request reads of the cache, copied out of the lock.
struct HistoryState {
    head: String,
    log: Option<Arc<Vec<Commit>>>,
    log_err: String,
    people: Option<Arc<BTreeMap<String, String>>>,
    object: Option<Arc<ObjectHistory>>,
}

impl Server {
    /// Sets where object histories are kept between sessions.
    pub fn keep_histories_in(&self, dir: PathBuf) {
        *self.hist.dir.lock().unwrap() = Some(dir);
    }

    /// Forgets every history read: what the configuration pointed at may not
    /// be what it points at now.
    pub(crate) fn forget_histories(&self) {
        self.hist.by.lock().unwrap().clear();
    }

    fn with_history<T>(&self, key: &str, f: impl FnOnce(&mut ProjectHistory) -> T) -> T {
        f(self.hist.by.lock().unwrap().entry(key.to_string()).or_default())
    }

    fn history_snapshot(&self, key: &str, okey: &str) -> HistoryState {
        self.with_history(key, |ph| HistoryState {
            head: ph.head.clone(),
            log: ph.log.clone(),
            log_err: ph.log_err.clone(),
            people: ph.people.clone(),
            object: ph.objects.get(okey).cloned(),
        })
    }

    /// Stores an object's history, read at `head`. A reading the cache has
    /// since moved past is dropped rather than stored under the newer commit.
    fn keep_object(&self, key: &str, head: &str, okey: String, o: Arc<ObjectHistory>) {
        self.with_history(key, |ph| {
            if ph.head == head {
                ph.objects.insert(okey, o);
            }
        })
    }

    async fn people(&self, key: &str, client: &Client, project: &str, known: Option<Arc<BTreeMap<String, String>>>) -> Option<Arc<BTreeMap<String, String>>> {
        if known.is_some() {
            return known;
        }
        let people = Arc::new(timeline_people(&client.timeline(project, 1).await.ok()?));
        self.with_history(key, |ph| ph.people = Some(people.clone()));
        Some(people)
    }

    /// Brings the project's cache to its newest commit and returns it, with
    /// the entry `okey` names when it is still valid.
    async fn sync_history(&self, key: &str, client: &Client, project: &str, okey: &str) -> anyhow::Result<HistoryState> {
        let (newest, _) = client.git_log(project, "", "", 1).await?;
        let head = newest.first().map(|c| c.id.clone()).unwrap_or_default();
        let snap = self.history_snapshot(key, okey);
        if snap.head == head && (snap.log.is_some() || !snap.log_err.is_empty()) {
            return Ok(snap);
        }

        // The project moved, or was never read: its log again, and the files
        // the commits in between touched. `None` is "could not be read", and
        // then nothing cached can be vouched for.
        let log = client.git_log(project, "", "", HISTORY_BUNDLE_SCAN).await;
        let touched = if !snap.head.is_empty() && snap.head == head {
            // Kept from an earlier session at the commit still the newest.
            Some(HashSet::new())
        } else if !snap.head.is_empty() && !head.is_empty() {
            client.git_diff(project, &snap.head, &head).await.ok().map(|p| touched_files(&p))
        } else {
            None
        };
        self.with_history(key, |ph| {
            if ph.head != snap.head {
                return;
            }
            ph.head = head;
            (ph.log, ph.log_err) = match log {
                Ok((commits, _)) => (Some(Arc::new(commits)), String::new()),
                Err(e) => (None, format!("{e:#}")),
            };
            ph.objects.retain(|_, o| touched.as_ref().is_some_and(|t| !o.files.iter().any(|f| t.contains(f))));
        });
        Ok(self.history_snapshot(key, okey))
    }

    /// Reads, in the background, the history of every object of the flow and
    /// of every scenario not already in the cache. A project whose repository
    /// cannot be read leaves the cache empty; the tab then reads on demand and
    /// says why it cannot.
    pub(crate) fn fill_history(&self, key: &str, client: &Client, project: &str, graph: Arc<Graph>) {
        let prog = Arc::new(Progress::new());
        let started = self.with_history(key, |ph| {
            if ph.filling {
                return false;
            }
            ph.filling = true;
            ph.prog = Some(prog.clone());
            true
        });
        if !started {
            return;
        }
        let (s, key, client, project) = (self.clone(), key.to_string(), client.clone(), project.to_string());
        tokio::spawn(dss::background(async move {
            let _end = FillEnd(s.clone(), key.clone(), prog.clone());
            let url = client.instance().url.clone();
            s.load_history(&key, &url);
            let listed = tokio::time::timeout(Duration::from_secs(300), async {
                let snap = match s.sync_history(&key, &client, &project, "").await {
                    Ok(snap) => snap,
                    Err(e) => {
                        prog.set_note(tr(format!("project's Git repository unreadable: {e:#}"), format!("dépôt Git du projet illisible : {e:#}")));
                        return None;
                    }
                };
                s.people(&key, &client, &project, snap.people.clone()).await;
                let mut targets: Vec<(String, String, String)> = graph
                    .nodes
                    .iter()
                    .filter(|n| !n.foreign())
                    .filter_map(|n| match n.kind {
                        NodeKind::Recipe => Some(("recipe".into(), n.name.clone(), n.sub_type.clone())),
                        NodeKind::Dataset => Some(("dataset".into(), n.name.clone(), String::new())),
                        _ => None,
                    })
                    .collect();
                match client.list_scenarios(&project).await {
                    Ok(list) => targets.extend(list.into_iter().map(|sc| ("scenario".into(), sc.id, String::new()))),
                    Err(e) => prog.set_note(tr(format!("scenarios unreadable, their history will be read on opening: {e:#}"), format!("scénarios illisibles, leur historique sera lu à l'ouverture : {e:#}"))),
                }
                Some((snap.head, targets))
            });
            let Ok(Some((head, targets))) = listed.await else { return };
            prog.add_total(targets.len() as i64);
            // What is kept — from earlier in the session, or on disk from an
            // earlier one — is counted at once; only the rest is read.
            let missing: Vec<_> = targets
                .into_iter()
                .filter(|(kind, name, _)| {
                    let kept = s.history_snapshot(&key, &object_key(kind, name)).object.is_some();
                    if kept {
                        prog.step(true);
                    }
                    !kept
                })
                .collect();
            if !missing.is_empty() {
                s.read_histories(&key, &client, &project, &head, missing, &prog).await;
            }
            s.save_history(&key, &url);
        }));
    }

    /// Reads the objects the cache does not hold, once the inspector's
    /// metrics are in: both share the background lane, and the metrics are
    /// what every click shows — the tab reads its object on demand meanwhile.
    async fn read_histories(&self, key: &str, client: &Client, project: &str, head: &str, targets: Vec<(String, String, String)>, prog: &Progress) {
        if let Some(job) = self.recent_details(key) {
            prog.wait(details_label());
            job.finished().await;
            prog.resume();
        }
        let reads = targets.into_iter().map(|(kind, name, recipe_type)| async move {
            let okey = object_key(&kind, &name);
            // The tab may have read it on demand meanwhile.
            if self.history_snapshot(key, &okey).object.is_some() {
                prog.step(true);
                return;
            }
            let o = read_object_history(client, project, &kind, &name, &recipe_type).await;
            prog.step(o.is_ok());
            if let Ok(o) = o {
                self.keep_object(key, head, okey, Arc::new(o));
            }
        });
        let reads = futures::stream::iter(reads).buffer_unordered(dss::DEFAULT_CONCURRENCY).collect::<Vec<()>>();
        if tokio::time::timeout(Duration::from_secs(300), reads).await.is_err() {
            prog.set_note(tr("reading stopped after five minutes; the rest will be read when each history opens", "lecture arrêtée au bout de cinq minutes ; le reste sera lu à l'ouverture de chaque historique").into());
        }
    }

    /// Where a project's history is kept, or `None` when nothing is.
    fn history_file(&self, key: &str) -> Option<PathBuf> {
        let dir = self.hist.dir.lock().unwrap().clone()?;
        let (instance, project) = key.split_once('/').unwrap_or((key, ""));
        Some(dir.join(safe_name(instance)).join(format!("{}.json.gz", safe_name(project))))
    }

    /// Fills a project's cache from disk, once, and only if nothing has been
    /// read in this session yet. A copy read from another URL is not used: an
    /// instance name is a label and can be pointed elsewhere, and a cache from
    /// another DSS would vouch for commits this one never had.
    fn load_history(&self, key: &str, url: &str) {
        let Some(path) = self.history_file(key) else { return };
        if self.with_history(key, |ph| std::mem::replace(&mut ph.loaded, true)) {
            return;
        }
        let stored = match read_stored(&path) {
            Ok(s) => s,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    crate::journal!("ui: kept history of {key} unreadable, read again whole: {e}");
                }
                return;
            }
        };
        if stored.url != url || stored.head.is_empty() {
            return;
        }
        self.with_history(key, |ph| {
            if !ph.head.is_empty() {
                return;
            }
            ph.head = stored.head;
            ph.objects.extend(stored.objects.into_iter().map(|(k, o)| (k, Arc::new(o))));
            ph.stored = (ph.head.clone(), ph.objects.len());
        });
    }

    /// Writes a project's cache as it stands, unless the copy on disk already
    /// holds it: objects are only ever added or dropped, and dropped ones go
    /// with a new commit.
    pub(crate) fn save_history(&self, key: &str, url: &str) {
        let Some(path) = self.history_file(key) else { return };
        let stored = self.with_history(key, |ph| {
            let mark = (ph.head.clone(), ph.objects.len());
            if ph.head.is_empty() || mark == ph.stored {
                return None;
            }
            ph.stored = mark;
            let objects = ph.objects.iter().map(|(k, o)| (k.clone(), (**o).clone())).collect();
            Some(StoredHistory { url: url.to_string(), head: ph.head.clone(), objects })
        });
        if let Some(stored) = stored
            && let Err(e) = write_stored(&path, &stored)
        {
            crate::journal!("ui: history of {key} not kept: {e:#}");
        }
    }
}

/// Ends a background reading however its task ends.
struct FillEnd(Server, String, Arc<Progress>);

impl Drop for FillEnd {
    fn drop(&mut self) {
        self.2.finish();
        self.0.with_history(&self.1, |ph| ph.filling = false);
    }
}

/// The paths a patch changed, a renamed file's old path included.
fn touched_files(p: &GitPatch) -> HashSet<String> {
    p.files.iter().flat_map(|f| [f.path.clone(), f.old_path.clone()]).filter(|f| !f.is_empty()).collect()
}

/// One object's commits across its renames.
async fn read_object_history(client: &Client, project: &str, kind: &str, name: &str, recipe_type: &str) -> anyhow::Result<ObjectHistory> {
    let (files, _) = object_files(kind, name, recipe_type);
    let (commits, files, more) = client.follow_renames(project, kind, name, recipe_type, files, HISTORY_OBJECT_COUNT).await?;
    Ok(ObjectHistory { commits, files, more })
}

#[derive(Serialize, Deserialize)]
struct StoredHistory {
    url: String,
    head: String,
    objects: BTreeMap<String, ObjectHistory>,
}

fn read_stored(path: &Path) -> std::io::Result<StoredHistory> {
    let mut raw = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path)?).read_to_string(&mut raw)?;
    serde_json::from_str(&raw).map_err(std::io::Error::other)
}

/// Written aside and then renamed, owner-only like the configuration, so that
/// a session ending mid-write leaves the previous file rather than half of one.
fn write_stored(path: &Path, stored: &StoredHistory) -> anyhow::Result<()> {
    let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
    z.write_all(&serde_json::to_vec(stored)?)?;
    z.write_all(b"\n")?;
    crate::config::write_private(path, &z.finish()?)
}

// ---- the routes ----

/// One object's commits, newest first.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryResponse {
    pub(crate) files: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) note: String,
    pub(crate) commits: Vec<Commit>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) more: bool,
    /// The names behind the authors' logins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) people: Option<Arc<BTreeMap<String, String>>>,
    /// The project's most recent bundle — found in the project's log, not the
    /// object's: a bundle is a tag on whatever commit was last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_bundle: Option<BundlePoint>,
    /// Every bundle of the scanned log, newest first, each placed among this
    /// object's commits.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) bundles: Vec<BundlePoint>,
    /// Why there is no last bundle when one was looked for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) bundle_note: String,
    /// The project has changes not yet in its repository, so the newest commit
    /// is not quite what is on screen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) uncommitted: bool,
}

/// A bundle and the commit it was built from.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct BundlePoint {
    pub(crate) id: String,
    pub(crate) time: i64,
    pub(crate) commit: String,
    /// How many of this object's commits are newer than the bundle: where its
    /// separator sits in the object's timeline.
    pub(crate) since: usize,
}

/// The object a history request is about, or the refusal to send.
fn history_target(q: &HashMap<String, String>) -> Option<(&str, &str, &str, &str)> {
    let (project, kind, name) = (param(q, "project").trim(), param(q, "kind").trim(), param(q, "name").trim());
    (!project.is_empty() && !kind.is_empty() && !name.is_empty()).then_some((project, kind, name, param(q, "type")))
}

pub(crate) async fn handle_history(State(s): State<Server>, q: Params) -> Response {
    let Some((project, kind, name, recipe_type)) = history_target(&q) else {
        return bad(tr("project, kind and name parameters required", "paramètres project, kind et name requis"));
    };
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.object_history(&client, project, kind, name, recipe_type).await)
}

/// A route's answer, or its refusal.
pub(crate) fn answer<T: Serialize>(got: Answer<T>) -> Response {
    match got {
        Ok(r) => ok(&r),
        Err((status, e)) => json(status, &e),
    }
}

/// What a history question answers, or the status and words of its refusal.
pub(crate) type Answer<T> = Result<T, (StatusCode, ErrorResponse)>;

fn unprocessable<T>(msg: impl Into<String>) -> Answer<T> {
    Err((StatusCode::UNPROCESSABLE_ENTITY, ErrorResponse { error: msg.into(), hint: String::new() }))
}

pub(crate) fn failed(e: anyhow::Error) -> (StatusCode, ErrorResponse) {
    failure(&e, format!("{e:#}"))
}

impl Server {
    /// One object's commits, newest first, its bundles placed among them.
    pub(crate) async fn object_history(&self, client: &Client, project: &str, kind: &str, name: &str, recipe_type: &str) -> Answer<HistoryResponse> {
        let (files, note) = object_files(kind, name, recipe_type);
        if files.is_empty() {
            return unprocessable(note);
        }
        let key = project_key(client, project);
        let okey = object_key(kind, name);
        self.load_history(&key, &client.instance().url);

        let work = async {
            // Whether everything is committed is asked every time: it changes
            // without a commit, so the cache cannot vouch for it.
            let (status, snap) = tokio::join!(client.git_status(project), self.sync_history(&key, client, project, &okey));
            let snap = snap?;
            let people = self.people(&key, client, project, snap.people.clone()).await;
            let obj = match snap.object.clone() {
                Some(o) => o,
                None => {
                    let o = Arc::new(read_object_history(client, project, kind, name, recipe_type).await?);
                    self.keep_object(&key, &snap.head, okey.clone(), o.clone());
                    o
                }
            };
            anyhow::Ok((status.ok(), snap, people, obj))
        };
        let (status, snap, people, obj) = within(30, work).await.map_err(failed)?;
        let mut resp = HistoryResponse {
            files: obj.files.clone(),
            note,
            commits: obj.commits.clone(),
            more: obj.more,
            people,
            last_bundle: None,
            bundles: vec![],
            bundle_note: String::new(),
            uncommitted: status.is_some_and(|st| st.has_uncommitted_changes),
        };
        match &snap.log {
            _ if !snap.log_err.is_empty() => resp.bundle_note = tr(format!("the project's log could not be read: {}", snap.log_err), format!("le journal du projet n'a pas pu être lu : {}", snap.log_err)),
            log => {
                let log = log.as_deref().map(Vec::as_slice).unwrap_or_default();
                resp.bundles = bundle_points(log, &obj.commits);
                match resp.bundles.first() {
                    Some(b) => resp.last_bundle = Some(b.clone()),
                    None => resp.bundle_note = tr(format!("no bundle in the project's last {} commits", log.len()), format!("aucun bundle dans les {} derniers commits du projet", log.len())),
                }
            }
        }
        Ok(resp)
    }
}

/// The bundles in the project's log, newest first, each with the object's
/// commits made after it. "After" is read from the log's order rather than
/// from timestamps: two saves in the same second would otherwise straddle a
/// bundle at random. An object commit older than the scanned log is older than
/// every bundle found in it.
fn bundle_points(project_log: &[Commit], object: &[Commit]) -> Vec<BundlePoint> {
    let at: HashMap<&str, usize> = project_log.iter().enumerate().map(|(i, c)| (c.id.as_str(), i)).collect();
    let mut points = vec![];
    for (i, c) in project_log.iter().enumerate() {
        for t in &c.bundles {
            let since = object.iter().filter(|o| at.get(o.id.as_str()).is_some_and(|&j| j < i)).count();
            points.push(BundlePoint { id: t.id.clone(), time: t.time, commit: c.id.clone(), since });
        }
    }
    points
}

/// What changed in an object between two commits, or in one.
#[derive(Serialize)]
pub(crate) struct HistoryDiffResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) from: Option<Commit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) to: Option<Commit>,
    pub(crate) files: Vec<FilePatch>,
    /// How many other files the same commits changed.
    pub(crate) others: usize,
}

pub(crate) async fn handle_history_diff(State(s): State<Server>, q: Params) -> Response {
    let from = param(&q, "from").trim();
    let Some((project, kind, name, recipe_type)) = history_target(&q).filter(|_| !from.is_empty()) else {
        return bad(tr("project, kind, name and from parameters required", "paramètres project, kind, name et from requis"));
    };
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    let more: Vec<String> = param(&q, "files").split(',').filter(|f| !f.is_empty()).map(String::from).collect();
    answer(history_diff(&client, project, kind, name, recipe_type, from, param(&q, "to").trim(), &more).await)
}

/// What changed in an object from `from` to `to`, or in `from` alone when
/// `to` is empty. `more` are the files the history was read on, renames
/// included — only ever narrowed to the project's object folders.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn history_diff(client: &Client, project: &str, kind: &str, name: &str, recipe_type: &str, from: &str, to: &str, more: &[String]) -> Answer<HistoryDiffResponse> {
    let (mut files, _) = object_files(kind, name, recipe_type);
    let object_folder = |f: &&String| ["recipes/", "datasets/", "scenarios/"].iter().any(|p| f.starts_with(p));
    files.extend(more.iter().filter(object_folder).cloned());
    let patch = within(30, client.git_diff(project, from, to)).await.map_err(failed)?;
    let (kept, others) = patch.only_files(&files);
    Ok(HistoryDiffResponse { from: patch.from, to: patch.to, files: kept, others })
}

/// A recipe's code as an earlier save left it. The page puts it in the
/// editor; nothing is written to DSS here.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestoreResponse {
    pub(crate) code: String,
    /// The code on DSS already is what that save left.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) unchanged: bool,
    /// The recipe's settings differ from that save too: only the code is put
    /// back, and the page says so.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) settings_changed: bool,
}

/// Reads a recipe's code as it stood after a save.
///
/// DSS has no endpoint for a file at a commit, only for patches, so the old
/// text is the current one with the patch from that save to the newest commit
/// undone. That is exact only if the code on DSS is the newest commit's, hence
/// the two refusals: a project with changes not yet committed, and a file
/// whose lines are not the ones the patch was made on. Either would give a
/// text nobody ever saved.
pub(crate) async fn handle_history_restore(State(s): State<Server>, q: Params) -> Response {
    let (project, name, version) = (param(&q, "project").trim(), param(&q, "name").trim(), param(&q, "version").trim());
    if project.is_empty() || name.is_empty() || version.is_empty() {
        return bad(tr("project, name and version parameters required", "paramètres project, name et version requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(restore_version(&client, project, name, param(&q, "type"), version).await)
}

/// A recipe's code as the save `version` left it; nothing is written.
pub(crate) async fn restore_version(client: &Client, project: &str, name: &str, recipe_type: &str, version: &str) -> Answer<RestoreResponse> {
    if let Some(reason) = uneditable(client.instance(), recipe_type) {
        return unprocessable(reason);
    }
    let (files, _) = object_files("recipe", name, recipe_type);
    let [settings_file, code_file] = files.as_slice() else {
        return unprocessable(tr(
            format!("The code file of a {recipe_type} script is not known here: its version cannot be looked for in the repository."),
            format!("Le fichier de code d'un script {recipe_type} n'est pas connu ici : sa version ne peut pas être cherchée dans le dépôt."),
        ));
    };
    match within(30, client.git_status(project)).await {
        Err(_) => return unprocessable(tr("The project's Git state could not be read: nothing guarantees the repository is what is on screen.", "L'état Git du projet n'a pas pu être lu : rien ne garantit que le dépôt est ce qui est à l'écran.")),
        Ok(st) if st.has_uncommitted_changes => {
            return unprocessable(tr(
                "The project has changes not committed yet: a version read in the history is not rebuilt from a state that is not in it.",
                "Le projet a des modifications pas encore commitées : une version lue dans l'historique ne se reconstruit pas à partir d'un état qui n'y est pas.",
            ));
        }
        Ok(_) => {}
    }
    let (newest, _) = within(30, client.git_log(project, "", "", 1)).await.map_err(failed)?;
    let Some(newest) = newest.first() else {
        return unprocessable(tr("The project's repository is empty.", "Le dépôt du projet est vide."));
    };
    let recipe = within(30, client.recipe(project, name)).await.map_err(failed)?;
    let mut resp = RestoreResponse { code: recipe.payload.clone(), unchanged: true, settings_changed: false };
    if newest.id == version {
        return Ok(resp);
    }
    let patch = within(30, client.git_diff(project, version, &newest.id)).await.map_err(failed)?;
    for f in &patch.files {
        if f.path == *settings_file {
            resp.settings_changed = !f.lines.is_empty();
        } else if f.path == *code_file {
            match reverse_file(&recipe.payload, f) {
                Ok(code) => (resp.unchanged, resp.code) = (code == recipe.payload, code),
                Err(e) => {
                    return Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        ErrorResponse {
                            error: tr(format!("This version cannot be rebuilt: {e:#}."), format!("Cette version ne peut pas être reconstruite : {e:#}.")),
                            hint: tr("The code read in DSS is not the Git repository's at the last save.", "Le code lu dans DSS n'est pas celui du dépôt Git à la dernière sauvegarde.").into(),
                        },
                    ));
                }
            }
        }
    }
    Ok(resp)
}

impl Server {
    /// The history reading's counters, for the loading indicator, once one
    /// has been started.
    pub(crate) fn history_progress(&self, key: &str) -> Option<Arc<Progress>> {
        self.hist.by.lock().unwrap().get(key).and_then(|ph| ph.prog.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dss::history::BundleTag;

    fn commit(id: &str, time: i64, bundles: &[(&str, i64)]) -> Commit {
        let bundles = bundles.iter().map(|(id, time)| BundleTag { id: (*id).into(), time: *time }).collect();
        Commit { id: id.into(), time, bundles, ..Default::default() }
    }

    #[test]
    fn each_bundle_counts_the_saves_after_it() {
        let project = [
            commit("head", 300, &[]),
            commit("x", 250, &[]),
            // Same second as x, older in the log: the order decides, not the time.
            commit("b", 250, &[("v2", 260)]),
            commit("y", 150, &[]),
            commit("older", 100, &[("v1", 0)]),
        ];
        // z is older than the scanned log, so older than every bundle in it.
        let object = [commit("x", 250, &[]), commit("y", 150, &[]), commit("z", 50, &[])];
        let got = bundle_points(&project, &object);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].id.as_str(), got[0].commit.as_str(), got[0].since), ("v2", "b", 1));
        assert_eq!((got[1].id.as_str(), got[1].since), ("v1", 2));
        assert!(bundle_points(&[commit("head", 0, &[])], &object).is_empty(), "no tag, no bundle");
    }
}
