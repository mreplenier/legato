//! Searching the code, not the names.
//!
//! The question asked far more often on a real instance than "what is this
//! called" is: where does this appear — the old table nobody has finished
//! migrating off, the filter on a status code. DSS's catalog search does not
//! read inside a recipe. The code is within reach here: what costs is the
//! thousand round trips, which is why the index is built once, in the
//! background, and says how far it has got rather than blocking until whole.

use crate::i18n::tr;
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use futures::StreamExt;
use serde::Serialize;

use super::projects::is_code_recipe;
use super::{Client, is_forbidden, is_not_found, split_ref};

/// How many projects one instance-wide read covers. Not silent: whatever it
/// leaves out is named among the unread.
pub const DEFAULT_MAX_PROJECTS: usize = 80;

/// A fetch error as something worth showing, the two cases a reader acts on
/// differently kept apart.
pub fn read_failure(err: &anyhow::Error) -> String {
    if is_forbidden(err) {
        return tr("this API key is not allowed to read this project", "cette clé d'API n'a pas le droit de lire ce projet").into();
    }
    if is_not_found(err) {
        return tr("project listed but without a readable flow", "projet listé mais sans flow lisible").into();
    }
    tr(format!("unreadable flow: {err:#}"), format!("flow illisible : {err:#}"))

}

/// One recipe to read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodeRef {
    /// The instance graph's spelling, PROJECTKEY.name.
    pub r#ref: String,
    pub project: String,
    pub name: String,
    pub r#type: String,
}

/// Something the index does not hold, and why. Without it a search is quietly
/// narrower than it claims.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Unread {
    pub r#ref: String,
    pub reason: String,
}

/// How far the index has got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Progress {
    pub read: usize,
    pub total: usize,
    pub done: bool,
}

#[derive(Default)]
struct Held {
    /// ref -> code, kept sorted by ref as it fills: recipes arrive in whatever
    /// order the reads finish in, and a search run meanwhile would otherwise
    /// return a different sixty each time it is asked.
    sources: std::collections::BTreeMap<String, String>,
    lost: Vec<Unread>,
    done: bool,
}

/// The source of every code recipe that could be read.
#[derive(Default)]
pub struct CodeIndex {
    held: RwLock<Held>,
    total: AtomicUsize,
    read: AtomicUsize,
}

impl CodeIndex {
    pub fn new() -> CodeIndex {
        CodeIndex::default()
    }

