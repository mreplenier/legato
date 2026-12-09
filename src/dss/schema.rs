//! Schemas: what a recipe's outputs should declare, what a table says it holds,
//! and what one dataset declares on two instances.
//!
//! A SQL recipe writes whatever columns its SELECT returns, and DSS does not
//! work that out until asked. Its own interface asks on every save; a client
//! that saves without asking leaves a recipe writing columns its output does not
//! declare. The schema-update endpoints are client-only (the Python client's
//! compute_schema_updates() and apply()), so their payload is handed back
//! rather than modelled field by field.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::create::field_value;
use super::data::recipe_outputs;
use super::datasets::{DatasetColumn, DatasetSettings};
use super::delete::address;
use super::tablesql::{plan_table, schema_of};
use super::variables::VarSources;
use super::{Client, Column, Obj, arr_of, bool_of, escape, first_string, obj_entry, obj_of, str_of};

fn is_false(b: &bool) -> bool {
    !*b
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

/// One output whose schema no longer matches what the recipe writes, and what
/// would change. Added, removed and changed are worked out here: a person
/// deciding whether to accept an update needs the columns, not a message.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SchemaUpdate {
    pub object: String,
    /// DATASET, MANAGED_FOLDER…
    #[serde(rename = "type")]
    pub r#type: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// What DSS said the output should become, passed back untouched when the
    /// update is applied. Never built here.
    #[serde(skip)]
    pub(crate) schema: Option<Obj>,
}

impl SchemaUpdate {
    /// An update that would change nothing: DSS sometimes lists a computable
    /// whose schema already matches, and offering it would ask to approve a
    /// no-op.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

impl Client {
    /// Whether a recipe's outputs still declare what the recipe writes.
    pub async fn output_schema_updates(&self, project_key: &str, recipe: &str) -> Result<Vec<SchemaUpdate>> {
        let path = format!("/projects/{}/recipes/{}/schema-update", escape(project_key), escape(recipe));
        let raw: Obj = self.get(&path, &[]).await?;
        let mut out = Vec::new();
        for entry in arr_of(&raw, "computables").iter().filter_map(Value::as_object) {
            let mut u = SchemaUpdate {
                object: first_string(entry, &["datasetName", "computableId", "id", "name"]).into(),
                r#type: first_string(entry, &["type", "computableType"]).to_uppercase(),
                ..Default::default()
            };
            if u.object.is_empty() {
                continue;
            }
            if u.r#type.is_empty() {
                u.r#type = "DATASET".into();
            }
            // Nothing to apply, so nothing to offer.
            let Some(next) = obj_of(entry, "newSchema").cloned() else { continue };
            // What the output declares today, read from the object: the answer
            // only carries what it would become.
            let mut current = None;
            if u.r#type == "DATASET" {
                if let Ok(def) = self.dataset(project_key, &u.object).await {
                    current = obj_of(&def, "schema").cloned();
                }
            }
            (u.added, u.removed, u.changed) = diff_columns(current.as_ref(), Some(&next));
            u.schema = Some(next);
            if !u.is_empty() {
                out.push(u);
            }
        }
        Ok(out)
    }

    /// Accepts one update, which is what the dialog's yes does.
    /// `drop_and_recreate` is DSS's word: a managed table whose columns change
    /// cannot be altered in place everywhere, so it is dropped and rebuilt empty
    /// — which destroys its data, hence a parameter the caller has said aloud.
    pub async fn apply_output_schema(&self, project_key: &str, recipe: &str, u: &SchemaUpdate, drop_and_recreate: bool) -> Result<()> {
        let schema = u.schema.as_ref().ok_or_else(|| anyhow!("{}", tr(format!("schema missing for {}: the analysis must be run again", u.object), format!("schéma manquant pour {}: l'analyse doit être refaite", u.object))))?;
        let body = json!({
            "computableType": u.r#type,
            "computableId": u.object,
            "newSchema": schema,
            "dropAndRecreate": drop_and_recreate,
            "synchronizeMetastore": true,
        });
        let path = format!("/projects/{}/recipes/{}/actions/updateOutputSchema", escape(project_key), escape(recipe));
        self.post::<Value>(&path, &[], Some(&body)).await.map(|_| ())
    }
}

