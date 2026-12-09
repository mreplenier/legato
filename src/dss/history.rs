//! An object's history, from the project's own Git repository.
//!
//! DSS commits every save of a project into a repository of its own — one file
//! per object, `recipes/compute_x.json` for the settings and
//! `recipes/compute_x.py` for the code — and exposes a log filtered by path and
//! the patch of any commit. A bundle is a tag on the commit it was built from,
//! so the deployments are in the same history as the saves.
//!
//! There is no "file at revision" call, so a version is never shown whole: what
//! is shown is a patch, read back into the lines the instance comparison draws.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::diff::DiffLine;
use super::projects::is_code_recipe;
use super::{Client, escape};

/// One entry of the log. Read back as well as written: the history cache keeps
/// commits on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commit {
    pub id: String,
    pub author: String,
    pub message: String,
    /// Milliseconds since the epoch.
    pub time: i64,
    /// The message as a line of a list says it: "Saved recipe: PROJECT.name" on
    /// every save of the object the list is about is noise.
    pub summary: String,
    /// The bundles built from this commit: the deployments.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bundles: Vec<BundleTag>,
}

/// A bundle as the log tags it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BundleTag {
    pub id: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub time: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct RawCommit {
    #[serde(deserialize_with = "super::nullable")]
    commit: String,
    #[serde(deserialize_with = "super::nullable")]
    author: String,
    #[serde(deserialize_with = "super::nullable")]
    message: String,
    #[serde(deserialize_with = "super::nullable")]
    timestamp: String,
    #[serde(deserialize_with = "super::nullable")]
    tags: Vec<RawTag>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct RawTag {
    #[serde(deserialize_with = "super::nullable")]
    name: String,
    #[serde(deserialize_with = "super::nullable")]
    timestamp: String,
}

/// How DSS names the tag of a bundle: dss-bundle-PROJECT-id.
fn bundle_id<'a>(project: &str, tag: &'a str) -> Option<&'a str> {
    tag.strip_prefix(&format!("dss-bundle-{project}-"))
}

impl RawCommit {
    fn commit(&self, project: &str) -> Commit {
        Commit {
            id: self.commit.clone(),
            author: self.author.clone(),
            message: self.message.clone(),
            time: parse_time(&self.timestamp),
            summary: summary(&self.message),
            bundles: self
                .tags
                .iter()
                .filter_map(|t| bundle_id(project, &t.name).map(|id| BundleTag { id: id.into(), time: parse_time(&t.timestamp) }))
                .collect(),
        }
    }
}

static REVERTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Reverted project \S+ to ([0-9a-f]+)").unwrap());

/// DSS's commit message for a rename. A dataset's names carry their project, a
/// recipe's do not, both seen on a real instance.
static RENAMED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Renamed (dataset|recipe) (?:\S+\.)?(\S+) to (?:\S+\.)?(\S+)").unwrap());

/// The messages DSS writes itself, worded; one it does not recognise is kept.
fn summary(message: &str) -> String {
    if message.starts_with("Saved ") {
        return tr("save", "enregistrement").into();
    }
    if message.starts_with("Created ") {
        return tr("creation", "création").into();
    }
    if message.starts_with("Deleted ") {
        return tr("deletion", "suppression").into();
    }
    if message.starts_with("Updated dataset ") && message.ends_with(" schema") {
        return tr("schema updated", "schéma mis à jour").into();
    }
    // Written when the recipe is changed for it rather than saved by someone.
    if message.starts_with("Updated recipe ") {
        return tr("updated by DSS", "mise à jour par DSS").into();
    }
    if let Some(m) = REVERTED.captures(message) {
        return format!("{} {}", tr("project reverted to", "projet restauré à"), &m[1][..m[1].len().min(8)]);
    }
    // Which object was renamed is said: a recipe's file changes when the dataset
    // it writes is renamed, and its list shows that commit too.
    if let Some(m) = RENAMED.captures(message) {
        let word = if &m[1] == "recipe" { tr("script renamed", "script renommé") } else { tr("dataset renamed", "dataset renommé") };
        return format!("{word}{} {} → {}", tr(":", " :"), &m[2], &m[3]);
    }
    message.trim().into()
}

fn parse_time(s: &str) -> i64 {
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return t.timestamp_millis();
    }
    chrono::DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.3f%z").map(|t| t.timestamp_millis()).unwrap_or(0)
}

