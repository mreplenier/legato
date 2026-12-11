//! Comparing one scenario across two instances.
//!
//! The flow comparison says *that* a scenario differs, in a line; a step reduced
//! to words keeps its verb and loses its body. This is the scenario itself, side
//! by side, down to the field that moved.
//!
//! Steps and triggers are *aligned* — by type and name, as ordered lists, so a
//! step inserted third is one step added and not every step after it changed —
//! and each pair is compared field by field on the raw settings. A field this
//! client has never heard of still differs, under its own path. What is left out
//! is named: the history each instance keeps of its own copy differs by
//! construction and says nothing about what the scenario does.

use crate::i18n::tr;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::diff::{DiffLine, MAX_DIFF_LINES, diff_lines};
use super::scenarios::{SCRIPT_IN_SETTINGS, ScenarioDefinition, StepView, TriggerView, maps_at, read_scenario, scenario_has_script};
use super::{Client, Obj, first_string, obj_of};

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

/// One scenario, on two instances.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioDiff {
    pub id: String,
    pub name: String,
    /// Everything compared here. False, never true, when a script could not be
    /// read on one side: "we could not look" is not "it matches".
    pub identical: bool,
    pub here_active: bool,
    pub there_active: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub here_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub there_type: String,
    /// Both sides aligned, in order; empty rather than absent.
    pub triggers: Vec<PartDiff<TriggerView>>,
    pub steps: Vec<PartDiff<StepView>>,
    /// Every other field that differs, by path.
    pub settings: Vec<FieldDiff>,
    /// The body of a script-bodied scenario, line by line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptDiff>,
    /// What was deliberately not compared, so "identique" does not claim more
    /// than it checked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored: Vec<String>,
    /// What the person asked not to compare: it differs for real and was set
    /// aside by a setting, named for the same reason.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waived: Vec<String>,
}

/// The comparison's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffOptions {
    /// Leaves out who a scenario runs as: it differs between a design node and
    /// an automation node by policy rather than by drift, and left in it turns
    /// every scenario into a difference.
    #[serde(default)]
    pub ignore_run_as: bool,
}

/// Whether a top-level key is who a scenario runs as. Not a prefix match:
/// `runAsync` starts with the same five letters.
fn is_run_as_key(key: &str) -> bool {
    let k = key.to_lowercase();
    k == "runas" || k.starts_with("runasuser")
}

/// One trigger or one step of either side: " " the same, "+" only here, "-" only
/// there, "~" both with different fields.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PartDiff<T> {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub here: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub there: Option<T>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDiff>,
}

/// One leaf of a definition that differs, at its JSON path — `params.sql`,
/// `params.builds[0].itemId` — the one name for it that is not a guess.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct FieldDiff {
    pub kind: String,
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub here: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub there: String,
    /// A value of several lines on both sides — a query — compared line by line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<DiffLine>,
}

/// The body of a script-bodied scenario on both sides.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptDiff {
    pub identical: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<DiffLine>,
    #[serde(skip_serializing_if = "is_false")]
    pub too_long: bool,
    /// What stopped the comparison: identical is then false, whatever the other
    /// side says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The top-level fields that record an instance's own copy rather than the
/// scenario.
const SCENARIO_HISTORY: [&str; 6] = ["versionTag", "creationTag", "lastRun", "nextRun", "lastRunOn", "lastSuccessfulRun"];

/// Reads one scenario on both instances, in parallel, and compares them.
pub async fn compare_scenario(here: &Client, there: &Client, project_key: &str, id: &str, opts: DiffOptions) -> Result<ScenarioDiff> {
    let (a, b) = tokio::join!(here.scenario_def(project_key, id), there.scenario_def(project_key, id));
    Ok(diff_scenarios(id, Some(&a?), Some(&b?), &there.instance().name, opts))
}