/// What changes between two schemas, by name and by type, each list sorted.
pub fn diff_columns(current: Option<&Obj>, next: Option<&Obj>) -> (Vec<String>, Vec<String>, Vec<String>) {
    let was = column_types(current);
    let will = column_types(next);
    let mut added = Vec::new();
    let mut changed = Vec::new();
    for (name, ty) in &will {
        match was.get(name) {
            None => added.push(name.clone()),
            Some(old) if !old.eq_ignore_ascii_case(ty) => changed.push(format!("{name} ({old} → {ty})")),
            _ => {}
        }
    }
    let mut removed: Vec<String> = was.keys().filter(|n| !will.contains_key(*n)).cloned().collect();
    added.sort();
    removed.sort();
    changed.sort();
    (added, removed, changed)
}

fn column_types(schema: Option<&Obj>) -> BTreeMap<String, String> {
    let Some(schema) = schema else { return BTreeMap::new() };
    arr_of(schema, "columns")
        .iter()
        .filter_map(Value::as_object)
        .filter(|c| !str_of(c, "name").is_empty())
        .map(|c| (str_of(c, "name").to_string(), str_of(c, "type").to_string()))
        .collect()
}

// ---- reading a schema from the table ---------------------------------------
//
// A table imported into a project has no recipe upstream, and the recipe is
// what gives a dataset its schema. Pointed at a table that already exists, the
// dataset is born with no columns, and everything downstream that reads
// declared columns finds nothing. The table is the only place that knows them.

/// What reading a dataset's schema again from its table would change: "+" a
/// column the table has gained, "-" one it no longer has.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SchemaRefresh {
    pub table: String,
    pub columns: Vec<ColumnDiff>,
    pub identical: bool,
    pub summary: String,
    /// Stands for both schemas as compared. The replace sends it back and is
    /// refused if either has changed since, so that what is written is what was
    /// on screen and not what the table says a minute later.
    pub token: String,
}

/// A replace whose comparison is no longer true.
pub fn schema_moved() -> &'static str {
    tr("the schema or the table changed since they were read: read again before replacing", "le schéma ou la table ont changé depuis la lecture : relire avant de remplacer")
}