impl Client {
    /// The project's history, newest first, filtered to one path when given.
    /// `next` is where the following page starts; empty at the end.
    pub async fn git_log(&self, project_key: &str, path: &str, start: &str, count: usize) -> Result<(Vec<Commit>, String)> {
        let count = count.to_string();
        let mut q = vec![("count", count.as_str())];
        if !path.is_empty() {
            q.push(("path", path));
        }
        if !start.is_empty() {
            q.push(("startCommit", start));
        }
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct Out {
            #[serde(deserialize_with = "super::nullable")]
            entries: Vec<RawCommit>,
            #[serde(deserialize_with = "super::nullable")]
            next_commit: String,
        }
        let out: Out = self.get(&format!("/projects/{}/git/actions/log", escape(project_key)), &q).await?;
        Ok((out.entries.iter().map(|e| e.commit(project_key)).collect(), out.next_commit))
    }

    /// The patch of one commit (`to` empty), or between two.
    pub async fn git_diff(&self, project_key: &str, from: &str, to: &str) -> Result<GitPatch> {
        let mut q = vec![("commitFrom", from)];
        if !to.is_empty() {
            q.push(("commitTo", to));
        }
        let raw: Value = self.get(&format!("/projects/{}/git/actions/diff", escape(project_key)), &q).await?;
        read_git_patch(project_key, &raw)
    }

    /// Every commit that touched an object's files, newest first.
    pub async fn object_history(&self, project_key: &str, files: &[String], count: usize) -> Result<(Vec<Commit>, bool)> {
        let mut by_id: HashMap<String, Commit> = HashMap::new();
        let mut more = false;
        let logs = futures::future::join_all(files.iter().map(|f| self.git_log(project_key, f, "", count))).await;
        for log in logs {
            let (commits, next) = log?;
            more |= !next.is_empty();
            for c in commits {
                by_id.insert(c.id.clone(), c);
            }
        }
        let mut out: Vec<Commit> = by_id.into_values().collect();
        out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
        if out.len() > count {
            out.truncate(count);
            more = true;
        }
        Ok((out, more))
    }

    /// An object's history across its renames: each commit that renamed it
    /// names the file it had before, whose commits are read too. `files` grows
    /// with the old paths, which a diff of the older commits is filtered on.
    #[allow(clippy::too_many_arguments)]
    pub async fn follow_renames(
        &self,
        project_key: &str,
        kind: &str,
        name: &str,
        recipe_type: &str,
        mut files: Vec<String>,
        count: usize,
    ) -> Result<(Vec<Commit>, Vec<String>, bool)> {
        let (mut commits, mut more) = self.object_history(project_key, &files, count).await?;
        let mut seen: HashSet<String> = HashSet::from([name.to_string()]);
        for _ in 0..5 {
            let old = commits.iter().find_map(|c| {
                let m = RENAMED.captures(&c.message)?;
                (&m[1] == kind && !seen.contains(&m[2]) && seen.contains(&m[3])).then(|| m[2].to_string())
            });
            let Some(old) = old else { break };
            seen.insert(old.clone());
            // The recipe's type, so that its code under the old name is followed
            // with its settings.
            files.extend(object_files(kind, &old, recipe_type).0);
            (commits, more) = self.object_history(project_key, &files, count).await?;
        }
        Ok((commits, files, more))
    }
}

/// One file of a commit's patch.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePatch {
    pub path: String,
    /// Where a renamed file was before.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub old_path: String,
    /// ADD, MODIFY, DELETE, RENAME…
    pub change_type: String,
    pub added: i64,
    pub removed: i64,
    /// The patch in the instance comparison's shape: `here` the line in the newer
    /// version, `there` in the older, a hunk header a folded run.
    #[serde(serialize_with = "super::null_empty")]
    pub lines: Vec<DiffLine>,
}

/// What changed between two commits, or in one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct GitPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Commit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<Commit>,
    pub files: Vec<FilePatch>,
}

