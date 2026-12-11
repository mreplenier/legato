//! Deleting objects.
//!
//! The one action in this client that cannot be undone, and the only one whose
//! consequences reach objects nobody named. So it is split in two, and the split
//! is the point: a plan, which reads and writes nothing, and an execution, which
//! is handed exactly what the plan described.
//!
//! - The recipe that writes a deleted dataset has to go too: a recipe with no
//!   output is not one DSS can open.
//! - The recipes that *read* it break, and are not deleted — that is the thing
//!   worth knowing before rather than after.
//! - The data is a separate question from the definition: dropping the table of
//!   a dataset that merely reads someone else's table would destroy data this
//!   project does not own, so the option is withheld there.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use super::coltrace::adjacency;
use super::create::field_value;
use super::datasets::DatasetSettings;
use super::{Client, escape, is_not_found};
use crate::model::NodeKind;

fn is_false(b: &bool) -> bool {
    !*b
}

/// What deleting a set of objects would actually do.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Removal {
    /// What goes, in the order it has to go in.
    #[serde(serialize_with = "super::null_empty")]
    pub objects: Vec<RemovalItem>,
    /// What survives and stops working: recipes that read something being
    /// deleted. Listed, never deleted — the reach of a deletion stops where
    /// someone's work starts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub breaks: Vec<Broken>,
    /// Datasets left with nothing writing them. Not an error: an orphaned
    /// dataset still holds its data.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orphans: Vec<String>,
    /// What owns data that could be dropped with it, which decides whether the
    /// question is worth asking at all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<String>,
}

/// One object about to be deleted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemovalItem {
    #[serde(default)]
    pub r#ref: String,
    #[serde(default)]
    pub name: String,
    /// dataset, recipe
    #[serde(default)]
    pub kind: String,
    /// Whether DSS owns the data, and where it is: "also delete the table"
    /// should name the table.
    #[serde(default, skip_serializing_if = "is_false")]
    pub managed: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// Empty for an object that was asked for; why, for one the plan added.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// A recipe left reading something that will not be there.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Broken {
    pub r#ref: String,
    pub name: String,
    pub reads: Vec<String>,
}

pub fn unique_names(input: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    input.iter().map(|n| n.trim()).filter(|n| !n.is_empty() && seen.insert(n.to_string())).map(String::from).collect()
}

pub fn kind_of(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Dataset => "dataset",
        NodeKind::Recipe => "recipe",
        _ => "",
    }
}

/// The dataset's location, written the way someone would read it out: the
/// container path, then the object.
pub fn address(s: &DatasetSettings) -> String {
    let mut parts: Vec<&str> = ["catalog", "database", "project", "bucket", "container", "schema", "keyspace"]
        .iter()
        .map(|k| field_value(&s.storage, k))
        .filter(|v| !v.is_empty())
        .collect();
    if let Some(v) = ["table", "collection", "index", "topic", "path", "prefix"]
        .iter()
        .map(|k| field_value(&s.storage, k))
        .find(|v| !v.is_empty())
    {
        parts.push(v);
    }
    parts.join(".")
}