fn refuse_untyped(cols: &[Column]) -> Result<()> {
    let untyped: Vec<&str> = cols.iter().filter(|c| c.r#type.is_empty()).map(|c| c.name.as_str()).collect();
    if !untyped.is_empty() {
        let untyped = untyped.join(", ");
        bail!("{}", tr(format!("the database did not give the type of {untyped}: the schema is not written"), format!("la base n'a pas donné le type de {untyped} : le schéma n'est pas écrit")));
    }
    Ok(())
}

impl Client {
    /// Reads the columns of a dataset's table and declares them as its schema.
    /// A dataset that already declares columns is refused — replacing a schema
    /// someone computed is a decision, not an inference — and so is a column
    /// whose type the database did not give: one invented here would be believed.
    pub async fn infer_schema(&self, project_key: &str, name: &str, src: &VarSources) -> Result<Vec<Column>> {
        let mut def = self.dataset(project_key, name).await?;
        if !schema_of(&def).is_empty() {
            bail!("{}", tr(format!("{name} already declares a schema: it is not replaced by the table's"), format!("{name} déclare déjà un schéma : il n'est pas remplacé par celui de la table")));
        }
        let mut plan = plan_table(&def, src).map_err(|why| anyhow!(why))?;
        let cols = self.table_columns(project_key, &mut plan).await?;
        refuse_untyped(&cols)?;
        let declared: Vec<Value> = cols.iter().map(|c| json!({"name": c.name, "type": c.r#type})).collect();
        let schema = obj_entry(&mut def, "schema");
        schema.entry("userModified").or_insert(json!(false));
        schema.insert("columns".into(), Value::Array(declared));
        let path = format!("/projects/{}/datasets/{}", escape(project_key), escape(name));
        self.put::<Value>(&path, &[], &def).await?;
        Ok(cols)
    }

    /// A dataset's declared schema compared with its table's.
    pub async fn preview_schema(&self, project_key: &str, name: &str, src: &VarSources) -> Result<SchemaRefresh> {
        Ok(self.read_schema_refresh(project_key, name, src).await?.2)
    }

    /// Declares the table's columns as the dataset's schema, if the comparison
    /// `token` names still holds. Columns both share keep everything the schema
    /// said about them and take the table's type; the table gives the order.
    pub async fn replace_schema(&self, project_key: &str, name: &str, src: &VarSources, token: &str) -> Result<SchemaRefresh> {
        let (mut def, table, r) = self.read_schema_refresh(project_key, name, src).await?;
        if r.token != token {
            bail!(schema_moved());
        }
        if r.identical {
            return Ok(r);
        }
        replace_columns(&mut def, &table);
        let path = format!("/projects/{}/datasets/{}", escape(project_key), escape(name));
        self.put::<Value>(&path, &[], &def).await?;
        Ok(r)
    }

    async fn read_schema_refresh(&self, project_key: &str, name: &str, src: &VarSources) -> Result<(Obj, Vec<Column>, SchemaRefresh)> {
        let def = self.dataset(project_key, name).await?;
        // A recipe declares a managed dataset's schema on every build, and would
        // put back over whatever was read here.
        if bool_of(&def, "managed") {
            bail!("{}", tr(format!("{name} is managed: its schema is the one the script writing it computes"), format!("{name} est managé : son schéma est celui que calcule le script qui l'écrit")));
        }
        let mut plan = plan_table(&def, src).map_err(|why| anyhow!(why))?;
        let table = self.table_columns(project_key, &mut plan).await?;
        refuse_untyped(&table)?;
        let declared = schema_of(&def);
        let columns = line_up_columns(&table, &declared);
        let summary = refresh_summary(&columns);
        let r = SchemaRefresh {
            table: plan.table.clone(),
            identical: summary.is_empty(),
            summary,
            columns,
            token: schema_token(&declared, &table),
        };
        Ok((def, table, r))
    }
}

/// What a replace would change, or nothing when it would change nothing.
fn refresh_summary(cols: &[ColumnDiff]) -> String {
    let count = |k: &str| cols.iter().filter(|c| c.kind == k).count();
    let moved = cols.iter().filter(|c| c.moved).count();
    let mut parts = Vec::new();
    for (n, one, many) in [
        (count("+"), tr("column added", "colonne ajoutée"), tr("columns added", "colonnes ajoutées")),
        (count("-"), tr("removed", "retirée"), tr("removed", "retirées")),
        (count("~"), tr("type changed", "type changé"), tr("types changed", "types changés")),
        (moved, tr("moved", "déplacée"), tr("moved", "déplacées")),
    ] {
        match n {
            0 => {}
            1 => parts.push(format!("1 {one}")),
            n => parts.push(format!("{n} {many}")),
        }
    }
    parts.join(", ")
}

fn schema_token(declared: &[Column], table: &[Column]) -> String {
    let raw = serde_json::to_vec(&(declared, table)).unwrap_or_default();
    hex::encode(&Sha256::digest(&raw)[..12])
}

/// Puts the table's columns in the definition, keeping the schema's own entry
/// for each column it already declares.
fn replace_columns(def: &mut Obj, table: &[Column]) {
    let schema = obj_entry(def, "schema");
    schema.entry("userModified").or_insert(json!(false));
    let known: HashMap<String, Obj> = arr_of(schema, "columns")
        .iter()
        .filter_map(Value::as_object)
        .filter(|c| !str_of(c, "name").is_empty())
        .map(|c| (str_of(c, "name").to_lowercase(), c.clone()))
        .collect();
    let out: Vec<Value> = table
        .iter()
        .map(|col| match known.get(&col.name.to_lowercase()) {
            None => json!({"name": col.name, "type": col.r#type}),
            Some(kept) if str_of(kept, "type").eq_ignore_ascii_case(&col.r#type) => Value::Object(kept.clone()),
            Some(kept) => {
                let mut next = kept.clone();
                next.insert("type".into(), json!(col.r#type));
                // A length is a property of the old type: a string's, said of
                // what is now a number, would be read as a constraint on it.
                next.remove("maxLength");
                Value::Object(next)
            }
        })
        .collect();
    schema.insert("columns".into(), Value::Array(out));
}

// ---- one dataset's schema on two instances -------------------------------------
//
// Compared by name and not by position: a column that moved is the same column
// somewhere else, and that matters — an INSERT … SELECT * feeds a schema by
// position, so a move is a bug waiting rather than a cosmetic change.

/// One dataset, on two instances.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetDiff {
    pub name: String,
    /// The columns, their types, their order, and where the data lives.
    pub identical: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<ColumnDiff>,
    /// A schema that matches on a table that is not the same table is not a
    /// match.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub here_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub there_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub here_address: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub there_address: String,
    /// What could not be compared, said rather than left silent.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// One column of either side: " " the same both ways, "+" only here, "-" only
/// there, "~" both with different types.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnDiff {
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub here_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub there_type: String,
    /// The column's place in each schema from one, zero where it is not.
    #[serde(skip_serializing_if = "is_zero")]
    pub here_pos: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub there_pos: usize,
    /// On both sides in different places: its own flag, because it is true of a
    /// column whose type also changed, and the difference least spotted.
    #[serde(skip_serializing_if = "is_false")]
    pub moved: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Reads one dataset on both instances, in parallel, and compares them.
pub async fn compare_dataset(here: &Client, there: &Client, project_key: &str, name: &str) -> Result<DatasetDiff> {
    let (a, b) = tokio::join!(here.dataset_settings(project_key, name), there.dataset_settings(project_key, name));
    Ok(diff_schemas(name, &a?, &b?, &there.instance().name))
}

pub fn diff_schemas(name: &str, a: &DatasetSettings, b: &DatasetSettings, there: &str) -> DatasetDiff {
    let mut out = DatasetDiff {
        name: name.into(),
        here_type: a.r#type.clone(),
        there_type: b.r#type.clone(),
        here_address: address_of(a),
        there_address: address_of(b),
        ..Default::default()
    };
    // A side that declares nothing is a dataset never built, not one that lost
    // its columns.
    out.note = match (a.columns.is_empty(), b.columns.is_empty()) {
        (true, true) => tr("neither side declares a schema: these datasets were never built.", "aucun des deux côtés ne déclare de schéma : ces datasets n'ont jamais été construits.").into(),
        (true, false) => tr(
            "this dataset declares no column here: it has not been built yet, which is not the same thing as an empty schema.",
            "ce dataset ne déclare aucune colonne ici : il n'a pas encore été construit, ce qui n'est pas la même chose qu'un schéma vide.",
        )
        .into(),
        (false, true) => tr(format!("this dataset declares no column on {there}: it has not been built there yet."), format!("ce dataset ne déclare aucune colonne sur {there} : il n'y a pas encore été construit.")),
        _ => String::new(),
    };
    out.columns = line_up_columns(&plain_columns(&a.columns), &plain_columns(&b.columns));
    out.identical = out.here_type == out.there_type
        && out.here_address == out.there_address
        && out.columns.iter().all(|c| c.kind == " " && !c.moved);
    out
}

/// Two schemas lined up by name: here's columns in here's order, then what
/// only there has. Names match whatever their case.
pub fn line_up_columns(here: &[Column], there: &[Column]) -> Vec<ColumnDiff> {
    let by_name: HashMap<String, usize> = there.iter().enumerate().map(|(i, c)| (c.name.to_lowercase(), i)).collect();
    let mut seen = vec![false; there.len()];
    let mut out = Vec::new();
    for (i, col) in here.iter().enumerate() {
        let mut row = ColumnDiff { name: col.name.clone(), here_type: col.r#type.clone(), here_pos: i + 1, ..Default::default() };
        match by_name.get(&col.name.to_lowercase()) {
            None => row.kind = "+".into(),
            Some(&j) => {
                seen[j] = true;
                row.there_type = there[j].r#type.clone();
                row.there_pos = j + 1;
                row.moved = row.here_pos != row.there_pos;
                row.kind = if row.here_type.eq_ignore_ascii_case(&row.there_type) { " " } else { "~" }.into();
            }
        }
        out.push(row);
    }
    // What only the other side has, in its own order, after the rest.
    for (j, col) in there.iter().enumerate().filter(|(j, _)| !seen[*j]) {
        out.push(ColumnDiff { kind: "-".into(), name: col.name.clone(), there_type: col.r#type.clone(), there_pos: j + 1, ..Default::default() });
    }
    out
}

fn plain_columns(cols: &[DatasetColumn]) -> Vec<Column> {
    cols.iter().map(|c| Column::new(&c.name, &c.r#type)).collect()
}

/// Where the data is, in the one string the comparison uses everywhere.
pub fn address_of(s: &DatasetSettings) -> String {
    let addr = address(s);
    match field_value(&s.storage, "connection") {
        "" => addr,
        conn => format!("{conn}:{addr}"),
    }
}

impl DatasetDiff {
    /// The one-line verdict, so the panel and any other reader say the same
    /// thing about the same numbers.
    pub fn summary(&self, here: &str, there: &str) -> String {
        let count = |k: &str| self.columns.iter().filter(|c| c.kind == k).count();
        let moved = self.columns.iter().filter(|c| c.moved).count();
        let mut parts = Vec::new();
        if count("+") > 0 {
            parts.push(format!("+{} {}", count("+"), tr("here", "ici")));
        }
        if count("-") > 0 {
            parts.push(format!("−{} {}", count("-"), tr("there", "là-bas")));
        }
        if count("~") > 0 {
            parts.push(tr(format!("{} of a different type", count("~")), format!("{} de type différent", count("~"))));
        }
        if moved > 0 {
            parts.push(tr(format!("{moved} moved"), format!("{moved} déplacée{}", plural(moved))));
        }
        if parts.is_empty() {
            return format!("{here} → {there} · {}", tr("same columns", "mêmes colonnes"));
        }
        format!("{here} → {there} · {}", parts.join(", "))
    }
}

// ---- a recipe's inputs ---------------------------------------------------------

/// Adds and removes inputs on a recipe definition, in place, on the definition
/// DSS returned: the inputs block changes and nothing else. A new input goes in
/// the "main" role and is shaped like an input already there — the fields DSS
/// puts on an item are copied from a sibling rather than invented.
///
/// It refuses a recipe that cannot be one: no input left, or an input that is
/// also an output. Removing what is not there, or adding what already is,
/// changes nothing and is not an error.
pub fn edit_recipe_inputs(recipe: &mut Obj, add: &[String], remove: &[String]) -> Result<bool> {
    let outputs = recipe_outputs(recipe);
    if let Some(a) = add.iter().find(|a| outputs.contains(a)) {
        bail!("{}", tr(format!("{a} is an output of this script: it cannot also read it"), format!("{a} est une sortie de ce script : il ne peut pas aussi le lire")));
    }
    let drop: std::collections::HashSet<&str> = remove.iter().map(|r| r.trim()).collect();
    let mut blocks = obj_of(recipe, "inputs").cloned().unwrap_or_default();
    let mut have = std::collections::HashSet::new();
    let mut template: Option<Obj> = None;
    let mut changed = false;
    let mut remaining = 0;
    for raw in blocks.values_mut() {
        let Some(role) = raw.as_object_mut() else { continue };
        let items = role.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut kept = Vec::new();
        for it in items {
            let r = it.as_object().map(|m| str_of(m, "ref").to_string()).unwrap_or_default();
            if drop.contains(r.as_str()) {
                changed = true;
                continue;
            }
            if template.is_none() {
                template = it.as_object().cloned();
            }
            have.insert(r);
            kept.push(it);
        }
        remaining += kept.len();
        role.insert("items".into(), Value::Array(kept));
    }
    for a in add.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
        if have.contains(a) {
            continue;
        }
        let mut item = Obj::new();
        item.insert("ref".into(), json!(a));
        match &template {
            Some(t) => {
                for (k, v) in t.iter().filter(|(k, _)| *k != "ref") {
                    // The dependencies say how the sibling's partitions map to
                    // the output's, nothing about this dataset's: the field is
                    // kept, its content is not.
                    item.insert(k.clone(), if v.is_array() { json!([]) } else { v.clone() });
                }
            }
            None => {
                item.insert("deps".into(), json!([]));
            }
        }
        let main = obj_entry(&mut blocks, "main");
        let items = main.entry("items").or_insert(json!([]));
        if !items.is_array() {
            *items = json!([]);
        }
        items.as_array_mut().unwrap().push(Value::Object(item));
        have.insert(a.to_string());
        remaining += 1;
        changed = true;
    }
    if remaining == 0 {
        bail!("{}", tr("a script keeps at least one input: it is defined by what it reads", "un script garde au moins une entrée : il se définit par ce qu'il lit"));
    }
    recipe.insert("inputs".into(), Value::Object(blocks));
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_edited_on_the_definition_as_read() {
        let mut r = json!({"type": "sql_query", "x": 1,
            "inputs": {"main": {"items": [{"ref": "a", "deps": [{"k": 1}], "appendMode": false}]}},
            "outputs": {"main": {"items": [{"ref": "out"}]}}})
        .as_object()
        .unwrap()
        .clone();
        assert!(edit_recipe_inputs(&mut r, &["b".into()], &[]).unwrap());
        assert_eq!(r["inputs"]["main"]["items"][1], json!({"ref": "b", "deps": [], "appendMode": false}));
        assert!(!edit_recipe_inputs(&mut r, &["b".into()], &["zz".into()]).unwrap());
        assert!(edit_recipe_inputs(&mut r, &["out".into()], &[]).is_err());
        assert!(edit_recipe_inputs(&mut r, &[], &["a".into(), "b".into()]).is_err());
        assert_eq!(r["x"], json!(1));
    }

    #[test]
    fn columns_line_up_by_name() {
        let here = vec![Column::new("A", "string"), Column::new("b", "int"), Column::new("c", "x")];
        let there = vec![Column::new("b", "bigint"), Column::new("a", "string"), Column::new("d", "y")];
        let got: Vec<(String, bool)> = line_up_columns(&here, &there).into_iter().map(|c| (c.kind, c.moved)).collect();
        assert_eq!(
            got,
            vec![(" ".into(), true), ("~".into(), true), ("+".into(), false), ("-".into(), false)]
        );
    }
}