/// A diff answer read; apart from the request so the shape a real instance
/// sends can be fed to it directly.
pub fn read_git_patch(project_key: &str, raw: &Value) -> Result<GitPatch> {
    let read = |k: &str| -> Option<RawCommit> { raw.get(k).filter(|v| !v.is_null()).and_then(|v| serde_json::from_value(v.clone()).ok()) };
    if !raw.is_object() {
        bail!("{}", tr("unreadable diff: unexpected answer", "diff illisible : réponse inattendue"));
    }
    let mut out = GitPatch {
        from: read("commitFrom").map(|c| c.commit(project_key)),
        to: read("commitTo").map(|c| c.commit(project_key)),
        files: Vec::new(),
    };
    for e in raw.get("entries").and_then(Value::as_array).into_iter().flatten() {
        let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let (old_path, new_path) = (s("oldPath"), s("newPath"));
        // A deleted file's new path is /dev/null in git's own spelling.
        let path = if new_path.is_empty() || new_path == "/dev/null" { old_path.clone() } else { new_path };
        let old = if !old_path.is_empty() && old_path != path && old_path != "/dev/null" { old_path } else { String::new() };
        let fc = e.get("fileChange").cloned().unwrap_or(Value::Null);
        let patch: Vec<String> = fc
            .get("patch")
            .and_then(Value::as_array)
            .map(|p| p.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        out.files.push(FilePatch {
            path,
            old_path: old,
            change_type: s("changeType"),
            added: fc.get("addedLines").and_then(Value::as_i64).unwrap_or(0),
            removed: fc.get("removedLines").and_then(Value::as_i64).unwrap_or(0),
            lines: read_patch(&patch),
        });
    }
    Ok(out)
}

static HUNK_HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").unwrap());

/// A unified patch as numbered lines. Between two hunks, and before the first,
/// the lines nobody touched are a folded run that says how many when it can.
fn read_patch(patch: &[String]) -> Vec<DiffLine> {
    let mut out: Vec<DiffLine> = Vec::new();
    let (mut old_no, mut new_no) = (0usize, 0usize);
    for line in patch {
        if let Some(m) = HUNK_HEADER.captures(line) {
            let old_start: usize = m[1].parse().unwrap_or(1);
            let new_start: usize = m[3].parse().unwrap_or(1);
            let skipped = new_start as i64 - 1 - new_no as i64;
            if skipped > 0 {
                out.push(DiffLine::new("@", &fold_text(skipped as usize), 0, 0));
            } else if !out.is_empty() {
                out.push(DiffLine::new("@", "…", 0, 0));
            }
            old_no = old_start.saturating_sub(1);
            new_no = new_start.saturating_sub(1);
            continue;
        }
        let Some(first) = line.chars().next() else { continue };
        let rest = &line[first.len_utf8()..];
        match first {
            '+' => {
                new_no += 1;
                out.push(DiffLine::new("+", rest, new_no, 0));
            }
            '-' => {
                old_no += 1;
                out.push(DiffLine::new("-", rest, 0, old_no));
            }
            ' ' => {
                old_no += 1;
                new_no += 1;
                out.push(DiffLine::new(" ", rest, new_no, old_no));
            }
            '\\' => {
                // "\ No newline at end of file": about the file, not a line of
                // it — but putting an old version back has to know it.
                if let Some(last) = out.last_mut().filter(|l| l.kind != "@") {
                    last.no_eol = true;
                }
            }
            _ => {}
        }
    }
    out
}

/// A file as it was before a patch, from the file as it is after it: the patch
/// undone. Every line the patch names is checked against the file first, and a
/// file that is not the one the patch was made on is refused — reading an old
/// version off a file that has drifted would give a text nobody ever saved.
pub fn reverse_file(current: &str, f: &FilePatch) -> Result<String> {
    if f.change_type == "ADD" {
        bail!("{}", tr("this file did not exist yet in this version", "ce fichier n'existait pas encore dans cette version"));
    }
    let ends_with_eol = current.ends_with('\n');
    let cur: Vec<&str> = if current.is_empty() { Vec::new() } else { current.strip_suffix('\n').unwrap_or(current).split('\n').collect() };
    let mut old: Vec<&str> = Vec::new();
    let mut at = 0;
    let (mut old_no_eol, mut saw_old) = (false, false);
    for l in &f.lines {
        match l.kind.as_str() {
            "@" => continue,
            "-" => {
                old.push(&l.text);
                old_no_eol = l.no_eol;
                saw_old = true;
                continue;
            }
            _ => {}
        }
        if l.here < 1 || l.here - 1 < at || l.here > cur.len() {
            return Err(anyhow!("{}", tr(format!("line {} of the patch does not exist in the file read", l.here), format!("la ligne {} du patch n'existe pas dans le fichier lu", l.here))));
        }
        old.extend_from_slice(&cur[at..l.here - 1]);
        at = l.here - 1;
        if cur[at] != l.text {
            bail!("{}", tr(format!("line {} is not the one the Git repository kept", l.here), format!("la ligne {} n'est pas celle que le dépôt Git a gardée", l.here)));
        }
        at += 1;
        if l.kind == " " {
            old.push(&l.text);
            old_no_eol = l.no_eol;
            saw_old = true;
        }
    }
    let reached_end = at == cur.len();
    old.extend_from_slice(&cur[at..]);
    let eol = if reached_end && saw_old { !old_no_eol } else { ends_with_eol };
    let mut out = old.join("\n");
    if eol && !old.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

fn fold_text(n: usize) -> String {
    if n == 1 { tr("… 1 identical line", "… 1 ligne identique").into() } else { tr(format!("… {n} identical lines"), format!("… {n} lignes identiques")) }
}

/// The files of the project's repository an object lives in. A recipe is two:
/// its settings, and its code under its language's extension. A type whose
/// extension is not known is followed through its settings alone, and said.
pub fn object_files(kind: &str, name: &str, recipe_type: &str) -> (Vec<String>, String) {
    match kind {
        "dataset" => (vec![format!("datasets/{name}.json")], String::new()),
        "scenario" => (vec![format!("scenarios/{name}.json"), format!("scenarios/{name}.py")], String::new()),
        "recipe" => {
            let mut files = vec![format!("recipes/{name}.json")];
            if let Some(ext) = code_extension(recipe_type) {
                files.push(format!("recipes/{name}.{ext}"));
                return (files, String::new());
            }
            if is_code_recipe(recipe_type) {
                return (
                    files,
                    tr(
                        format!("the code extension of a {recipe_type} script is not known here: only its settings are followed"),
                        format!("l'extension du code d'un script {recipe_type} n'est pas connue ici : seuls ses réglages sont suivis"),
                    ),
                );
            }
            (files, String::new())
        }
        _ => (Vec::new(), tr("this object has no known file in the project's history", "cet objet n'a pas de fichier connu dans l'historique du projet").into()),
    }
}

/// The extensions DSS gives a recipe's code in the repository. Python is seen on
/// a real instance; the others follow the language's own.
fn code_extension(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "python" | "cpython" | "pyspark" => "py",
        "sql_query" | "sql_script" | "spark_sql_query" | "impala" => "sql",
        "hive" => "hql",
        "r" | "sparkr" => "R",
        "shell" => "sh",
        "spark_scala" => "scala",
        "julia" => "jl",
        _ => return None,
    })
}

