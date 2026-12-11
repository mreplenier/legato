//! Creating objects.
//!
//! Creation follows the rule of every other write here: **what is sent is what a
//! read returned.** A new dataset is built from the definition of a dataset that
//! already sits on the target connection, with its identity, its history and
//! its data replaced — never from a literal. The project being written into is
//! its own documentation of what a working dataset looks like there, and it is
//! right by construction on connectors this client has never heard of.
//!
//! The literal template is the fallback for the one case with no sibling to
//! copy anywhere on the instance.

use crate::i18n::tr;
use anyhow::{Result, anyhow, bail};
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::datasets::{DatasetField, DatasetSettings, STORAGE_FIELDS, read_dataset_settings};
use super::draft::source_home;
use super::projects::RecipeAndPayload;
use super::{Client, Obj, escape, is_not_found, obj_entry, obj_of, str_of};

/// A dataset about to exist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NewDataset {
    #[serde(default)]
    pub name: String,
    /// The connector — Snowflake, PostgreSQL, S3. Empty means whatever the
    /// connection this lands on already uses.
    #[serde(rename = "type", default)]
    pub r#type: String,
    /// The address, in the shape the settings panel reads and writes.
    #[serde(default, deserialize_with = "super::nullable")]
    pub storage: Vec<DatasetField>,
    /// DSS owns the data: true for something a recipe writes, false for a table
    /// someone else fills.
    #[serde(default)]
    pub managed: bool,
}

/// A recipe about to exist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NewRecipe {
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub r#type: String,
    #[serde(default, deserialize_with = "super::nullable")]
    pub inputs: Vec<String>,
    #[serde(default, deserialize_with = "super::nullable")]
    pub outputs: Vec<String>,
    #[serde(default)]
    pub payload: String,
}

/// The ordinary way a flow grows: some inputs, an output, and the code between
/// them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewDerivation {
    #[serde(default, deserialize_with = "super::nullable")]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub output: NewDataset,
    #[serde(default)]
    pub recipe_name: String,
    #[serde(default)]
    pub recipe_type: String,
    #[serde(default)]
    pub payload: String,
    /// The output already exists and is to be written by this recipe rather
    /// than created: filling a table declared first, or replacing the recipe
    /// that used to write one.
    #[serde(default)]
    pub reuse_output: bool,
}

/// Object names DSS accepts: the subset every version agrees on.
pub fn valid_name(name: &str) -> Result<()> {
    if name.len() > 255 {
        bail!("{}", tr("name too long", "nom trop long"));
    }
    if let Some(c) = name.chars().find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))) {
        bail!(
                "{}",
                tr(
                    format!("character not allowed in an object name: {:?} — letters, digits, _ - and . only", c.to_string()),
                    format!("caractère interdit dans un nom d'objet : {:?} — lettres, chiffres, _ - et . seulement", c.to_string())
                )
            );
    }
    Ok(())
}

/// The value of one address field, trimmed.
pub fn field_value<'a>(fields: &'a [DatasetField], key: &str) -> &'a str {
    fields.iter().find(|f| f.key == key).map(|f| f.value.trim()).unwrap_or("")
}

fn known(key: &str) -> bool {
    STORAGE_FIELDS.iter().any(|(k, _, _)| *k == key)
}

/// How many other projects are read for a definition to copy: one listing each,
/// run together. Enough to meet the connections a team uses; not a sweep of an
/// instance of five hundred projects for one dataset.
const ELSEWHERE_LIMIT: usize = 30;

/// A dataset definition read in another project.
pub(crate) struct ElsewhereDef {
    pub project: String,
    pub def: Obj,
}

impl Client {
    /// Creates one dataset and returns its settings as DSS stored them.
    pub async fn create_dataset(&self, project_key: &str, input: &NewDataset) -> Result<DatasetSettings> {
        let name = input.name.trim();
        if name.is_empty() {
            bail!("{}", tr("empty dataset name", "nom de dataset vide"));
        }
        valid_name(name)?;
        let def = self.new_dataset_def(project_key, name, input).await?;
        let path = format!("/projects/{}/datasets/", escape(project_key));
        self.post::<Value>(&path, &[], Some(&def)).await?;
        self.dataset_settings(project_key, name).await
    }