/// Compares two definitions of the same scenario. Pure.
pub fn diff_scenarios(id: &str, a: Option<&ScenarioDefinition>, b: Option<&ScenarioDefinition>, there: &str, opts: DiffOptions) -> ScenarioDiff {
    let sa = a.map(|d| &d.settings);
    let sb = b.map(|d| &d.settings);
    let (va, vb) = (read_scenario(sa), read_scenario(sb));
    let mut out = ScenarioDiff {
        id: id.into(),
        name: if va.name.is_empty() { id.into() } else { va.name.clone() },
        here_active: va.active,
        there_active: vb.active,
        here_type: va.r#type.clone(),
        there_type: vb.r#type.clone(),
        ..Default::default()
    };
    out.triggers = diff_parts(&maps_at(sa, &["triggers"]), &maps_at(sb, &["triggers"]), &va.triggers, &vb.triggers);
    let (pa, pb) = (sa.and_then(|s| obj_of(s, "params")), sb.and_then(|s| obj_of(s, "params")));
    out.steps = diff_parts(&maps_at(pa, &["steps"]), &maps_at(pb, &["steps"]), &va.steps, &vb.steps);
    let mut skip: HashSet<String> = ["triggers", "params.steps", "active", "type"].map(String::from).into();
    let has = |m: Option<&Obj>, k: &str| m.is_some_and(|m| m.contains_key(k));
    for key in SCENARIO_HISTORY {
        if has(sa, key) || has(sb, key) {
            skip.insert(key.into());
            out.ignored.push(key.into());
        }
    }
    // A script the settings carry is compared as a script below; left in here it
    // would be reported twice, once as one long string.
    if a.is_some_and(|d| d.payload_from == SCRIPT_IN_SETTINGS) || b.is_some_and(|d| d.payload_from == SCRIPT_IN_SETTINGS) {
        skip.insert("params.customScript.script".into());
    }
    if opts.ignore_run_as {
        let keys: BTreeSet<&String> = sa.into_iter().chain(sb).flat_map(|m| m.keys()).collect();
        for key in keys {
            if is_run_as_key(key) {
                skip.insert(key.clone());
                out.waived.push(key.clone());
            }
        }
    }
    out.settings = diff_fields(sa, sb, &skip);
    let empty = Obj::new();
    if scenario_has_script(sa.unwrap_or(&empty)) || scenario_has_script(sb.unwrap_or(&empty)) {
        out.script = Some(diff_script(a, b, there));
    }
    out.identical = out.here_active == out.there_active
        && out.here_type == out.there_type
        && out.settings.is_empty()
        && out.script.as_ref().is_none_or(|s| s.identical)
        && out.triggers.iter().all(|p| p.kind == " ")
        && out.steps.iter().all(|p| p.kind == " ");
    out
}

/// Two ordered lists of triggers or steps aligned and each pair compared;
/// `va`/`vb` are their readings, index for index.
fn diff_parts<T: Clone>(a: &[&Obj], b: &[&Obj], va: &[T], vb: &[T]) -> Vec<PartDiff<T>> {
    align(&part_keys(a), &part_keys(b))
        .into_iter()
        .map(|(i, j)| {
            let mut p = PartDiff {
                kind: String::new(),
                here: i.and_then(|i| va.get(i).cloned()),
                there: j.and_then(|j| vb.get(j).cloned()),
                fields: Vec::new(),
            };
            p.kind = match (i, j) {
                (_, None) => "+".into(),
                (None, _) => "-".into(),
                (Some(i), Some(j)) => {
                    p.fields = diff_fields(Some(a[i]), Some(b[j]), &HashSet::new());
                    if p.fields.is_empty() { " " } else { "~" }.into()
                }
            };
            p
        })
        .collect()
}

/// What makes two steps "the same step": their type and their name — not the
/// id, which a scenario rebuilt by hand does not share, and not the position.
fn part_keys(parts: &[&Obj]) -> Vec<String> {
    parts.iter().map(|p| format!("{}\0{}", first_string(p, &["type", "stepType"]), first_string(p, &["name"]))).collect()
}