impl GitPatch {
    /// The patches of the given files, and how many others: a commit that saved
    /// a recipe and a dataset together changed both, and the panel about the
    /// recipe should say there was more to it.
    pub fn only_files(&self, files: &[String]) -> (Vec<FilePatch>, usize) {
        let want: HashSet<&String> = files.iter().collect();
        let kept: Vec<FilePatch> = self.files.iter().filter(|f| want.contains(&f.path)).cloned().collect();
        let others = self.files.len() - kept.len();
        (kept, others)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_reads_back_and_undoes() {
        let patch: Vec<String> =
            ["@@ -2,3 +2,3 @@", " b", "-c", "+C", " d", "\\ No newline at end of file"].iter().map(|s| s.to_string()).collect();
        let lines = read_patch(&patch);
        assert_eq!(lines[0].kind, "@");
        assert_eq!(lines[0].text, "… 1 ligne identique");
        let f = FilePatch { change_type: "MODIFY".into(), lines, ..Default::default() };
        assert_eq!(reverse_file("a\nb\nC\nd", &f).unwrap(), "a\nb\nc\nd");
        assert!(reverse_file("a\nb\nX\nd", &f).is_err());
    }

    #[test]
    fn messages_are_worded() {
        assert_eq!(summary("Renamed dataset P.old to P.new"), "dataset renommé : old → new");
        assert_eq!(summary("Reverted project P to 0123456789abcdef"), "projet restauré à 01234567");
        assert_eq!(summary("Saved recipe: P.x"), "enregistrement");
        assert_eq!(parse_time("2024-01-02T03:04:05.006+0100"), 1704161045006);
    }
}