impl Client {
    /// The whole of what deleting these objects means. Reads the flow and the
    /// dataset listing, and writes nothing.
    pub async fn plan_removal(&self, project_key: &str, refs: &[String]) -> Result<Removal> {
        let refs = unique_names(refs);
        if refs.is_empty() {
            bail!("{}", tr("no object to delete", "aucun objet à supprimer"));
        }
        let graph = self.flow_graph(project_key).await?;
        let (up, down) = adjacency(&graph);
        let none: Vec<String> = Vec::new();
        let up_of = |id: &str| up.get(id).unwrap_or(&none);
        let down_of = |id: &str| down.get(id).unwrap_or(&none);
        let mut set: HashSet<String> = HashSet::new();
        let mut asked: Vec<String> = Vec::new();
        for r in &refs {
            let node = graph.node(r).ok_or_else(|| anyhow!("{}", tr(format!("{r} is not in this project's flow"), format!("{r} n'est pas dans le flow de ce projet"))))?;
            if node.foreign() {
                bail!("{}", tr(format!("{} belongs to project {}: it is deleted from there", node.name, node.foreign_project), format!("{} appartient au projet {} : il se supprime depuis là-bas", node.name, node.foreign_project)));
            }
            if kind_of(node.kind).is_empty() {
                bail!("{}", tr(format!("this client can only delete datasets and scripts; {} is a {}", node.name, node.kind), format!("ce client ne sait supprimer que des datasets et des scripts ; {} est un {}", node.name, node.kind)));
            }
            set.insert(r.clone());
            asked.push(r.clone());
        }
        // The recipes that would be left writing nothing. Pulled in rather than
        // reported: leaving one behind is leaving something broken and invisible.
        for r in &asked {
            if graph.node(r).unwrap().kind != NodeKind::Dataset {
                continue;
            }
            for writer in up_of(r) {
                let is_recipe = graph.node(writer).is_some_and(|n| n.kind == NodeKind::Recipe);
                if !is_recipe || set.contains(writer) {
                    continue;
                }
                let outs = down_of(writer);
                if !outs.is_empty() && outs.iter().all(|o| set.contains(o)) {
                    set.insert(writer.clone());
                }
            }
        }

        let mut out = Removal::default();
        let settings = self.datasets_by_name(project_key).await;
        // Recipes first, then datasets: an interrupted deletion should leave the
        // flow in the better of the two states.
        for pass in [NodeKind::Recipe, NodeKind::Dataset] {
            for node in graph.nodes.iter().filter(|n| set.contains(&n.id) && n.kind == pass) {
                let mut item = RemovalItem {
                    r#ref: node.id.clone(),
                    name: node.name.clone(),
                    kind: kind_of(node.kind).into(),
                    ..Default::default()
                };
                if !asked.contains(&node.id) {
                    item.why = tr("without it, nothing would write what is deleted any more", "sans lui, plus rien n'écrirait ce qui est supprimé").into();
                }
                if let Some(s) = settings.get(&node.name).filter(|_| node.kind == NodeKind::Dataset) {
                    item.managed = s.managed;
                    item.address = address(s);
                    if s.managed && !item.address.is_empty() {
                        out.data.push(item.address.clone());
                    }
                }
                out.objects.push(item);
            }
        }
        // What survives, and stops working — in graph order, both ways, so the
        // list reads the same twice.
        let mut broken: HashMap<&str, Broken> = HashMap::new();
        for gone in graph.nodes.iter().filter(|n| set.contains(&n.id) && n.kind == NodeKind::Dataset) {
            for reader in down_of(&gone.id) {
                if set.contains(reader) {
                    continue;
                }
                let Some(rn) = graph.node(reader) else { continue };
                broken
                    .entry(reader.as_str())
                    .or_insert_with(|| Broken { r#ref: reader.clone(), name: rn.name.clone(), reads: Vec::new() })
                    .reads
                    .push(gone.name.clone());
            }
        }
        for node in &graph.nodes {
            if let Some(b) = broken.remove(node.id.as_str()) {
                out.breaks.push(b);
            }
        }
        // And what is left with nothing writing it.
        for node in graph.nodes.iter().filter(|n| !set.contains(&n.id) && n.kind == NodeKind::Dataset) {
            let writers = up_of(&node.id);
            if !writers.is_empty() && writers.iter().all(|w| set.contains(w)) {
                out.orphans.push(node.name.clone());
            }
        }
        Ok(out)
    }

    /// Deletes what a plan described, and returns what it got through before
    /// any failure. `drop_data` only ever reaches a managed dataset: the check
    /// is here rather than in the panel because the panel is not the only way in.
    pub async fn remove(&self, project_key: &str, items: &[RemovalItem], drop_data: bool) -> (Vec<String>, Result<()>) {
        let mut done = Vec::with_capacity(items.len());
        for item in items {
            let res = match item.kind.as_str() {
                "recipe" => self.delete_recipe(project_key, &item.name).await,
                "dataset" => self.delete_dataset(project_key, &item.name, drop_data && item.managed).await,
                _ => Err(anyhow!("{}", tr(format!("{}: this client can only delete datasets and scripts", item.name), format!("{} : ce client ne sait supprimer que des datasets et des scripts", item.name)))),
            };
            match res {
                // Not found is the state that was being asked for.
                Err(e) if !is_not_found(&e) => {
                    return (done, Err(e.context(format!("suppression de {}", item.name))));
                }
                _ => done.push(item.name.clone()),
            }
        }
        (done, Ok(()))
    }

    /// Removes a dataset's definition, and optionally its data.
    pub async fn delete_dataset(&self, project_key: &str, name: &str, drop_data: bool) -> Result<()> {
        let q: &[(&str, &str)] = if drop_data { &[("dropData", "true")] } else { &[] };
        self.del(&format!("/projects/{}/datasets/{}", escape(project_key), escape(name)), q).await
    }

    /// Removes a recipe. Its outputs are left alone: deleting them is a separate
    /// decision, made explicit rather than implied.
    pub async fn delete_recipe(&self, project_key: &str, name: &str) -> Result<()> {
        self.del(&format!("/projects/{}/recipes/{}", escape(project_key), escape(name)), &[]).await
    }
}

#[cfg(test)]
mod tests;
