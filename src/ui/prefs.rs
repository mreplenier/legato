//! The interface state worth keeping between two openings: recent projects,
//! the width of the right-hand panel, the theme last chosen.
//!
//! It lives on the server and not in the browser's localStorage because the
//! server listens on a port the OS picks, and localStorage is keyed by origin,
//! port included: every launch was a new origin and found an empty store.
//! Values are strings the frontend encodes itself — the server has no opinion
//! on what a width or a recents list looks like.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::Deserialize;

use super::{Server, bad, ok, plain};

#[derive(Default)]
pub(crate) struct Prefs(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    path: Option<PathBuf>,
    /// None until the file has been read.
    m: Option<BTreeMap<String, String>>,
}

impl Kept {
    fn load(&mut self) -> &mut BTreeMap<String, String> {
        if self.m.is_none() {
            // A corrupt file is the same as no file: this is a convenience,
            // and the next write replaces it.
            let read = self
                .path
                .as_ref()
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|raw| serde_json::from_slice::<Option<BTreeMap<String, String>>>(&raw).ok().flatten());
            let mut m = read.unwrap_or_default();
            // Kept under dku.* while the app was called dku: carried over
            // rather than lost, the next write saves them under legato.*.
            for k in m.keys().filter(|k| k.starts_with("dku.")).cloned().collect::<Vec<_>>() {
                let v = m.remove(&k).unwrap();
                m.entry(format!("legato.{}", &k[4..])).or_insert(v);
            }
            self.m = Some(m);
        }
        self.m.as_mut().unwrap()
    }
}

impl Prefs {
    /// A copy of what is kept, reading the file the first time.
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        self.0.lock().unwrap().load().clone()
    }

    /// Stores `value` under `key`, or forgets `key` when there is no value.
    pub(crate) fn set(&self, key: &str, value: Option<String>) -> anyhow::Result<()> {
        let mut k = self.0.lock().unwrap();
        let m = k.load();
        match value {
            Some(v) => {
                m.insert(key.to_string(), v);
            }
            None => {
                m.remove(key);
            }
        }
        let raw = crate::gojson::to_string_indent(&serde_json::to_value(&*m)?, "  ");
        let Some(path) = k.path.clone() else { return Ok(()) };
        // Written aside and renamed, as the configuration is: an interrupted
        // write must not leave half a file behind.
        crate::config::write_private(&path, raw.as_bytes())
    }
}

impl Server {
    /// Sets the file the interface state is kept in. Without one it is kept for
    /// the session only.
    pub fn keep_prefs_in(&self, path: PathBuf) {
        let mut k = self.prefs.0.lock().unwrap();
        k.path = Some(path);
        k.m = None;
    }

    /// The names the user gave a project's lanes, by lower-cased colour, from
    /// the keys flow.js keeps them under (_laneKey there). The layout needs
    /// them because a header is as wide as its name and a lane no narrower.
    pub(crate) fn lane_names(&self, instance: &str, project: &str) -> HashMap<String, String> {
        let prefix = format!("lane:{instance}/{project}/");
        self.prefs
            .snapshot()
            .into_iter()
            .filter_map(|(k, v)| {
                let color = k.strip_prefix(&prefix)?;
                (!v.is_empty()).then(|| (color.to_lowercase(), v))
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct PrefUpdate {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: Option<String>,
}

/// PUT {key, value}; a null value forgets the key.
pub(crate) async fn handle_prefs(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::PUT {
        return plain(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
    }
    let update = (raw.len() <= 64 << 10).then(|| serde_json::from_slice::<PrefUpdate>(&raw).ok()).flatten();
    let Some(update) = update.filter(|u| !u.key.is_empty()) else {
        return bad(tr("Invalid request: missing key.", "Requête invalide : clé manquante."));
    };
    if let Err(e) = s.prefs.set(&update.key, update.value) {
        // Not worth failing the gesture over: the value holds for this session.
        crate::journal!("ui: keeping preference {:?}: {e:#}", update.key);
    }
    ok(&serde_json::json!({"ok": true}))
}
