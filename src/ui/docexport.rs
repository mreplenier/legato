//! A project's documentation, written to disk.
//!
//! The server writes the files rather than handing them to the page because
//! the page cannot save anything in a native window, and because everything
//! the document says is computed here anyway.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::flow::read_graph;
use super::page::asset;
use super::history::{Answer, answer, failed};
use super::{ErrorResponse, Server, bad, body, not_allowed, safe_name, within};
use crate::doc::{self, Font, Input};
use crate::dss::projects::Project;
use crate::layout;

/// Where documentation goes, how a written file is shown, and the paths this
/// session wrote — the only ones it will hand to the desktop.
#[derive(Default)]
pub(crate) struct Exports(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    dir: Option<PathBuf>,
    opener: Option<fn(&str) -> anyhow::Result<()>>,
    written: HashSet<String>,
}

impl Server {
    /// Sets the directory documentation is written into, one folder per
    /// project. Without it the export is refused: a file the server cannot
    /// write is a file nobody gets.
    pub fn export_to(&self, dir: PathBuf) {
        self.exports.0.lock().unwrap().dir = Some(dir);
    }

    /// Sets how a written file is shown — the system's default application
    /// for it. Without it the panel names the file and stops there.
    pub fn open_with(&self, open: fn(&str) -> anyhow::Result<()>) {
        self.exports.0.lock().unwrap().opener = Some(open);
    }
}

#[derive(Deserialize)]
struct ExportRequest {
    #[serde(default)]
    instance: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    format: String,
}

/// What was written, and where.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExportResponse {
    pub dir: String,
    pub files: Vec<String>,
    /// The file a reader starts from.
    pub main: String,
    /// Whether the server can hand a file to the system.
    pub can_open: bool,
    /// What the export could not include, said where it is shown.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

pub(crate) async fn handle_doc_export(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: ExportRequest = match body(&raw) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let project = req.project.trim();
    if project.is_empty() {
        return bad(tr("project field required", "champ project requis"));
    }
    answer(s.doc_export(&req.instance, project, &req.format).await)
}

fn refused<T>(status: StatusCode, error: impl Into<String>) -> Answer<T> {
    Err((status, ErrorResponse { error: error.into(), hint: String::new() }))
}

impl Server {
    /// Reads the project again, composes its documentation in `format`
    /// ("html" or "markdown") and writes it into the export folder, one
    /// folder per project and per format.
    pub(crate) async fn doc_export(&self, instance: &str, project: &str, format: &str) -> Answer<ExportResponse> {
        let Some(root) = self.exports.0.lock().unwrap().dir.clone() else {
            return refused(StatusCode::SERVICE_UNAVAILABLE, tr("no export folder is configured for this server", "aucun dossier d'export n'est configuré pour ce serveur"));
        };
        if format != "html" && format != "markdown" {
            return refused(StatusCode::BAD_REQUEST, format!("format {format:?} inconnu"));
        }
        let client = self.client(instance).map_err(|e| (StatusCode::BAD_REQUEST, ErrorResponse { error: format!("{e:#}"), hint: String::new() }))?;
        let instance = client.instance().name.clone();

        // Read again rather than taken from the page's cache: the document needs
        // the schemas, which the cached flow does not keep.
        let read_at = chrono::Local::now().fixed_offset();
        let work = async {
            let (projects, read) = tokio::join!(client.list_projects(), read_graph(&client, &instance, project));
            anyhow::Ok((projects, read?))
        };
        let (projects, (graph, types)) = within(90, work).await.map_err(failed)?;
        let mut notes = vec![];
        let info = match projects {
            Ok(list) => list.into_iter().find(|p| p.key == project),
            Err(_) => {
                notes.push(tr("The project list could not be read: the description and the owner are missing.", "La liste des projets n'a pas pu être lue : la description et le propriétaire manquent.").to_string());
                None
            }
        };
        // Laid out at the table's own metrics: the picture is read wherever it is
        // opened, not in the window that asked for it.
        let opts = layout::Options { char_scale: 1.0, lane_names: self.lane_names(&instance, project), ..Default::default() };
        let res = layout::compute(&graph, &opts);
        let input = Input {
            project: info.unwrap_or_else(|| {
                let mut p = Project::default();
                p.key = project.into();
                p
            }),
            instance,
            read_at: Some(read_at),
            graph: &graph,
            layout: &res,
            schemas: types.and_then(|t| t.schemas),
            notes,
        };
        let document = doc::build(&input);
        let (files, main) = if format == "html" {
            let name = format!("{}.html", safe_name(project));
            (BTreeMap::from([(name.clone(), document.html(&doc_fonts()))]), name)
        } else {
            (document.markdown(), "README.md".to_string())
        };

        // One folder per format, so that exporting one never removes another.
        let dir = root.join(safe_name(project)).join(format);
        let written = write_export(&dir, &files).or_else(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, tr(format!("cannot write: {e}"), format!("écriture impossible : {e}"))))?;
        let dir = dir.to_string_lossy().into_owned();
        let mut kept = self.exports.0.lock().unwrap();
        kept.written.extend(written.iter().cloned());
        kept.written.insert(dir.clone());
        let can_open = kept.opener.is_some();
        drop(kept);
        Ok(ExportResponse { main: Path::new(&dir).join(main).to_string_lossy().into_owned(), dir, files: written, can_open, notes: input.notes })
    }

    /// Shows a file the export wrote, in the system's application for it.
    /// Only those: a path chosen by whatever asks is not one to hand to the
    /// desktop.
    pub(crate) fn doc_open(&self, path: &str) -> Answer<()> {
        let kept = self.exports.0.lock().unwrap();
        if !kept.written.contains(path) {
            return refused(StatusCode::FORBIDDEN, tr("this file was not written by an export of this session", "ce fichier n'a pas été écrit par un export de cette session"));
        }
        let Some(open) = kept.opener else {
            return refused(StatusCode::SERVICE_UNAVAILABLE, tr("this server does not open files", "ce serveur n'ouvre pas de fichiers"));
        };
        drop(kept);
        open(path).or_else(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, tr(format!("cannot open: {e:#}"), format!("ouverture impossible : {e:#}"))))
    }
}

