//! Changing where several datasets live, at once.
//!
//! The day it is needed is a migration: a connection renamed, a study moved
//! from the sandbox schema to the shared one, forty tables pointed at the
//! recette warehouse. Split like the zone move and the deletion: a plan that
//! reads and writes nothing, then a write of exactly what the plan named — each
//! dataset re-read and checked against the plan, a field changed in DSS between
//! the two refused for that dataset rather than overwritten.
//!
//! The connection and the containers above the object are shared by a set and
//! are set whole. The object itself — a table, a path — is each dataset's own,
//! and is changed by replacing a part of it ("/sandbox/" by "/shared/").

use crate::i18n::tr;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::{Result, anyhow, bail};
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::datasets::STORAGE_FIELDS;
use super::sampleprofile::ValueCount;
use super::{Client, Obj, bool_of, escape, obj_of, str_of};
use crate::model::{Graph, NodeKind};

fn is_false(b: &bool) -> bool {
    !*b
}

/// One change asked of every dataset in a set. With `find` empty it sets the
/// field to `value`; with `find`, it replaces every occurrence of it by `value`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StorageEdit {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub find: String,
}

/// What a set of datasets looks like now: which address fields they carry and
/// with which values. What the panel opens on, before any edit is typed.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageSurvey {
    /// How many of the objects asked about are this project's datasets;
    /// `others` the rest of the selection, which storage has nothing to say of.
    pub datasets: usize,
    pub others: usize,
    pub fields: Vec<StorageFieldSummary>,
    pub connections: Vec<ConnectionChoice>,
    /// The instance answered the list of its connections. When it did not, the
    /// suggestions are this project's, and a connection nothing here uses
    /// cannot have its type checked.
    pub instance_connections: bool,
}

/// One address field across the set.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StorageFieldSummary {
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_false")]
    pub wide: bool,
    /// How many datasets of the set have this field at all.
    pub carried: usize,
    pub values: Vec<ValueCount>,
}

/// A connection the set could be pointed at.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ConnectionChoice {
    pub name: String,
    /// The connection's kind as a dataset on it is typed, empty when nothing
    /// says it.
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    /// How many of the project's datasets already sit on it.
    pub used: usize,
}

/// What the edits would do, dataset by dataset.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StoragePlan {
    #[serde(flatten)]
    pub survey: StorageSurvey,
    pub edits: Vec<StorageEdit>,
    pub changing: Vec<StorageChange>,
    pub unchanged: Vec<StorageSkip>,
    pub refused: Vec<StorageSkip>,
    /// What the plan could not settle or wants said before anything is written.
    pub notes: Vec<String>,
}

/// One dataset that will change, field by field.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StorageChange {
    pub r#ref: String,
    pub name: String,
    #[serde(skip_serializing_if = "is_false")]
    pub managed: bool,
    pub fields: Vec<FieldChange>,
    /// The edits that do not apply to this one, with why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

/// One field of one dataset, before and after. `from` is also what the write
/// checks the dataset still holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
}

/// A dataset the edits leave as it is, and why. `already` is the quiet case.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StorageSkip {
    pub r#ref: String,
    pub name: String,
    pub reason: String,
    #[serde(skip_serializing_if = "is_false")]
    pub already: bool,
}

/// One dataset to change, as a plan named it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StorageWrite {
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "super::nullable")]
    pub fields: Vec<FieldChange>,
}

/// How one write went.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StorageResult {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn storage_field(key: &str) -> Option<(&'static str, &'static str, bool)> {
    STORAGE_FIELDS.iter().find(|(k, _, _)| *k == key).map(|&(k, label, wide)| (k, super::datasets::storage_label(label), wide))
}


