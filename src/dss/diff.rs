//! Comparing the same project on two instances.
//!
//! The question asked before every deployment that nothing in DSS answers in one
//! place: *is what is running in prod the project I have in front of me?*
//!
//! Split in two on purpose. A snapshot is everything about one project on one
//! instance that a difference could be visible in, gathered in a few requests.
//! The comparison is a pure function over two snapshots, so the rules about
//! what counts as a difference can be tested exhaustively. A recipe's *code* is
//! a second pass, `compare_code`, run over the recipes found on both sides.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use futures::future::join_all;
use serde::Serialize;

use super::create::field_value;
use super::datasets::{DatasetSettings, read_dataset_settings};
use super::delete::address;
use super::projects::{ObjectTypes, RecipeAndPayload};
use super::scenariodiff::{DiffOptions, FieldDiff, ScenarioDiff, diff_scenarios};
use super::scenarios::{ScenarioDefinition, ScenarioView, read_scenario};
use super::{Client, str_of};
use crate::model::NodeKind;

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

/// One project on one instance, reduced to what a comparison needs.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub instance: String,
    pub project: String,
    pub objects: BTreeMap<String, ObjectState>,
    /// The recipe listing could not be read, and why: without it no recipe is
    /// known to hold code and none has its code compared — which must be said,
    /// or it reads as "no code difference".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub types_unread: String,
}

/// One object of a flow, as far as a comparison can see it.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectState {
    pub r#ref: String,
    pub name: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sub_type: String,
    /// The declared schema, sorted, as "name:type": a list rather than a hash so
    /// that a difference can say which columns moved.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
    /// Where the data is, and the recipe that writes it: two ways the same name
    /// means something else on the other instance.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub producer: String,
    /// Whether this object runs on its own, for a scenario: absent is "this kind
    /// of object has no such state", not false.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// A scenario in words — when it runs, and what it does.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schedule: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// The definition a scenario's words were read from, for what words cannot
    /// carry: two SQL steps both read "Runs SQL" and differ in the query.
    #[serde(skip)]
    pub(crate) scenario: Option<ScenarioDefinition>,
}

/// Every object of either side, and what differs.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct FlowDiff {
    pub project: String,
    /// The instance being looked at, and the one it is compared against.
    pub here: String,
    pub there: String,
    #[serde(serialize_with = "super::null_empty")]
    pub objects: Vec<DiffObject>,
    pub counts: DiffCounts,
}

/// The headline, so the pill can say how much differs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffCounts {
    pub same: usize,
    pub only_here: usize,
    pub only_there: usize,
    pub changed: usize,
}

/// One object and its verdict.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DiffObject {
    pub r#ref: String,
    pub name: String,
    pub kind: String,
    /// same, only_here, only_there, changed — from where the reader stands.
    pub status: String,
    /// What differs, in the words someone would use about it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
}

pub const DIFF_SAME: &str = "same";
pub const DIFF_ONLY_HERE: &str = "only_here";
pub const DIFF_ONLY_THERE: &str = "only_there";
pub const DIFF_CHANGED: &str = "changed";

/// How a scenario is keyed in a snapshot: prefixed, because a scenario and a
/// dataset may share a name and are not the same object.
pub fn scenario_ref(id: &str) -> String {
    format!("scenario:{id}")
}