/// Lists what the last export into a folder wrote, so that the next one
/// removes exactly that and nothing else: a zone deleted since must not leave
/// its page behind, and a file someone put in the folder must stay.
const EXPORT_MANIFEST: &str = ".legato-export";

/// A relative path that stays inside its folder, as Go's filepath.IsLocal.
fn is_local(name: &str) -> bool {
    !name.is_empty() && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Replaces a folder's previous export with `files`, by name relative to the
/// folder, and returns their full paths in name order.
fn write_export(dir: &Path, files: &BTreeMap<String, Vec<u8>>) -> std::io::Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    if let Ok(old) = std::fs::read_to_string(dir.join(EXPORT_MANIFEST)) {
        for name in old.lines().map(str::trim).filter(|n| is_local(n) && !files.contains_key(*n)) {
            match std::fs::remove_file(dir.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    for (name, data) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, data)?;
        out.push(path.to_string_lossy().into_owned());
    }
    let manifest: String = files.keys().map(|n| format!("{n}\n")).collect();
    std::fs::write(dir.join(EXPORT_MANIFEST), manifest)?;
    Ok(out)
}

#[derive(Deserialize)]
struct OpenRequest {
    #[serde(default)]
    path: String,
}

pub(crate) async fn handle_doc_open(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: OpenRequest = match body(&raw) {
        Ok(r) => r,
        Err(r) => return r,
    };
    answer(s.doc_open(&req.path).map(|()| serde_json::json!({})))
}

/// The client's faces, for the HTML page to carry: the pictures' cards were
/// sized for them. The ranges are app.css's.
fn doc_fonts() -> Vec<Font> {
    const LATIN: &str = "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD";
    const LATIN_EXT: &str = "U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C0,U+2113,U+2C60-2C7F,U+A720-A7FF";
    [
        ("Inter", "100 900", "fonts/Inter.woff2", ""),
        ("JetBrains Mono", "100 800", "fonts/JetBrainsMono-latin.woff2", LATIN),
        ("JetBrains Mono", "100 800", "fonts/JetBrainsMono-latin-ext.woff2", LATIN_EXT),
    ]
    .into_iter()
    .filter_map(|(family, weight, file, range)| {
        asset(file).map(|woff2| Font { family: family.into(), weight: weight.into(), range: range.into(), woff2 })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A second export replaces what the first wrote, and only that: a file the
    // user put in the folder stays.
    #[test]
    fn an_export_replaces_only_what_the_last_one_wrote() {
        let dir = std::env::temp_dir().join(format!("legato-export-{}", rand::random::<u64>()));
        let files = |pairs: &[(&str, &str)]| pairs.iter().map(|(n, b)| (n.to_string(), b.as_bytes().to_vec())).collect();
        write_export(&dir, &files(&[("carte.svg", "a"), ("flow.svg", "a")])).unwrap();
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        write_export(&dir, &files(&[("flow.svg", "b")])).unwrap();
        assert!(!dir.join("carte.svg").exists(), "a file the new export does not write was left behind");
        assert_eq!(std::fs::read_to_string(dir.join("flow.svg")).unwrap(), "b");
        assert!(dir.join("notes.txt").exists(), "a file the export never wrote was removed");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