/// Two ordered lists paired by their longest common subsequence of keys, in an
/// order that keeps both lists' own order.
fn align(a: &[String], b: &[String]) -> Vec<(Option<usize>, Option<usize>)> {
    let mut lcs = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((Some(i), Some(j)));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            out.push((Some(i), None));
            i += 1;
        } else {
            out.push((None, Some(j)));
            j += 1;
        }
    }
    out.extend((i..a.len()).map(|i| (Some(i), None)));
    out.extend((j..b.len()).map(|j| (None, Some(j))));
    out
}

/// Two definitions compared leaf by leaf; `skip` holds paths left out with
/// everything under them.
pub fn diff_fields(a: Option<&Obj>, b: Option<&Obj>, skip: &HashSet<String>) -> Vec<FieldDiff> {
    let (mut fa, mut fb) = (BTreeMap::new(), BTreeMap::new());
    if let Some(a) = a {
        flatten_obj("", a, skip, &mut fa);
    }
    if let Some(b) = b {
        flatten_obj("", b, skip, &mut fb);
    }
    let paths: BTreeSet<&String> = fa.keys().chain(fb.keys()).collect();
    let mut out = Vec::new();
    for p in paths {
        match (fa.get(p), fb.get(p)) {
            (Some(x), None) => out.push(FieldDiff { kind: "+".into(), path: p.clone(), here: leaf_text(x), ..Default::default() }),
            (None, Some(y)) => out.push(FieldDiff { kind: "-".into(), path: p.clone(), there: leaf_text(y), ..Default::default() }),
            (Some(x), Some(y)) => {
                let (tx, ty) = (leaf_text(x), leaf_text(y));
                if tx == ty {
                    continue;
                }
                let mut f = FieldDiff { kind: "~".into(), path: p.clone(), ..Default::default() };
                // Text of several lines is a body, read the way code is.
                if tx.contains('\n') || ty.contains('\n') {
                    let (la, lb): (Vec<String>, Vec<String>) =
                        (tx.split('\n').map(String::from).collect(), ty.split('\n').map(String::from).collect());
                    if la.len() <= MAX_DIFF_LINES && lb.len() <= MAX_DIFF_LINES {
                        f.lines = diff_lines(&la, &lb);
                    }
                }
                f.here = tx;
                f.there = ty;
                out.push(f);
            }
            (None, None) => {}
        }
    }
    out
}

fn flatten_obj(prefix: &str, m: &Obj, skip: &HashSet<String>, out: &mut BTreeMap<String, Value>) {
    for (k, child) in m {
        let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        flatten(&path, child, skip, out);
    }
}

/// Every leaf of v under its path. A list of plain values is one leaf — a
/// schedule's days read as one thing — and a list of objects is walked into.
/// An empty map or list is a leaf too: `reporters: []` against three is a
/// difference.
fn flatten(prefix: &str, v: &Value, skip: &HashSet<String>, out: &mut BTreeMap<String, Value>) {
    if skip.contains(prefix) {
        return;
    }
    match v {
        Value::Object(m) if m.is_empty() => {
            out.insert(prefix.into(), v.clone());
        }
        Value::Object(m) => flatten_obj(prefix, m, skip, out),
        Value::Array(list) if list.is_empty() || !list.iter().any(|x| x.is_object() || x.is_array()) => {
            out.insert(prefix.into(), v.clone());
        }
        Value::Array(list) => {
            for (i, child) in list.iter().enumerate() {
                flatten(&format!("{prefix}[{i}]"), child, skip, out);
            }
        }
        _ => {
            out.insert(prefix.into(), v.clone());
        }
    }
}

/// A value as the panel shows it: a string as itself — a query is read, not
/// unquoted — except the empty one, which would otherwise be nothing on screen.
fn leaf_text(v: &Value) -> String {
    match v {
        Value::String(s) if s.is_empty() => "\"\"".into(),
        Value::String(s) => s.clone(),
        v => crate::gojson::to_string(v),
    }
}

