//! A dataset's settings.
//!
//! Changing what an object *is* — which connection it lives on, which table it
//! writes, what it is called — is the part of DSS people leave the flow view
//! for. It is here, against the documented dataset endpoints, with one rule:
//! everything written back is what a read returned, with only the fields
//! someone typed replaced. A dataset definition carries partitioning, format
//! parameters, custom flags and whatever the instance's version adds; a save
//! built from the six fields this client shows would quietly delete the rest.

use crate::i18n::tr;
use std::collections::HashMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::projects::strings_of;
use super::tablesql::reads_table;
use super::{Client, Obj, arr_of, bool_of, escape, first_string, nullable, obj_entry, obj_of, str_of};
use crate::model::Detail;

fn is_false(b: &bool) -> bool {
    !*b
}

/// The part of a dataset definition this client shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetSettings {
    #[serde(default)]
    pub name: String,
    /// The connection's kind: PostgreSQL, S3, Filesystem…
    #[serde(rename = "type", default)]
    pub r#type: String,
    /// The address, read from the dataset rather than listed here: what locates
    /// a table is not the same from one connection to the next, so the fields
    /// shown are the fields the definition actually carries.
    #[serde(default, deserialize_with = "nullable", serialize_with = "super::null_empty")]
    pub storage: Vec<DatasetField>,
    #[serde(default)]
    pub short_desc: String,
    #[serde(default, deserialize_with = "nullable", serialize_with = "super::null_empty")]
    pub tags: Vec<String>,
    /// DSS owns the data as well as the definition. Not editable, and said out
    /// loud: re-pointing a managed dataset is a different act.
    #[serde(default)]
    pub managed: bool,
    /// The declared schema, shown read-only.
    #[serde(default, deserialize_with = "nullable", serialize_with = "super::null_empty")]
    pub columns: Vec<DatasetColumn>,
    /// The dataset is a table this client can query itself, so its schema can
    /// be read from the database.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reads_table: bool,
}

/// One part of a dataset's address, ready to be put on screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DatasetField {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: String,
    /// A field of its own on a row: a table name or a path is long and worth
    /// reading whole; a schema or a catalog is a word.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wide: bool,
}

/// The params that say *where* a dataset is, widest container first. A list
/// rather than everything the params carry: modes, quoting and flags are
/// settings, not an address.
pub const STORAGE_FIELDS: &[(&str, &str, bool)] = &[
    // Each label is French: `storage_label` gives it in the interface language.
    // The connection comes first and takes a row of its own: every other field
    // is relative to it.
    ("connection", "Connexion", true),
    ("catalog", "Base (catalog)", false),
    ("database", "Base", false),
    ("project", "Projet", false),
    ("bucket", "Bucket", false),
    ("container", "Conteneur", false),
    ("schema", "Schéma", false),
    ("keyspace", "Keyspace", false),
    ("table", "Table", true),
    ("collection", "Collection", true),
    ("index", "Index", true),
    ("topic", "Topic", true),
    ("path", "Chemin", true),
    ("prefix", "Préfixe", true),
];