/// Refuses what cannot be meant: a table set whole across a set would give
/// forty datasets the same table, so the object fields only take a replacement;
/// a container has no "part" anyone would replace, so it is set.
fn check_edits(edits: &[StorageEdit]) -> Result<Vec<StorageEdit>> {
    let mut out = Vec::with_capacity(edits.len());
    let mut seen = HashSet::new();
    for e in edits {
        let mut e = e.clone();
        e.key = e.key.trim().to_string();
        let (key, label, wide) = storage_field(&e.key).ok_or_else(|| anyhow!("{} {:?}", tr("unknown field:", "champ inconnu :"), e.key))?;
        if !seen.insert(key) {
            bail!("{}", tr(format!("{label} asked for twice"), format!("{label} demandé deux fois")));
        }
        e.value = e.value.trim().to_string();
        if wide && key != "connection" {
            if e.find.is_empty() {
                bail!(
                    "{}",
                    tr(
                        format!("{label}: say what to replace — one name given to every dataset would point to a single object"),
                        format!("{label} : indiquez ce qu'il faut remplacer — un même nom donné à tous les datasets ne désignerait qu'un seul objet")
                    )
                );
            }
        } else if !e.find.is_empty() {
            bail!("{}", tr(format!("{label} is replaced whole"), format!("{label} se remplace en entier")));
        }
        if key == "connection" && e.value.is_empty() {
            bail!("{}", tr("a connection cannot be empty", "une connexion ne peut pas être vide"));
        }
        out.push(e);
    }
    Ok(out)
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

/// What edits would do to the datasets refs name. Pure: `defs` is the project's
/// dataset listing, and `instance` what the instance said of its connections, by
/// dataset type — a type missing from it when it did not say. With no edits it
/// is the survey alone.
pub fn plan_storage(
    g: &Graph,
    defs: &[Obj],
    refs: &[String],
    edits: &[StorageEdit],
    instance: &BTreeMap<String, Vec<String>>,
) -> Result<StoragePlan> {
    let edits = check_edits(edits)?;
    let mut by_name: HashMap<&str, &Obj> = HashMap::new();
    // What each connection is, as far as this project shows it: the type of the
    // datasets sitting on it, two kept as two.
    let mut conn_types: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut conn_used: HashMap<String, usize> = HashMap::new();
    for def in defs {
        let name = str_of(def, "name");
        if name.is_empty() {
            continue;
        }
        by_name.insert(name, def);
        let conn = obj_of(def, "params").map(|p| str_of(p, "connection")).unwrap_or("");
        if conn.is_empty() {
            continue;
        }
        *conn_used.entry(conn.into()).or_default() += 1;
        let ty = str_of(def, "type");
        if !ty.is_empty() {
            conn_types.entry(conn.into()).or_default().insert(ty.into());
        }
    }
    let mut plan = StoragePlan { edits: edits.clone(), ..Default::default() };
    let mut members: Vec<(String, String, &Obj)> = Vec::new();
    let mut seen = HashSet::new();
    for r in refs {
        if r.is_empty() || !seen.insert(r) {
            continue;
        }
        let skip = |name: &str, reason: String| StorageSkip { r#ref: r.clone(), name: name.into(), reason, already: false };
        let Some(node) = g.node(r) else {
            plan.refused.push(skip(r, tr("is no longer in the flow", "n'est plus dans le flow").into()));
            continue;
        };
        if node.kind != NodeKind::Dataset {
            plan.survey.others += 1;
            continue;
        }
        if node.foreign() {
            plan.refused.push(skip(
                &node.name,
                tr(
                    format!("belongs to project {}: its storage is set from there", node.foreign_project),
                    format!("appartient au projet {} : son stockage se règle depuis là-bas", node.foreign_project),
                ),
            ));
            continue;
        }
        let Some(def) = by_name.get(node.name.as_str()) else {
            plan.refused.push(skip(
                &node.name,
                tr("missing from the project's dataset list: its definition could not be read", "absent de la liste des datasets du projet : sa définition n'a pas pu être lue").into(),
            ));
            continue;
        };
        members.push((r.clone(), node.name.clone(), def));
    }
    plan.survey.datasets = members.len();

    // The survey: each field, in the order the address reads, with the values
    // it takes across the set — most frequent first.
    for &(key, label, wide) in STORAGE_FIELDS {
        let label = super::datasets::storage_label(label);
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut carried = 0;
        for (_, _, def) in &members {
            if let Some(Value::String(v)) = obj_of(def, "params").and_then(|p| p.get(key)) {
                carried += 1;
                *counts.entry(v.as_str()).or_default() += 1;
            }
        }
        if carried == 0 {
            continue;
        }
        let mut values: Vec<ValueCount> = counts.into_iter().map(|(v, n)| ValueCount { value: v.into(), count: n }).collect();
        values.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        plan.survey.fields.push(StorageFieldSummary { key: key.into(), label: label.into(), wide, carried, values });
    }
    let types: BTreeSet<String> =
        members.iter().map(|(_, _, d)| str_of(d, "type").to_string()).filter(|t| !t.is_empty()).collect();
    (plan.survey.connections, plan.survey.instance_connections) = connection_choices(&conn_types, &conn_used, &types, instance);
    if edits.is_empty() {
        return Ok(plan);
    }

    let mut unverified = BTreeSet::new();
    let mut managed = 0;
    for (r, name, def) in &members {
        let empty = Obj::new();
        let params = obj_of(def, "params").unwrap_or(&empty);
        let ty = str_of(def, "type");
        let mut change =
            StorageChange { r#ref: r.clone(), name: name.clone(), managed: bool_of(def, "managed"), ..Default::default() };
        let mut refusal = String::new();
        for e in &edits {
            let (_, label, _) = storage_field(&e.key).unwrap();
            let Some(Value::String(from)) = params.get(&e.key) else {
                change.skipped.push(tr(format!("no « {} » field in its definition", label.to_lowercase()), format!("pas de champ « {} » dans sa définition", label.to_lowercase())));
                continue;
            };
            let mut to = e.value.clone();
            if !e.find.is_empty() {
                if !from.contains(&e.find) {
                    change.skipped.push(tr(format!("« {} » not in {}", e.find, from), format!("« {} » absent de {}", e.find, from)));
                    continue;
                }
                to = from.replace(&e.find, &e.value);
            }
            if &to == from {
                continue;
            }
            if e.key == "connection" {
                match connection_fits(&to, ty, &conn_types, instance) {
                    Fit::Refused(why) => {
                        refusal = why;
                        break;
                    }
                    Fit::Unverified => {
                        unverified.insert(to.clone());
                    }
                    Fit::Confirmed => {}
                }
            }
            change.fields.push(FieldChange { key: e.key.clone(), label: label.into(), from: from.clone(), to });
        }
        let skip = |reason: String, already: bool| StorageSkip { r#ref: r.clone(), name: name.clone(), reason, already };
        if !refusal.is_empty() {
            plan.refused.push(skip(refusal, false));
        } else if !change.fields.is_empty() {
            if change.managed {
                managed += 1;
            }
            plan.changing.push(change);
        } else if !change.skipped.is_empty() {
            plan.unchanged.push(skip(change.skipped.join(" · "), false));
        } else {
            plan.unchanged.push(skip(tr("already so", "déjà ainsi").into(), true));
        }
    }
    for conn in unverified {
        plan.notes.push(tr(
            format!("{conn}: type not checked — no dataset of this project is on it, and the instance did not list it. If it is not a connection of the same type as the datasets going there, the first build will fail."),
            format!("{conn} : type non vérifié — aucun dataset de ce projet n'y est, et l'instance ne l'a pas listée. Si ce n'est pas une connexion du même type que les datasets qui y vont, le premier build échouera."),
        ));
    }
    if managed > 0 {
        let s = plural(managed);
        plan.notes.push(tr(
            format!("{managed} managed dataset{s}: the data already written stays at the old address, the next build will write to the new one."),
            format!("{managed} dataset{s} managé{s} : les données déjà écrites restent à l'ancienne adresse, le prochain build écrira à la nouvelle."),
        ));
    }
    Ok(plan)
}

enum Fit {
    Confirmed,
    Unverified,
    Refused(String),
}

/// Whether a dataset of type `ty` can be put on `conn`. A PostgreSQL definition
/// on a Snowflake connection has the wrong params and no catalog, and DSS only
/// finds out at build time. So the type is checked from what is known, and what
/// is not known is said.
fn connection_fits(
    conn: &str,
    ty: &str,
    conn_types: &HashMap<String, BTreeSet<String>>,
    instance: &BTreeMap<String, Vec<String>>,
) -> Fit {
    let empty = BTreeSet::new();
    let seen = conn_types.get(conn).unwrap_or(&empty);
    if seen.contains(ty) {
        return Fit::Confirmed;
    }
    let listed = instance.get(ty).map(Vec::as_slice).unwrap_or(&[]);
    if listed.iter().any(|n| n == conn) {
        return Fit::Confirmed;
    }
    let what = if ty.is_empty() { tr("of an unknown type", "d'un type inconnu") } else { ty };
    if !seen.is_empty() {
        let others = seen.iter().map(String::as_str).collect::<Vec<_>>().join("/");
        return Fit::Refused(tr(
            format!("{conn} is a {others} connection and this dataset is {what}: changing type is done in DSS"),
            format!("{conn} est une connexion {others} et ce dataset est {what} : changer de type se fait dans DSS"),
        ));
    }
    // The instance was asked for every type in the set, so a connection it
    // listed under another one is known to be of that one.
    for (other, names) in instance {
        if other != ty && names.iter().any(|n| n == conn) {
            return Fit::Refused(tr(
                format!("{conn} is a {other} connection and this dataset is {what}: changing type is done in DSS"),
                format!("{conn} est une connexion {other} et ce dataset est {what} : changer de type se fait dans DSS"),
            ));
        }
    }
    // An instance that listed connections of this type, and not this one, has
    // answered: it is not one of them.
    if !listed.is_empty() {
        return Fit::Refused(tr(format!("the instance knows no {ty} connection named {conn}"), format!("l'instance ne connaît aucune connexion {ty} nommée {conn}")));
    }
    Fit::Unverified
}

/// What the connection field suggests: what the project uses, then what the
/// instance lists for the types in the set.
fn connection_choices(
    conn_types: &HashMap<String, BTreeSet<String>>,
    used: &HashMap<String, usize>,
    types: &BTreeSet<String>,
    instance: &BTreeMap<String, Vec<String>>,
) -> (Vec<ConnectionChoice>, bool) {
    let mut by_name: HashMap<String, ConnectionChoice> = HashMap::new();
    for (name, n) in used {
        let ty = match conn_types.get(name) {
            Some(t) if t.len() == 1 => t.iter().next().unwrap().clone(),
            _ => String::new(),
        };
        by_name.insert(name.clone(), ConnectionChoice { name: name.clone(), r#type: ty, used: *n });
    }
    let mut answered = false;
    for ty in types {
        let Some(names) = instance.get(ty) else { continue };
        answered = true;
        for name in names {
            by_name
                .entry(name.clone())
                .or_insert_with(|| ConnectionChoice { name: name.clone(), r#type: ty.clone(), used: 0 });
        }
    }
    let mut out: Vec<ConnectionChoice> = by_name.into_values().collect();
    out.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.name.cmp(&b.name)));
    (out, answered)
}

/// The set of types among the datasets refs name, which is what the instance's
/// connections are asked about.
pub fn dataset_types(g: &Graph, defs: &[Obj], refs: &[String]) -> Vec<String> {
    let by_name: HashMap<&str, &str> = defs.iter().map(|d| (str_of(d, "name"), str_of(d, "type"))).collect();
    let set: BTreeSet<String> = refs
        .iter()
        .filter_map(|r| g.node(r))
        .filter(|n| n.kind == NodeKind::Dataset && !n.foreign())
        .filter_map(|n| by_name.get(n.name.as_str()).filter(|t| !t.is_empty()).map(|t| t.to_string()))
        .collect();
    set.into_iter().collect()
}

impl Client {
    /// The instance's connections of one type.
    ///
    /// Client-only endpoint, as list_connections_names() reaches it: the one
    /// connection listing that is not an administrator's. A failure — or an
    /// empty answer, since a few connectors spell their connection type
    /// differently — is "the instance did not say", never "there are none".
    pub async fn connection_names(&self, ty: &str) -> Result<Vec<String>> {
        self.get("/connections/get-names", &[("type", ty)]).await
    }

    /// The instance's connections of each type, asked in parallel.
    pub async fn instance_connections(&self, types: &[String]) -> BTreeMap<String, Vec<String>> {
        join_all(types.iter().map(|t| async move { (t.clone(), self.connection_names(t).await) }))
            .await
            .into_iter()
            .filter_map(|(t, r)| r.ok().filter(|n| !n.is_empty()).map(|n| (t, n)))
            .collect()
    }

    /// Writes what a plan named, each dataset on a fresh read of its
    /// definition, together, each saying how it went: DSS has nothing
    /// transactional to offer, and a batch reported as one failure while half
    /// went through would be the wrong answer.
    pub async fn apply_storage(&self, project_key: &str, writes: &[StorageWrite]) -> Vec<StorageResult> {
        join_all(writes.iter().map(|w| async move {
            let error = match self.write_storage(project_key, w).await {
                Ok(()) => String::new(),
                Err(e) => format!("{e:#}"),
            };
            StorageResult { name: w.name.clone(), error }
        }))
        .await
    }

    async fn write_storage(&self, project_key: &str, w: &StorageWrite) -> Result<()> {
        let mut def = self.dataset(project_key, &w.name).await?;
        apply_fields(&mut def, &w.fields)?;
        let path = format!("/projects/{}/datasets/{}", escape(project_key), escape(&w.name));
        self.put::<Value>(&path, &[], &def).await.map(|_| ())
    }
}

/// Replaces the named fields in a definition, after checking each still holds
/// what the plan saw. Every field is checked before any is written, so a
/// refused dataset is left whole rather than half changed.
pub fn apply_fields(def: &mut Obj, fields: &[FieldChange]) -> Result<()> {
    let Some(params) = def.get_mut("params").and_then(Value::as_object_mut) else {
        bail!("{}", tr("definition without storage parameters", "définition sans paramètres de stockage"));
    };
    for f in fields {
        let (_, label, _) = storage_field(&f.key).ok_or_else(|| anyhow!("{} {:?}", tr("unknown field:", "champ inconnu :"), f.key))?;
        let Some(Value::String(cur)) = params.get(&f.key) else {
            bail!("{}", tr(format!("no « {} » field in its definition", label.to_lowercase()), format!("pas de champ « {} » dans sa définition", label.to_lowercase())));
        };
        if *cur != f.from {
            bail!("{} {} {:?}", tr("changed since the plan:", "modifié depuis le plan :"), tr(format!("{} is now", label.to_lowercase()), format!("{} vaut maintenant", label.to_lowercase())), cur);
        }
    }
    for f in fields {
        params.insert(f.key.clone(), Value::String(f.to.clone()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