fn diff_script(a: Option<&ScenarioDefinition>, b: Option<&ScenarioDefinition>, there: &str) -> ScriptDiff {
    let with_note = |msg: String, d: Option<&ScenarioDefinition>| match d {
        Some(d) if !d.payload_note.is_empty() => format!("{msg} ({})", d.payload_note),
        _ => msg,
    };
    match (a, b) {
        (None, _) | (Some(ScenarioDefinition { payload_read: false, .. }), _) => {
            ScriptDiff { note: with_note(tr("the script could not be read here", "le script n'a pas pu être lu ici").into(), a), ..Default::default() }
        }
        (_, None) | (_, Some(ScenarioDefinition { payload_read: false, .. })) => {
            ScriptDiff { note: with_note(tr(format!("the script could not be read on {there}"), format!("le script n'a pas pu être lu sur {there}")), b), ..Default::default() }
        }
        (Some(a), Some(b)) if a.payload == b.payload => ScriptDiff { identical: true, ..Default::default() },
        (Some(a), Some(b)) => {
            let left: Vec<String> = a.payload.split('\n').map(String::from).collect();
            let right: Vec<String> = b.payload.split('\n').map(String::from).collect();
            if left.len() > MAX_DIFF_LINES || right.len() > MAX_DIFF_LINES {
                return ScriptDiff { too_long: true, ..Default::default() };
            }
            ScriptDiff { lines: diff_lines(&left, &right), ..Default::default() }
        }
    }
}

impl ScenarioDiff {
    /// The one-line verdict.
    pub fn summary(&self, here: &str, there: &str) -> String {
        let mut parts = Vec::new();
        if self.here_active != self.there_active {
            parts.push(if self.here_active { tr("active here, disabled there", "actif ici, désactivé là-bas") } else { tr("disabled here, active there", "désactivé ici, actif là-bas") }.to_string());
        }
        if self.here_type != self.there_type {
            parts.push(tr("different type", "type différent").into());
        }
        parts.extend(part_words(&self.triggers, ("trigger", "déclencheur"), "modifié"));
        parts.extend(part_words(&self.steps, ("step", "étape"), "modifiée"));
        let n = self.settings.len();
        if n > 0 {
            parts.push(tr(format!("{n} different setting{}", plural(n)), format!("{n} réglage{} différent{}", plural(n), plural(n))));
        }
        if let Some(s) = self.script.as_ref().filter(|s| !s.identical) {
            parts.push(if s.note.is_empty() { tr("different script", "script différent") } else { tr("script not compared", "script non comparé") }.into());
        }
        if parts.is_empty() {
            return format!("{here} → {there} · {}", tr("identical", "identiques"));
        }
        format!("{here} → {there} · {}", parts.join(", "))
    }
}

/// One list's differences counted; `noun` in English and in French, and
/// `changed` agrees with the French noun's gender.
fn part_words<T>(parts: &[PartDiff<T>], (en, noun): (&str, &str), changed: &str) -> Vec<String> {
    let count = |k: &str| parts.iter().filter(|p| p.kind == k).count();
    let (added, removed, modified) = (count("+"), count("-"), count("~"));
    let mut out = Vec::new();
    if added > 0 {
        let s = plural(added);
        out.push(tr(format!("{added} more {en}{s} here"), format!("{added} {noun}{s} de plus ici")));
    }
    if removed > 0 {
        let s = plural(removed);
        out.push(tr(format!("{removed} more {en}{s} there"), format!("{removed} {noun}{s} de plus là-bas")));
    }
    if modified > 0 {
        let s = plural(modified);
        out.push(tr(format!("{modified} {en}{s} changed"), format!("{modified} {noun}{s} {changed}{s}")));
    }
    out
}

#[cfg(test)]
mod tests;