impl Client {
    /// One project on this client's instance: the flow graph, the recipe types,
    /// the scenarios and the dataset listing. A listing that cannot be read
    /// costs its part of the comparison, never the whole answer.
    pub async fn snapshot_flow(&self, project_key: &str) -> Result<Snapshot> {
        let mut graph = self.flow_graph(project_key).await?;
        let mut snap = Snapshot { instance: self.instance().name.clone(), project: project_key.into(), ..Default::default() };
        // The graph of a real instance carries no recipe type: without the
        // listing the code pass found no code recipe and compared nothing.
        match self.recipe_types(project_key).await {
            Err(e) => snap.types_unread = format!("{e:#}"),
            Ok(types) => ObjectTypes { recipes: types, ..Default::default() }.attach_types(&mut graph),
        }
        let kinds: HashMap<&str, NodeKind> = graph.nodes.iter().map(|n| (n.id.as_str(), n.kind)).collect();
        let producer: HashMap<&str, &str> = graph
            .edges
            .iter()
            .filter(|e| kinds.get(e.from.as_str()) == Some(&NodeKind::Recipe))
            .map(|e| (e.to.as_str(), e.from.as_str()))
            .collect();
        for n in graph.nodes.iter().filter(|n| !n.foreign()) {
            snap.objects.insert(
                n.id.clone(),
                ObjectState {
                    r#ref: n.id.clone(),
                    name: n.name.clone(),
                    kind: n.kind.to_string(),
                    sub_type: n.sub_type.clone(),
                    producer: producer.get(n.id.as_str()).unwrap_or(&"").to_string(),
                    ..Default::default()
                },
            );
        }
        // The scenarios, which the flow graph knows nothing about: a scenario
        // active here and switched off there leaves two flows that read alike and
        // one instance that has quietly stopped building itself.
        if let Ok(scenarios) = self.list_scenarios(project_key).await {
            let defs = join_all(scenarios.iter().map(|sc| self.scenario_def(project_key, &sc.id))).await;
            for (sc, def) in scenarios.iter().zip(defs) {
                let Ok(def) = def else { continue };
                let mut state = scenario_state(&sc.id, &read_scenario(Some(&def.settings)));
                state.scenario = Some(def);
                snap.objects.insert(scenario_ref(&sc.id), state);
            }
        }
        let Ok(defs) = self.list_datasets(project_key).await else { return Ok(snap) };
        for def in &defs {
            let name = str_of(def, "name");
            let Some(state) = snap.objects.get_mut(name).filter(|_| !name.is_empty()) else { continue };
            if state.sub_type.is_empty() {
                state.sub_type = str_of(def, "type").into();
            }
            let settings = read_dataset_settings(name, def);
            state.columns = column_list(&settings);
            state.address = address(&settings);
            let conn = field_value(&settings.storage, "connection");
            if !conn.is_empty() {
                state.address = format!("{conn}:{}", state.address);
            }
        }
        Ok(snap)
    }
}