/// A `STORAGE_FIELDS` label in the interface language.
pub fn storage_label(fr: &'static str) -> &'static str {
    let en = match fr {
        "Connexion" => "Connection",
        "Base (catalog)" => "Database (catalog)",
        "Base" => "Database",
        "Projet" => "Project",
        "Conteneur" => "Container",
        "Schéma" => "Schema",
        "Chemin" => "Path",
        "Préfixe" => "Prefix",
        same => same,
    };
    tr(en, fr)
}

/// One declared column.

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DatasetColumn {
    pub name: String,
    #[serde(rename = "type", default)]
    pub r#type: String,
}

impl Client {
    pub async fn dataset_settings(&self, project_key: &str, name: &str) -> Result<DatasetSettings> {
        Ok(read_dataset_settings(name, &self.dataset(project_key, name).await?))
    }

    /// Writes the editable fields back into the dataset's own definition.
    ///
    /// The definition is re-read here rather than taken from the caller: a save
    /// built on what the panel was opened with would revert whatever else has
    /// changed on the dataset since.
    pub async fn save_dataset_settings(&self, project_key: &str, name: &str, input: &DatasetSettings) -> Result<()> {
        let mut def = self.dataset(project_key, name).await?;
        def.insert("shortDesc".into(), Value::String(input.short_desc.clone()));
        def.insert("tags".into(), Value::from(input.tags.clone()));
        let params = obj_entry(&mut def, "params");
        // Only the fields the dataset already had, and only the ones this client
        // shows: the body of a request is not a source of field names.
        for f in &input.storage {
            if known(&f.key) && params.contains_key(&f.key) {
                params.insert(f.key.clone(), Value::String(f.value.clone()));
            }
        }
        let path = format!("/projects/{}/datasets/{}", escape(project_key), escape(name));
        self.put::<Value>(&path, &[], &def).await.map(|_| ())
    }

    /// Changes a dataset's name, and with it every reference to it: DSS rewrites
    /// the recipes that read and write it so the flow still holds together.
    ///
    /// Client-only endpoint, as DSSDataset.rename() reaches it: on the project,
    /// both names in the body. A path under /datasets/{name}/ looks as plausible
    /// and is answered 404 (dataikuapi 15.0.2).
    pub async fn rename_dataset(&self, project_key: &str, name: &str, new_name: &str) -> Result<()> {
        let new_name = new_name.trim();
        if new_name.is_empty() || new_name == name {
            bail!("{}", tr("new name empty or unchanged", "nouveau nom vide ou identique"));
        }
        let body = serde_json::json!({"oldName": name, "newName": new_name});
        let path = format!("/projects/{}/actions/renameDataset", escape(project_key));
        self.post::<Value>(&path, &[], Some(&body)).await.map(|_| ())
    }

    /// The connections the project's own datasets sit on, most used first.
    ///
    /// Not the instance's list: that endpoint is an administrator's. What a
    /// project already reads from is both available to everyone and a better
    /// suggestion.
    pub async fn project_connections(&self, project_key: &str) -> Result<Vec<String>> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        for def in self.list_datasets(project_key).await? {
            let c = obj_of(&def, "params").map(|p| str_of(p, "connection")).unwrap_or("");
            if !c.is_empty() {
                *seen.entry(c.to_string()).or_default() += 1;
            }
        }
        let mut out: Vec<String> = seen.keys().cloned().collect();
        out.sort_by(|a, b| seen[b].cmp(&seen[a]).then_with(|| a.cmp(b)));
        Ok(out)
    }
}

pub fn read_dataset_settings(name: &str, def: &Obj) -> DatasetSettings {
    let mut s = DatasetSettings {
        name: str_of(def, "name").to_string(),
        r#type: str_of(def, "type").to_string(),
        short_desc: first_string(def, &["shortDesc", "description"]).to_string(),
        managed: bool_of(def, "managed"),
        reads_table: reads_table(def),
        tags: strings_of(def.get("tags")),
        ..Default::default()
    };
    if s.name.is_empty() {
        s.name = name.to_string();
    }
    if let Some(params) = obj_of(def, "params") {
        for &(key, label, wide) in STORAGE_FIELDS {
            let label = storage_label(label);
            // Present but not a string — a nested object under the same name on
            // some connector — is not an address this panel can edit.
            if let Some(Value::String(text)) = params.get(key) {
                s.storage.push(DatasetField { key: key.into(), label: label.into(), value: text.clone(), wide });
            }
        }
    }
    if let Some(schema) = obj_of(def, "schema") {
        for col in arr_of(schema, "columns").iter().filter_map(Value::as_object) {
            let n = str_of(col, "name");
            if !n.is_empty() {
                s.columns.push(DatasetColumn { name: n.into(), r#type: str_of(col, "type").into() });
            }
        }
    }
    s
}

fn known(key: &str) -> bool {
    STORAGE_FIELDS.iter().any(|(k, _, _)| *k == key)
}

impl DatasetSettings {
    /// The dataset's inspector lines, in summary: the connection, where the data
    /// is on it, and what the dataset is for. Nothing is invented: each line
    /// comes from a field the instance returned.
    pub fn details(&self) -> Vec<Detail> {
        let mut out = Vec::new();
        let mut conn = None;
        let mut parts = Vec::new();
        for f in &self.storage {
            if f.value.is_empty() {
                continue;
            }
            if f.key == "connection" && conn.is_none() {
                conn = Some(f);
                continue;
            }
            parts.push(f);
        }
        if let Some(c) = conn {
            out.push(Detail::new(&c.label, &c.value));
        }
        // The parts of the address glued into one line, widest to narrowest: the
        // form one pastes into a SQL client or a ticket. A dot for a table, a
        // slash for a path, because `bucket.raw/x/` means nothing.
        if let Some(last) = parts.last() {
            let dotted = matches!(last.key.as_str(), "table" | "collection" | "index" | "topic");
            // The narrowest part's label when it alone names what is addressed;
            // glued with slashes, a bucket and a prefix are neither any more.
            let label = if parts.len() == 1 || dotted { last.label.as_str() } else { "Emplacement" };
            let sep = if dotted { "." } else { "/" };
            let values: Vec<&str> = parts.iter().map(|p| p.value.as_str()).collect();
            out.push(Detail::new(label, values.join(sep)));
        }
        if !self.short_desc.is_empty() {
            out.push(Detail::prose("Description", &self.short_desc));
        }
        out
    }
}

#[cfg(test)]
mod tests;