    /// Records something that will never be indexed — a project the key cannot
    /// read, most often — before the fill starts, so that the very first search
    /// already says what it does not cover.
    pub fn mark_unread(&self, r: &str, reason: &str) {
        self.held.write().unwrap().lost.push(Unread { r#ref: r.into(), reason: reason.into() });
    }

    pub fn progress(&self) -> Progress {
        Progress {
            read: self.read.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
            done: self.held.read().unwrap().done,
        }
    }

    pub fn lost(&self) -> Vec<Unread> {
        self.held.read().unwrap().lost.clone()
    }

    /// Reads each recipe's payload into the index, eight at a time on top of the
    /// client's own ceiling. The index is searchable throughout, and a recipe
    /// that cannot be read costs that recipe rather than the search.
    pub async fn fill(&self, c: &Client, refs: Vec<CodeRef>) {
        let _settle = Settle(self);
        self.total.store(refs.len(), Ordering::Relaxed);
        let reads = futures::stream::iter(refs).map(|r| async move {
            let got = c.recipe(&r.project, &r.name).await;
            (r, got)
        });
        let mut reads = reads.buffer_unordered(8);
        while let Some((r, got)) = reads.next().await {
            {
                let mut held = self.held.write().unwrap();
                match got {
                    Err(e) => held.lost.push(Unread { r#ref: r.r#ref, reason: read_failure(&e) }),
                    Ok(rp) => {
                        held.sources.insert(r.r#ref, rp.payload);
                    }
                }
            }
            self.read.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Overwrites one recipe's source, so that a recipe saved from the editor is
    /// searchable as it now reads.
    pub fn replace(&self, r: &str, code: &str) {
        self.held.write().unwrap().sources.insert(r.into(), code.into());
    }
}

/// Settles the index however its fill ends — read through, or dropped when its
/// budget runs out or a fresh index replaces it — so that no search waits for
/// recipes that will never arrive (the Go client's cancelled `Fill`).
struct Settle<'a>(&'a CodeIndex);

impl Drop for Settle<'_> {
    fn drop(&mut self) {
        let mut held = self.0.held.write().unwrap_or_else(|e| e.into_inner());
        held.done = true;
        held.lost.sort_by(|a, b| a.r#ref.cmp(&b.r#ref));
    }
}

/// One recipe whose source matches, with the lines that did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CodeHit {
    pub r#ref: String,
    pub project: String,
    pub name: String,
    /// How many times the query appears, which is not the number of lines shown.
    pub count: usize,
    pub lines: Vec<CodeLine>,
}

/// One matching line, cut into what comes before the match, the match and what
/// follows: not an offset, which would be bytes here and UTF-16 units there.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CodeLine {
    pub n: usize,
    pub before: String,
    #[serde(rename = "match")]
    pub matched: String,
    pub after: String,
}

/// What comes back at most: recipes (default 60) and lines per recipe (3).
#[derive(Clone, Copy, Debug, Default)]
pub struct SearchOptions {
    pub max_hits: usize,
    pub max_lines: usize,
}

/// A search over the index as it stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CodeResult {
    pub query: String,
    pub hits: Vec<CodeHit>,
    /// How many recipes matched before the cap, and how much was searched.
    pub matched: usize,
    pub progress: Progress,
    /// What the index does not hold, carried on every search.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<Unread>,
}

/// How much of a long line is worth carrying back.
const MAX_LINE_TEXT: usize = 300;

impl CodeIndex {
    /// The query found in what the index holds, case-insensitively, as a plain
    /// substring: the queries this answers are names and literals, and a
    /// substring match is the one behaviour a reader can predict.
    pub fn search(&self, query: &str, opts: SearchOptions) -> CodeResult {
        let max_hits = if opts.max_hits == 0 { 60 } else { opts.max_hits };
        let max_lines = if opts.max_lines == 0 { 3 } else { opts.max_lines };
        let mut res = CodeResult { query: query.into(), progress: self.progress(), lost: self.lost(), ..Default::default() };
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return res;
        }
        let held = self.held.read().unwrap();
        for (r, code) in &held.sources {
            if !code.to_lowercase().contains(&needle) {
                continue;
            }
            res.matched += 1;
            if res.hits.len() >= max_hits {
                continue;
            }
            let (project, name) = split_ref(r);
            let mut hit = CodeHit { r#ref: r.clone(), project: project.into(), name: name.into(), ..Default::default() };
            for (i, line) in code.split('\n').enumerate() {
                let lower = line.to_lowercase();
                if !lower.contains(&needle) {
                    continue;
                }
                hit.count += lower.matches(&needle).count();
                if hit.lines.len() >= max_lines {
                    continue;
                }
                let (before, matched, after) = cut_around(line, &needle);
                hit.lines.push(CodeLine { n: i + 1, before, matched, after });
            }
            res.hits.push(hit);
        }
        res
    }
}

/// A line cut down to what a one-line row can show, split at the match, with an
/// ellipsis at each end that had to be dropped. The line is normalised first and
/// the match located afterwards, on the string the offsets will index.
fn cut_around(line: &str, needle: &str) -> (String, String, String) {
    let line = line.trim_end_matches([' ', '\t', '\r']).replace('\t', "    ");
    let line = line.trim_start_matches(' ');
    let Some((at, end)) = index_fold(line, needle) else {
        // The needle straddled the indentation just dropped: the line whole
        // beats dropping it, and an empty match says there is nothing to mark.
        return (line.into(), String::new(), String::new());
    };
    let (mut start, mut stop) = (0, line.len());
    if line.len() > MAX_LINE_TEXT {
        start = at.saturating_sub(MAX_LINE_TEXT / 3);
        stop = start + MAX_LINE_TEXT;
        if stop > line.len() {
            stop = line.len();
            start = line.len() - MAX_LINE_TEXT;
        }
        // The match itself is never cut.
        start = start.min(at);
        stop = stop.max(end);
        while !line.is_char_boundary(start) {
            start -= 1;
        }
        while !line.is_char_boundary(stop) {
            stop += 1;
        }
    }
    let mut before = line[start..at].to_string();
    let mut after = line[end..stop].to_string();
    if start > 0 {
        before.insert(0, '…');
    }
    if stop < line.len() {
        after.push('…');
    }
    (before, line[at..end].into(), after)
}

/// A case-insensitive find returning both ends of the match **in the string it
/// was given**: lowercasing can change a string's length — İ is two bytes and
/// folds to three — so an offset taken in a lowercased copy indexes the wrong
/// place in the original.
fn index_fold(line: &str, needle: &str) -> Option<(usize, usize)> {
    for (at, _) in line.char_indices() {
        let mut end = at;
        for c in line[at..].chars() {
            end += c.len_utf8();
            if end - at > needle.len() * 2 + 4 {
                break;
            }
            if line[at..end].to_lowercase() == needle {
                return Some((at, end));
            }
        }
    }
    None
}

impl Client {
    /// Every code recipe of an instance, from each project's recipe listing:
    /// one request, carrying the type the graph does not. A project that cannot
    /// be read is named: it is a hole in every search from then on.
    pub async fn instance_code_refs(&self, max: usize) -> Result<(Vec<CodeRef>, Vec<Unread>)> {
        let mut projects = self.list_projects().await?;
        let max = if max == 0 { DEFAULT_MAX_PROJECTS } else { max };
        let mut lost = Vec::new();
        if projects.len() > max {
            let n = projects.len();
            lost.extend(projects[max..].iter().map(|p| Unread {
                r#ref: p.key.clone(),
                reason: tr(format!("beyond the ceiling of {max} projects: this instance has {n}"), format!("au-delà du plafond de {max} projets : cette instance en a {n}")),
            }));
            projects.truncate(max);
        }
        let types = futures::future::join_all(projects.iter().map(|p| self.recipe_types(&p.key))).await;
        let mut refs = Vec::new();
        for (p, t) in projects.iter().zip(types) {
            match t {
                Err(e) => lost.push(Unread { r#ref: p.key.clone(), reason: read_failure(&e) }),
                Ok(t) => refs.extend(t.into_iter().filter(|(_, k)| is_code_recipe(k)).map(|(name, kind)| CodeRef {
                    r#ref: format!("{}.{}", p.key, name),
                    project: p.key.clone(),
                    name,
                    r#type: kind,
                })),
            }
        }
        refs.sort_by(|a, b| a.r#ref.cmp(&b.r#ref));
        lost.sort_by(|a, b| a.r#ref.cmp(&b.r#ref));
        Ok((refs, lost))
    }
}

#[cfg(test)]
mod tests;