fn column_list(s: &DatasetSettings) -> Vec<String> {
    let mut out: Vec<String> = s.columns.iter().map(|c| format!("{}:{}", c.name, c.r#type)).collect();
    out.sort();
    out
}

/// Two snapshots of the same project compared. Pure; ordered as a list of
/// things to do: changed first, then what only one side has, then the rest.
pub fn diff_snapshots(here: &Snapshot, there: &Snapshot, opts: DiffOptions) -> FlowDiff {
    let mut out = FlowDiff { project: here.project.clone(), here: here.instance.clone(), there: there.instance.clone(), ..Default::default() };
    for (r, a) in &here.objects {
        let obj = |status: &str, reasons: Vec<String>| DiffObject {
            r#ref: r.clone(),
            name: a.name.clone(),
            kind: a.kind.clone(),
            status: status.into(),
            reasons,
        };
        let Some(b) = there.objects.get(r) else {
            out.objects.push(obj(DIFF_ONLY_HERE, Vec::new()));
            out.counts.only_here += 1;
            continue;
        };
        let reasons = compare(a, b, &there.instance, opts);
        if reasons.is_empty() {
            out.counts.same += 1;
            out.objects.push(obj(DIFF_SAME, Vec::new()));
        } else {
            out.counts.changed += 1;
            out.objects.push(obj(DIFF_CHANGED, reasons));
        }
    }
    for (r, b) in there.objects.iter().filter(|(r, _)| !here.objects.contains_key(*r)) {
        out.counts.only_there += 1;
        out.objects.push(DiffObject {
            r#ref: r.clone(),
            name: b.name.clone(),
            kind: b.kind.clone(),
            status: DIFF_ONLY_THERE.into(),
            reasons: Vec::new(),
        });
    }
    sort_objects(&mut out.objects);
    out
}

/// The order a comparison is read in, the same after the code pass turns a match
/// into a difference.
fn sort_objects(objects: &mut [DiffObject]) {
    let rank = |s: &str| match s {
        DIFF_CHANGED => 0,
        DIFF_ONLY_HERE => 1,
        DIFF_ONLY_THERE => 2,
        _ => 3,
    };
    objects.sort_by(|a, b| rank(&a.status).cmp(&rank(&b.status)).then_with(|| a.r#ref.cmp(&b.r#ref)));
}

pub(super) fn scenario_state(id: &str, v: &ScenarioView) -> ObjectState {
    ObjectState {
        r#ref: scenario_ref(id),
        name: if v.name.is_empty() { id.into() } else { v.name.clone() },
        kind: "scenario".into(),
        sub_type: v.r#type.clone(),
        active: Some(v.active),
        schedule: v
            .triggers
            .iter()
            .map(|t| if t.reason.is_empty() { t.summary.clone() } else { format!("{} ({})", t.summary, t.reason) })
            .collect(),
        steps: v.steps.iter().map(|s| if s.enabled { s.summary.clone() } else { format!("{} [{}]", s.summary, tr("disabled", "désactivée")) }).collect(),
        ..Default::default()
    }
}

/// What differs between two scenarios of the same name.
fn compare_scenario(a: &ObjectState, b: &ObjectState, there: &str, opts: DiffOptions) -> Vec<String> {
    let mut reasons = Vec::new();
    if let (Some(x), Some(y)) = (a.active, b.active) {
        // First, and in these words: the difference a deployment does not carry
        // and that neither flow shows.
        if x != y {
            reasons.push(if x {
                tr(format!("active here, disabled on {there}"), format!("actif ici, désactivé sur {there}"))
            } else {
                tr(format!("disabled here, active on {there}"), format!("désactivé ici, actif sur {there}"))
            });
        }
    }
    if a.schedule.join(" | ") != b.schedule.join(" | ") {
        let (x, y) = (join_or_none(&a.schedule), join_or_none(&b.schedule));
        reasons.push(tr(format!("trigger « {x} » here, « {y} » on {there}"), format!("déclencheur « {x} » ici, « {y} » sur {there}")));
    }
    if a.steps.len() != b.steps.len() {
        let (x, y) = (a.steps.len(), b.steps.len());
        reasons.push(tr(format!("{x} steps here, {y} on {there}"), format!("{x} étapes ici, {y} sur {there}")));
    } else {
        for (i, (x, y)) in a.steps.iter().zip(&b.steps).enumerate() {
            if x != y {
                let n = i + 1;
                reasons.push(tr(format!("step {n}: « {x} » here, « {y} » on {there}"), format!("étape {n} : « {x} » ici, « {y} » sur {there}")));
            }
        }
    }
    if let (Some(sa), Some(sb)) = (&a.scenario, &b.scenario) {
        reasons.extend(unworded_reasons(&diff_scenarios("", Some(sa), Some(sb), there, opts)));
    }
    reasons
}

/// The differences the words cannot see: a step or a trigger that reads the
/// same and is not the same, a setting no sentence mentions, a script.
fn unworded_reasons(d: &ScenarioDiff) -> Vec<String> {
    let mut out = Vec::new();
    for p in &d.triggers {
        if let (Some(h), Some(t)) = (&p.here, &p.there) {
            if p.kind == "~" && h.summary == t.summary && h.reason == t.reason {
                let (s, f) = (&h.summary, field_paths(&p.fields));
                out.push(tr(format!("trigger « {s} »: {f}"), format!("déclencheur « {s} » : {f}")));
            }
        }
    }
    for p in &d.steps {
        if let (Some(h), Some(t)) = (&p.here, &p.there) {
            if p.kind == "~" && h.summary == t.summary && h.enabled == t.enabled {
                let (i, n, f) = (h.index, &h.name, field_paths(&p.fields));
                out.push(tr(format!("step {i} « {n} »: {f}"), format!("étape {i} « {n} » : {f}")));
            }
        }
    }
    if !d.settings.is_empty() {
        out.push(format!("{} {}", tr("settings:", "réglages :"), field_paths(&d.settings)));
    }
    if let Some(s) = d.script.as_ref().filter(|s| !s.identical) {
        if !s.note.is_empty() {
            out.push(s.note.clone());
        } else if s.too_long {
            out.push(tr("different script (too long to be counted line by line)", "script différent (trop long pour être compté ligne à ligne)").into());
        } else {
            let added = s.lines.iter().filter(|l| l.kind == "+").count();
            let removed = s.lines.iter().filter(|l| l.kind == "-").count();
            out.push(tr(format!("different script: +{added} here, −{removed} there"), format!("script différent : +{added} ici, −{removed} là-bas")));
        }
    }
    out
}

/// The fields that differ, three at most: past that the list is not read.
fn field_paths(fields: &[FieldDiff]) -> String {
    let mut names: Vec<String> = fields.iter().take(3).map(|f| f.path.clone()).collect();
    if fields.len() > 3 {
        let n = fields.len() - 3;
        names.push(tr(format!("and {n} other{}", plural(n)), format!("et {n} autre{}", plural(n))));
    }
    let verb = if fields.len() > 1 { tr(" differ", " diffèrent") } else { tr(" differs", " diffère") };
    format!("{}{verb}", names.join(", "))
}

fn join_or_none(words: &[String]) -> String {
    if words.is_empty() { tr("none", "aucun").into() } else { words.join(", ") }
}

/// The whole definition of "different", deliberately short: everything it
/// reports is something a deployment would have to account for.
pub(super) fn compare(a: &ObjectState, b: &ObjectState, there: &str, opts: DiffOptions) -> Vec<String> {
    if a.kind != b.kind {
        // Two kinds of object sharing a name have nothing else worth comparing.
        // The interface calls DSS's recipes scripts.
        let word = |k: &str| if k == "recipe" { "script".to_string() } else { k.to_string() };
        let (x, y) = (word(&a.kind), word(&b.kind));
        return vec![tr(format!("{x} here, {y} there"), format!("{x} ici, {y} là-bas"))];
    }
    if a.kind == "scenario" {
        return compare_scenario(a, b, there, opts);
    }
    let mut reasons = Vec::new();
    if a.sub_type != b.sub_type && !a.sub_type.is_empty() && !b.sub_type.is_empty() {
        reasons.push(tr(format!("type {} here, {} on {there}", a.sub_type, b.sub_type), format!("type {} ici, {} sur {there}", a.sub_type, b.sub_type)));
    }
    if !a.address.is_empty() && !b.address.is_empty() && a.address != b.address {
        reasons.push(tr(format!("address {} here, {} on {there}", a.address, b.address), format!("adresse {} ici, {} sur {there}", a.address, b.address)));
    }
    if a.producer != b.producer {
        reasons.push(match (a.producer.is_empty(), b.producer.is_empty()) {
            (true, _) => tr(format!("written by {} on {there}, by nothing here", b.producer), format!("écrit par {} sur {there}, par rien ici", b.producer)),
            (_, true) => tr(format!("written by {} here, by nothing on {there}", a.producer), format!("écrit par {} ici, par rien sur {there}", a.producer)),
            _ => tr(format!("written by {} here, by {} on {there}", a.producer, b.producer), format!("écrit par {} ici, par {} sur {there}", a.producer, b.producer)),
        });
    }
    // Only where both sides declare a schema: a dataset never built on one side
    // declares nothing, and "every column is gone" would bury the
    // differences that are real.
    if !a.columns.is_empty() && !b.columns.is_empty() {
        let (added, removed) = column_delta(&a.columns, &b.columns);
        if added + removed > 0 {
            reasons.push(schema_sentence(added, removed, there));
        }
    }
    reasons
}

/// What this side has that the other does not, and the other way round. A type
/// change shows as one of each, which is what it is.
fn column_delta(here: &[String], there: &[String]) -> (usize, usize) {
    let (h, t): (HashSet<&String>, HashSet<&String>) = (here.iter().collect(), there.iter().collect());
    (here.iter().filter(|c| !t.contains(c)).count(), there.iter().filter(|c| !h.contains(c)).count())
}

fn schema_sentence(added: usize, removed: usize, there: &str) -> String {
    let mut parts = Vec::new();
    if added > 0 {
        parts.push(tr(format!("{added} more here"), format!("{added} de plus ici")));
    }
    if removed > 0 {
        parts.push(tr(format!("{removed} more on {there}"), format!("{removed} de plus sur {there}")));
    }
    format!("{} {}", tr("different schema:", "schéma différent :"), parts.join(", "))
}

/// The drill-down: the same recipe's code on both sides, each with its type —
/// the page colours each line with the language of the side it came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeDiff {
    pub name: String,
    pub here: String,
    pub there: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub here_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub there_type: String,
    pub identical: bool,
    /// Computed here rather than in the browser: it is a calculation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<DiffLine>,
    /// Compared as wholes rather than line by line, for files too long to.
    #[serde(skip_serializing_if = "is_false")]
    pub too_long: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One line of a comparison: " " both sides, "+" only here, "-" only there,
/// "@" a folded run of identical lines whose text says how many.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub kind: String,
    pub text: String,
    /// The line in each file, from one, zero on the side that does not have it:
    /// a line is the fortieth here and the thirty-eighth over there.
    #[serde(skip_serializing_if = "is_zero")]
    pub here: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub there: usize,
    /// git's "\ No newline at end of file" after this line: not painted, but
    /// putting an old version back needs it.
    #[serde(skip)]
    pub no_eol: bool,
}

impl DiffLine {
    pub(crate) fn new(kind: &str, text: &str, here: usize, there: usize) -> DiffLine {
        DiffLine { kind: kind.into(), text: text.into(), here, there, no_eol: false }
    }
}

/// Where a line-by-line comparison stops being worth its cost.
pub const MAX_DIFF_LINES: usize = 3000;

/// Two files compared line by line, by longest common subsequence: the inputs
/// are one recipe each, the cost quadratic in a few hundred at most.
pub fn diff_lines(a: &[String], b: &[String]) -> Vec<DiffLine> {
    let mut lcs = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(DiffLine::new(" ", &a[i], i + 1, j + 1));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            out.push(DiffLine::new("+", &a[i], i + 1, 0));
            i += 1;
        } else {
            out.push(DiffLine::new("-", &b[j], 0, j + 1));
            j += 1;
        }
    }
    out.extend((i..a.len()).map(|i| DiffLine::new("+", &a[i], i + 1, 0)));
    out.extend((j..b.len()).map(|j| DiffLine::new("-", &b[j], 0, j + 1)));
    fold(out)
}

/// How many identical lines are kept either side of a change.
const FOLD_CONTEXT: usize = 2;

/// Long runs of identical lines replaced with one line saying how many.
fn fold(lines: Vec<DiffLine>) -> Vec<DiffLine> {
    let mut keep = vec![false; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        if l.kind != " " {
            for k in i.saturating_sub(FOLD_CONTEXT)..=(i + FOLD_CONTEXT).min(lines.len() - 1) {
                keep[k] = true;
            }
        }
    }
    let mut out = Vec::new();
    let mut run = 0;
    let flush = |out: &mut Vec<DiffLine>, run: &mut usize| {
        if *run > 0 {
            let word = if *run == 1 { tr("identical line", "ligne identique") } else { tr("identical lines", "lignes identiques") };
            out.push(DiffLine::new("@", &format!("… {run} {word}"), 0, 0));
            *run = 0;
        }
    };
    for (i, l) in lines.into_iter().enumerate() {
        if keep[i] {
            flush(&mut out, &mut run);
            out.push(l);
        } else {
            run += 1;
        }
    }
    flush(&mut out, &mut run);
    out
}

/// What the bulk pass found about one recipe's code: whether it differs, and by
/// how much — not how, which is asked one recipe at a time in the editor.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CodeVerdict {
    #[serde(skip_serializing_if = "is_false")]
    pub differs: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub added: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub removed: usize,
    /// What stopped it, when something did.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Bounds the bulk pass; what is left out is counted by the caller and said.
pub const MAX_CODE_RECIPES: usize = 400;

/// The code of every recipe named, read on both instances together, and which
/// differ. A recipe whose code cannot be read on one side is reported as
/// unread, never as identical: "we could not look" is not "it matches".
pub async fn compare_code(here: &Client, there: &Client, project_key: &str, names: &[String]) -> HashMap<String, CodeVerdict> {
    let names = &names[..names.len().min(MAX_CODE_RECIPES)];
    join_all(names.iter().map(|name| async move { (name.clone(), code_verdict(here, there, project_key, name).await) }))
        .await
        .into_iter()
        .collect()
}

async fn code_verdict(here: &Client, there: &Client, project_key: &str, name: &str) -> CodeVerdict {
    let (a, b) = tokio::join!(here.recipe(project_key, name), there.recipe(project_key, name));
    let (a, b) = match (a, b) {
        (Err(e), _) => return CodeVerdict { note: tr(format!("code not read here: {e:#}"), format!("code non lu ici : {e:#}")), ..Default::default() },
        (_, Err(e)) => {
            let there = &there.instance().name;
            return CodeVerdict { note: tr(format!("code not read on {there}: {e:#}"), format!("code non lu sur {there} : {e:#}")), ..Default::default() };
        }
        (Ok(a), Ok(b)) => (a.payload, b.payload),
    };
    if a == b {
        return CodeVerdict::default();
    }
    let mut v = CodeVerdict { differs: true, ..Default::default() };
    let (left, right): (Vec<String>, Vec<String>) = (a.split('\n').map(String::from).collect(), b.split('\n').map(String::from).collect());
    if left.len() > MAX_DIFF_LINES || right.len() > MAX_DIFF_LINES {
        v.note = tr("too long to be counted line by line", "trop long pour être compté ligne à ligne").into();
        return v;
    }
    for l in diff_lines(&left, &right) {
        match l.kind.as_str() {
            "+" => v.added += 1,
            "-" => v.removed += 1,
            _ => {}
        }
    }
    v
}

/// Folds the bulk pass into a comparison already made: a recipe that matched on
/// everything two listings can see and whose code does not match becomes a
/// difference — the case the whole pass exists for.
pub fn add_code_diff(d: &mut FlowDiff, verdicts: &HashMap<String, CodeVerdict>) {
    if verdicts.is_empty() {
        return;
    }
    for o in &mut d.objects {
        let Some(v) = verdicts.get(&o.r#ref) else { continue };
        if !v.note.is_empty() && !v.differs {
            // Nothing claimed about code that could not be read.
            o.reasons.push(v.note.clone());
        } else if v.differs {
            let reason = if v.added > 0 || v.removed > 0 {
                tr(format!("different code: +{} here, −{} there", v.added, v.removed), format!("code différent : +{} ici, −{} là-bas", v.added, v.removed))
            } else if !v.note.is_empty() {
                format!("{} ({})", tr("different code", "code différent"), v.note)
            } else {
                tr("different code", "code différent").into()
            };
            o.reasons.push(reason);
            if o.status == DIFF_SAME {
                o.status = DIFF_CHANGED.into();
                d.counts.same -= 1;
                d.counts.changed += 1;
            }
        }
    }
    sort_objects(&mut d.objects);
}

/// One recipe's payload read from two instances, for a recipe someone asked
/// about: one request per side, fine for one and absurd for four hundred.
pub async fn compare_recipe(here: &Client, there: &Client, project_key: &str, name: &str) -> Result<RecipeDiff> {
    let a: RecipeAndPayload = here.recipe(project_key, name).await?;
    let b: RecipeAndPayload = there.recipe(project_key, name).await?;
    let mut out = RecipeDiff {
        name: name.into(),
        here_type: a.r#type().into(),
        there_type: b.r#type().into(),
        identical: a.payload == b.payload,
        here: a.payload,
        there: b.payload,
        ..Default::default()
    };
    if out.identical {
        return Ok(out);
    }
    let left: Vec<String> = out.here.split('\n').map(String::from).collect();
    let right: Vec<String> = out.there.split('\n').map(String::from).collect();
    if left.len() > MAX_DIFF_LINES || right.len() > MAX_DIFF_LINES {
        out.too_long = true;
        return Ok(out);
    }
    out.lines = diff_lines(&left, &right);
    Ok(out)
}

#[cfg(test)]
mod tests;