    async fn new_dataset_def(&self, project_key: &str, name: &str, input: &NewDataset) -> Result<Obj> {
        let connection = field_value(&input.storage, "connection");
        let mut def = match self.template_for(project_key, connection, &input.r#type).await {
            Some(d) => d,
            // Nothing on this connection in the project — its first dataset, or
            // the first on a new connection: the copy is looked for in the
            // instance's other projects before falling back on a literal.
            None => match self.template_elsewhere(project_key, connection).await {
                Some(d) => d,
                None => literal_template(input, connection)?,
            },
        };
        def.insert("name".into(), json!(name));
        def.insert("projectKey".into(), json!(project_key));
        def.insert("managed".into(), json!(input.managed));
        if !input.r#type.is_empty() {
            def.insert("type".into(), json!(input.r#type));
        }
        // The address is written whole here, unlike a save: on a copy an absent
        // key means the sibling left it empty, and the address someone just typed
        // has to land all the same.
        let params = obj_entry(&mut def, "params");
        for f in input.storage.iter().filter(|f| known(&f.key)) {
            params.insert(f.key.clone(), json!(f.value));
        }
        Ok(def)
    }

    /// A dataset to copy: one on the same connection first, then one of the same
    /// connector type. Same connection is what is wanted — format options and
    /// flags are properties of the connection far more than of the connector.
    /// A listing that cannot be read costs the copy, not the creation.
    async fn template_for(&self, project_key: &str, connection: &str, ty: &str) -> Option<Obj> {
        let datasets = self.list_datasets(project_key).await.ok()?;
        let mut same_type = None;
        for def in &datasets {
            let Some(params) = obj_of(def, "params") else { continue };
            if !connection.is_empty() && str_of(params, "connection") == connection {
                return Some(clean_template(def));
            }
            if same_type.is_none() && !ty.is_empty() && str_of(def, "type") == ty {
                same_type = Some(def);
            }
        }
        same_type.map(clean_template)
    }

    /// The dataset listings of other projects of the instance. A project that
    /// cannot be read is skipped: this is a search for an example.
    pub(crate) async fn datasets_elsewhere(&self, project_key: &str) -> Vec<ElsewhereDef> {
        let Ok(projects) = self.list_projects().await else { return Vec::new() };
        let keys: Vec<String> =
            projects.into_iter().map(|p| p.key).filter(|k| k != project_key).take(ELSEWHERE_LIMIT).collect();
        let reads = keys.iter().map(|k| async move { (k.clone(), self.list_datasets(k).await) });
        join_all(reads)
            .await
            .into_iter()
            .filter_map(|(k, r)| r.ok().map(|defs| (k, defs)))
            .flat_map(|(k, defs)| defs.into_iter().map(move |def| ElsewhereDef { project: k.clone(), def }))
            .collect()
    }

    /// `template_for` across the instance: a dataset on the connection, in any
    /// other project.
    async fn template_elsewhere(&self, project_key: &str, connection: &str) -> Option<Obj> {
        if connection.is_empty() {
            return None;
        }
        self.datasets_elsewhere(project_key)
            .await
            .iter()
            .find(|e| obj_of(&e.def, "params").is_some_and(|p| str_of(p, "connection") == connection))
            .map(|e| clean_template(&e.def))
    }

    /// Creates a recipe and writes its code.
    ///
    /// Two calls, because DSS wants them separate: the creation endpoint takes
    /// the wiring, and the payload goes through the ordinary save afterwards —
    /// built on a read of the recipe just created, since DSS fills a new
    /// recipe's settings with defaults this client has never heard of.
    ///
    /// Client-only endpoint: what the Python client's DSSRecipeCreator posts to.
    pub async fn create_recipe(&self, project_key: &str, input: &NewRecipe) -> Result<String> {
        let mut name = input.name.trim().to_string();
        if name.is_empty() {
            bail!("{}", tr("empty script name", "nom de script vide"));
        }
        valid_name(&name)?;
        if input.r#type.is_empty() {
            bail!("type de script vide");
        }
        if input.inputs.is_empty() || input.outputs.is_empty() {
            bail!("{}", tr("a script needs at least one input and one output", "un script a besoin d'au moins une entrée et une sortie"));
        }
        let body = json!({
            "recipePrototype": {
                "projectKey": project_key,
                "name": name,
                "type": input.r#type,
                "inputs": role_items(&input.inputs, "deps"),
                "outputs": role_items(&input.outputs, ""),
            },
            // Empty on purpose: this client creates the outputs itself, one
            // endpoint at a time, so a failure names which half failed.
            "creationSettings": {},
        });
        let path = format!("/projects/{}/recipes/", escape(project_key));
        let out: Value = self.post(&path, &[], Some(&body)).await?;
        if let Some(n) = out.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
            name = n.to_string();
        }
        if input.payload.is_empty() {
            return Ok(name);
        }
        let mut rp: RecipeAndPayload = self
            .recipe(project_key, &name)
            .await
            .map_err(|e| anyhow!("{}", tr(format!("script {name} created, but reading it back failed: {e:#}"), format!("script {name} créé, mais sa relecture a échoué: {e:#}"))))?;
        rp.payload = input.payload.clone();
        self.save_recipe(project_key, &name, &rp)
            .await
            .map_err(|e| anyhow!("{}", tr(format!("script {name} created, but its code was not written: {e:#}"), format!("script {name} créé, mais son code n'a pas été écrit: {e:#}"))))?;
        Ok(name)
    }

    /// Adds a step to a flow: the dataset it writes, then the recipe that writes
    /// it. In that order: a recipe pointing at an output that does not exist is
    /// refused by DSS, while a dataset nothing writes is merely empty.
    ///
    /// With `reuse_output` the first half is a read instead of a write, and
    /// nothing about the dataset is touched — not even its address.
    pub async fn create_derivation(&self, project_key: &str, input: &NewDerivation) -> (String, String, Result<()>) {
        if input.inputs.is_empty() {
            return (String::new(), String::new(), Err(anyhow!("{}", tr("no input: a script is created from what it reads", "aucune entrée : un script se crée à partir de ce qu'il lit"))));
        }
        let settings = if input.reuse_output {
            match self.dataset_settings(project_key, input.output.name.trim()).await {
                Ok(s) => s,
                Err(e) if is_not_found(&e) => {
                    let name = &input.output.name;
            let msg = tr(format!("{name} does not exist: untick the existing output to create it"), format!("{name} n'existe pas : décochez la sortie existante pour la créer"));
                    return (String::new(), String::new(), Err(anyhow!(msg)));
                }
                Err(e) => return (String::new(), String::new(), Err(e)),
            }
        } else {
            let mut out = input.output.clone();
            out.managed = true;
            match self.create_dataset(project_key, &out).await {
                Ok(s) => s,
                Err(e) => return (String::new(), String::new(), Err(e)),
            }
        };
        let name = if input.recipe_name.is_empty() { format!("compute_{}", settings.name) } else { input.recipe_name.clone() };
        let recipe = NewRecipe {
            name,
            r#type: input.recipe_type.clone(),
            inputs: input.inputs.clone(),
            outputs: vec![settings.name.clone()],
            payload: input.payload.clone(),
        };
        match self.create_recipe(project_key, &recipe).await {
            Ok(r) => (settings.name, r, Ok(())),
            Err(e) => (settings.name, String::new(), Err(e)),
        }
    }

    /// Whether a name is already a dataset of this project, which decides
    /// between creating the output and writing into it.
    pub async fn output_exists(&self, project_key: &str, name: &str) -> Result<bool> {
        match self.dataset(project_key, name.trim()).await {
            Ok(_) => Ok(true),
            Err(e) if is_not_found(&e) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

/// Strips from a copied definition everything that belonged to the dataset it
/// was copied from rather than to the connection it sits on: what identifies
/// the original, and what describes its *data* — a schema copied from a
/// neighbour is a lie the first build would have to argue with.
pub fn clean_template(def: &Obj) -> Obj {
    let mut out = def.clone();
    for key in [
        "name", "shortDesc", "description", "longDesc", "tags", "checklists", "versionTag", "creationTag", "metrics",
        "metricsChecks", "customFields", "lastBuiltOn", "objectImgHash",
    ] {
        out.remove(key);
    }
    // Emptied rather than deleted: DSS reads both, and a definition arriving
    // without them has to be repaired at the other end.
    out.insert("schema".into(), json!({"columns": [], "userModified": false}));
    out.insert("partitioning".into(), json!({"dimensions": []}));
    out
}

/// The last resort, for the first dataset an instance puts on a connection. It
/// only writes the two shapes this client can talk about — a table on a SQL
/// connection, and a file tree — and refuses anything else rather than posting
/// a definition it made up.
fn literal_template(input: &NewDataset, connection: &str) -> Result<Obj> {
    if connection.is_empty() {
        bail!("{}", tr("no connection given, and nothing to copy in this project", "aucune connexion indiquée, et rien à copier dans ce projet"));
    }
    if input.r#type.is_empty() {
        bail!(
            "{}",
            tr(
                format!("unknown connection type for {connection}: create a first one in DSS, the next ones will follow it"),
                format!("type de connexion inconnu pour {connection} : créez-en un premier dans DSS, les suivants s'en inspireront")
            )
        );
    }
    let v = if !field_value(&input.storage, "table").is_empty() {
        json!({"type": input.r#type, "params": {"mode": "table"}, "formatType": null,
               "schema": {"columns": [], "userModified": false}})
    } else if !field_value(&input.storage, "path").is_empty() || !field_value(&input.storage, "prefix").is_empty() {
        json!({"type": input.r#type, "params": {}, "formatType": "csv",
               "formatParams": {"style": "excel", "parseHeaderRow": true, "separator": "\t"},
               "schema": {"columns": [], "userModified": false}})
    } else {
        bail!("{}", tr("incomplete address: give at least a table or a path", "adresse incomplète : indiquez au moins une table ou un chemin"));
    };
    Ok(v.as_object().cloned().unwrap())
}

/// The inputs/outputs block of a recipe prototype, grouped by role — "main" is
/// the one every recipe type has — with partition dependencies on inputs.
fn role_items(refs: &[String], deps: &str) -> Value {
    let items: Vec<Value> = refs
        .iter()
        .map(|r| {
            let mut item = json!({"ref": r});
            if !deps.is_empty() {
                item[deps] = json!([]);
            }
            item
        })
        .collect();
    json!({"main": {"items": items}})
}

/// The connections the instance's other projects read from, filtered to one.
pub(crate) fn filter_connection(defs: Vec<ElsewhereDef>, connection: &str) -> Vec<ElsewhereDef> {
    defs.into_iter().filter(|e| obj_of(&e.def, "params").is_some_and(|p| str_of(p, "connection") == connection)).collect()
}

/// The address a project's first dataset is modelled on: a source on the
/// connection the instance's other projects read from most, the project it is
/// in, and the connections seen, most used first.
pub(crate) fn home_elsewhere(defs: &[ElsewhereDef]) -> (Option<DatasetSettings>, String, Vec<String>) {
    let mut known = std::collections::HashMap::new();
    let mut from = std::collections::HashMap::new();
    let mut order = Vec::new();
    let mut count: std::collections::HashMap<String, usize> = Default::default();
    for e in defs {
        let name = str_of(&e.def, "name");
        if name.is_empty() {
            continue;
        }
        let key = format!("{}.{}", e.project, name);
        let s = read_dataset_settings(name, &e.def);
        let conn = field_value(&s.storage, "connection");
        if !conn.is_empty() {
            *count.entry(conn.to_string()).or_default() += 1;
        }
        known.insert(key.clone(), s);
        from.insert(key.clone(), e.project.clone());
        order.push(key);
    }
    let mut conns: Vec<String> = count.keys().cloned().collect();
    conns.sort_by(|a, b| count[b].cmp(&count[a]).then_with(|| a.cmp(b)));
    match source_home(&known, &order) {
        None => (None, String::new(), conns),
        Some(key) => (known.get(&key).cloned(), from.get(&key).cloned().unwrap_or_default(), conns),
    }
}

#[cfg(test)]
mod tests;
