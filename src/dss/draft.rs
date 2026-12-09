//! The draft.
//!
//! Creating a recipe in DSS is four dialogs — a type, an input, an output, a
//! connection — and at the end of them an empty editor. Every one of those
//! answers is knowable from the flow: what the inputs are, what connection the
//! project computes onto, what the output will be called, and what a query over
//! those columns looks like. So the client answers them itself and hands over
//! the result to be corrected: the boilerplate someone would have typed before
//! they could start writing.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use serde::Serialize;

use super::create::{field_value, filter_connection, home_elsewhere};
use super::datasets::{DatasetField, DatasetSettings, read_dataset_settings};
use super::delete::unique_names;
use super::tablesql::quote_ident;
use super::{Client, str_of};

/// A creation proposed, ready to be edited and sent back.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    /// "recipe" — inputs, an output and code between them — or "dataset", a
    /// table this project does not compute.
    pub kind: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// The dataset that will be created, in the shape the settings panel shows.
    pub name: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    #[serde(serialize_with = "super::null_empty")]
    pub storage: Vec<DatasetField>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub recipe_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub recipe_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payload: String,
    /// What the draft could not work out, said plainly.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The connections to offer, most used first, when the project has none of
    /// its own: its first dataset is proposed from what other projects use.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<String>,
}

type Known = HashMap<String, DatasetSettings>;

impl Client {
    /// The whole of a new step of the flow, proposed from its inputs.
    pub async fn draft_derivation(&self, project_key: &str, inputs: &[String]) -> Result<Draft> {
        let inputs = unique_names(inputs);
        if inputs.is_empty() {
            bail!("{}", tr("no input: a script is created from what it reads", "aucune entrée : un script se crée à partir de ce qu'il lit"));
        }
        let (known, order) = self.project_datasets(project_key).await?;
        if let Some(missing) = inputs.iter().find(|i| !known.contains_key(*i)) {
            bail!("{}", tr(format!("{missing} is not a dataset of this project"), format!("{missing} n'est pas un dataset de ce projet")));
        }
        Ok(draft_derivation(&known, &order, inputs))
    }

    /// A table this project does not compute: the connection it is most likely
    /// to be on, and the shape of an address there. With a connection named,
    /// the address is modelled on a dataset of that connection.
    pub async fn draft_dataset(&self, project_key: &str, connection: &str) -> Result<Draft> {
        let (known, order) = self.project_datasets(project_key).await?;
        let mut d = Draft { kind: "dataset".into(), ..Default::default() };
        if !connection.is_empty() {
            let mut home = busiest(&known, &order, |s| field_value(&s.storage, "connection") == connection)
                .and_then(|k| known.get(&k).cloned());
            let mut from = project_key.to_string();
            if home.is_none() {
                let (h, f, _) = home_elsewhere(&filter_connection(self.datasets_elsewhere(project_key).await, connection));
                home = h;
                from = f;
            }
            let Some(home) = home else {
                d.note = tr(
                    format!("No dataset on {connection} to copy, neither here nor in the other readable projects: one is created a first time in DSS."),
                    format!("Aucun dataset sur {connection} à copier, ni ici ni dans les autres projets lisibles : il se crée une première fois dans DSS."),
                );
                return Ok(d);
            };
            d.r#type = home.r#type.clone();
            d.storage = address_for(&home, "");
            if from != project_key {
                let name = &home.name;
                d.note = tr(
                    format!("Address modelled on {from}.{name}, a dataset of {connection} in another project."),
                    format!("Adresse calquée sur {from}.{name}, un dataset de {connection} dans un autre projet."),
                );
            }
            return Ok(d);
        }
        match source_home(&known, &order).and_then(|k| known.get(&k).cloned()) {
            Some(home) => {
                d.r#type = home.r#type.clone();
                d.storage = address_for(&home, "");
            }
            None => {
                // The first dataset of the project: modelled on the instance's
                // other projects, and created as a copy of one of their datasets
                // on the connection chosen.
                let (elsewhere, from, conns) = home_elsewhere(&self.datasets_elsewhere(project_key).await);
                d.connections = conns;
                let Some(e) = elsewhere else {
                    d.note = tr(
                        "Neither this project nor the instance's other readable projects have a dataset to copy: the first one is created in DSS.",
                        "Ni ce projet ni les autres projets lisibles de l'instance n'ont de dataset à copier : le premier se crée dans DSS.",
                    )
                    .into();
                    return Ok(d);
                };
                d.r#type = e.r#type.clone();
                d.storage = address_for(&e, "");
                let name = &e.name;
                d.note = tr(
                    format!("First dataset of the project: the address is modelled on {from}.{name}, and the definition will be copied from a dataset of the chosen connection in another project."),
                    format!("Premier dataset du projet : l'adresse est calquée sur {from}.{name}, et la définition sera copiée d'un dataset de la connexion choisie dans un autre projet."),
                );
            }
        }
        Ok(d)
    }

    /// The project read once: the settings by name and the order DSS listed
    /// them in, which is the order they were created.
    async fn project_datasets(&self, project_key: &str) -> Result<(Known, Vec<String>)> {
        let defs = self.list_datasets(project_key).await?;
        let mut known = Known::with_capacity(defs.len());
        let mut order = Vec::with_capacity(defs.len());
        for def in &defs {
            let name = str_of(def, "name");
            if name.is_empty() {
                continue;
            }
            known.insert(name.into(), read_dataset_settings(name, def));
            order.push(name.to_string());
        }
        Ok((known, order))
    }
}

/// The derivation drafted from a project's datasets; apart from the read so it
/// can be tested on a listing written by hand.
pub fn draft_derivation(known: &Known, order: &[String], inputs: Vec<String>) -> Draft {
    let name = unique_name(&proposed_name(&inputs), known);
    let mut d = Draft {
        kind: "recipe".into(),
        recipe_name: format!("compute_{name}"),
        name: name.clone(),
        ..Default::default()
    };
    // Where computed tables go, learnt from where this project's computed tables
    // already are — not from where the inputs are read.
    if let Some(home) = output_home(known, order, &inputs) {
        d.r#type = home.r#type.clone();
        d.storage = address_for(home, &name);
    }
    if sql_capable(known, &inputs) {
        d.recipe_type = "sql_query".into();
        (d.payload, d.note) = sql_draft(&d.recipe_name, known, &inputs);
    } else {
        d.recipe_type = "python".into();
        (d.payload, d.note) = python_draft(known, &inputs, &name);
    }
    d.inputs = inputs;
    d
}

/// The dataset a new output should be modelled on: the most-used connection
/// among the datasets this project computes; then of all; then the first input.
fn output_home<'a>(known: &'a Known, order: &[String], inputs: &[String]) -> Option<&'a DatasetSettings> {
    busiest(known, order, |s| s.managed)
        .or_else(|| busiest(known, order, |_| true))
        .and_then(|k| known.get(&k))
        .or_else(|| known.get(&inputs[0]))
}

/// The same question for a dataset nobody computes. Returns the dataset's key.
pub fn source_home(known: &Known, order: &[String]) -> Option<String> {
    busiest(known, order, |s| !s.managed).or_else(|| busiest(known, order, |_| true))
}

/// A dataset sitting on the connection most of the matching ones sit on. Ties
/// go to the connection whose datasets were created first.
fn busiest(known: &Known, order: &[String], keep: impl Fn(&DatasetSettings) -> bool) -> Option<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    let mut first: HashMap<&str, (usize, &String)> = HashMap::new();
    for (i, name) in order.iter().enumerate() {
        let Some(s) = known.get(name).filter(|s| keep(s)) else { continue };
        let conn = field_value(&s.storage, "connection");
        if conn.is_empty() {
            continue;
        }
        *count.entry(conn).or_default() += 1;
        first.entry(conn).or_insert((i, name));
    }
    count
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| first[b.0].0.cmp(&first[a.0].0)))
        .map(|(c, _)| first[c].1.clone())
}

/// A neighbour's address with the new object at it: the same connection,
/// catalog and schema, its own table — spelt the way the neighbour's is, since
/// an upper-case warehouse and a lower-case one are both conventions someone
/// chose.
fn address_for(home: &DatasetSettings, name: &str) -> Vec<DatasetField> {
    home.storage
        .iter()
        .map(|f| {
            let mut f = f.clone();
            match f.key.as_str() {
                "table" | "collection" | "index" | "topic" => f.value = match_case(&f.value, name),
                "path" | "prefix" => f.value = replace_last(&f.value, name),
                _ => {}
            }
            f
        })
        .collect()
}

/// `name` spelt the way `model` is spelt.
fn match_case(model: &str, name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let letters = model.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let upper = model.chars().filter(|c| c.is_ascii_uppercase()).count();
    if letters > 0 && upper == letters { name.to_uppercase() } else { name.to_lowercase() }
}

/// `name` where the neighbour's own last path segment was, so a new file lands
/// beside the others rather than at the root of the bucket.
fn replace_last(path: &str, name: &str) -> String {
    if name.is_empty() {
        return path.into();
    }
    match path.strip_suffix('/').unwrap_or(path).rfind('/') {
        None => name.into(),
        Some(i) => format!("{}{}", &path[..=i], name),
    }
}

/// Every input is a table a query can name.
fn sql_capable(known: &Known, inputs: &[String]) -> bool {
    inputs.iter().all(|i| known.get(i).is_some_and(|s| !field_value(&s.storage, "table").is_empty()))
}

/// The output named after what it is made of, in DSS's own habit.
fn proposed_name(inputs: &[String]) -> String {
    let base = inputs[0].rsplit('.').next().unwrap_or(&inputs[0]);
    if inputs.len() > 1 { format!("{base}_joined") } else { format!("{base}_prepared") }
}

fn unique_name(name: &str, known: &Known) -> String {
    if !known.contains_key(name) {
        return name.into();
    }
    (2..100).map(|i| format!("{name}_{i}")).find(|c| !known.contains_key(c)).unwrap_or_else(|| name.into())
}

/// What a draft spells out at most: a SELECT of four hundred columns is a wall.
const MAX_DRAFT_COLUMNS: usize = 40;

/// The query, and whatever it had to guess.
fn sql_draft(recipe: &str, known: &Known, inputs: &[String]) -> (String, String) {
    let mut b = String::new();
    let mut notes = Vec::new();
    let single = inputs.len() == 1;
    let alias = aliases(inputs, single);
    b += &format!("-- {recipe}\n--\n");
    b += tr(
        "-- Draft: the inputs' declared columns, as they are\n-- today. Everything is to cut, nothing is kept by default.\n",
        "-- Brouillon : les colonnes déclarées des entrées, telles qu'elles sont\n-- aujourd'hui. Tout est à couper, rien n'est à garder par défaut.\n",
    );

    // The first input brings its columns; the others the ones not already
    // there, because a join's shared key is the same column twice.
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    let mut truncated = false;
    for i in inputs {
        let s = &known[i];
        if s.columns.is_empty() {
            notes.push(tr(format!("{i} declares no column (never built?): the query reads it whole"), format!("{i} ne déclare aucune colonne (jamais construit ?) : la requête la lit en entier")));
            items.push(qualify(&alias[i], "*", single));
            continue;
        }
        for col in &s.columns {
            if !seen.insert(col.name.clone()) {
                continue;
            }
            if items.len() >= MAX_DRAFT_COLUMNS {
                truncated = true;
                break;
            }
            items.push(qualify(&alias[i], &col.name, single));
        }
    }
    if truncated {
        notes.push(tr(format!("the columns are cut at {MAX_DRAFT_COLUMNS}: add the missing ones"), format!("les colonnes sont coupées à {MAX_DRAFT_COLUMNS} : ajoutez les manquantes")));
    }
    b += "SELECT\n";
    for (i, item) in items.iter().enumerate() {
        b += &format!("        {item}");
        if i < items.len() - 1 {
            b += ",";
        }
        b += "\n";
    }
    // One LEFT JOIN per further input, each against the first: guessing which
    // input joins to which other would be guessing twice.
    let first = &known[&inputs[0]];
    if single {
        b += &format!("FROM    {}\n", table_ref(first, &inputs[0]));
    } else {
        b += &format!("FROM        {} AS {}\n", table_ref(first, &inputs[0]), alias[&inputs[0]]);
    }
    for i in &inputs[1..] {
        let s = &known[i];
        let key = join_key(Some(first), Some(s));
        b += &format!("LEFT JOIN   {} AS {}\n", table_ref(s, i), alias[i]);
        if key.is_empty() {
            notes.push(tr(format!("no column in common between {} and {i}: the join is to write", inputs[0]), format!("aucune colonne commune entre {} et {i} : la jointure est à écrire", inputs[0])));
            b += tr("       ON   1 = 1   -- to replace: nothing links these two tables\n", "       ON   1 = 1   -- à remplacer : rien ne relie ces deux tables\n");
            continue;
        }
        b += &format!("       ON   {}.{} = {}.{}\n", alias[i], quote_ident(&key), alias[&inputs[0]], quote_ident(&key));
    }
    (b, notes.join(" · "))
}

/// Go's %q for the names a draft quotes: double quotes, backslash escapes.
fn go_quote(s: &str) -> String {
    format!("{s:?}")
}

/// The same proposal for inputs no query can name.
fn python_draft(known: &Known, inputs: &[String], out: &str) -> (String, String) {
    let mut b = String::new();
    let mut notes = Vec::new();
    b += "# -*- coding: utf-8 -*-\n";
    b += tr("# Draft: the inputs are read, the output is written, the middle is to write.\n", "# Brouillon : les entrées sont lues, la sortie est écrite, le milieu est à écrire.\n");
    b += "import dataiku\n";
    if inputs.len() > 1 {
        b += "import pandas as pd\n";
    }
    b += "\n";
    let vars: Vec<String> = inputs.iter().map(|i| py_ident(i)).collect();
    for (v, i) in vars.iter().zip(inputs) {
        b += &format!("{v} = dataiku.Dataset({}).get_dataframe()\n", go_quote(i));
    }
    b += "\n";
    if inputs.len() == 1 {
        b += &format!("df = {}\n", vars[0]);
    } else {
        let key = join_key(known.get(&inputs[0]), known.get(&inputs[1]));
        if key.is_empty() {
            notes.push(tr(
                format!("no column in common between {} and {}: the merge is to write", inputs[0], inputs[1]),
                format!("aucune colonne commune entre {} et {} : la fusion est à écrire", inputs[0], inputs[1]),
            ));
            b += &format!("df = {}  # {}\n", vars[0], tr("to complete: nothing links these inputs", "à compléter : rien ne relie ces entrées"));
        } else {
            b += &format!("df = {}.merge({}, on={}, how=\"left\")\n", vars[0], vars[1], go_quote(&key));
            for v in &vars[2..] {
                b += &format!("df = df.merge({v}, on={}, how=\"left\")\n", go_quote(&key));
            }
        }
    }
    b += &format!("\ndataiku.Dataset({}).write_with_schema(df)\n", go_quote(out));
    (b, notes.join(" · "))
}

/// Each input's short name in the query, from its own: c for clients, c2 for
/// the contrats that would have collided with it.
fn aliases(inputs: &[String], single: bool) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if single {
        out.insert(inputs[0].clone(), String::new());
        return out;
    }
    let mut used = HashSet::new();
    for i in inputs {
        let base = i.trim_start_matches(['.', '_']).to_lowercase();
        let letter = base.chars().next().map(String::from).unwrap_or_else(|| "t".into());
        let mut alias = letter.clone();
        let mut n = 2;
        while used.contains(&alias) {
            alias = format!("{letter}{n}");
            n += 1;
        }
        used.insert(alias.clone());
        out.insert(i.clone(), alias);
    }
    out
}

fn qualify(alias: &str, column: &str, single: bool) -> String {
    let bare = single || alias.is_empty();
    match (column, bare) {
        ("*", true) => "*".into(),
        ("*", false) => format!("{alias}.*"),
        (c, true) => quote_ident(c),
        (c, false) => format!("{alias}.{}", quote_ident(c)),
    }
}

/// The column two datasets share. An identifier wins over anything else — two
/// tables sharing date_maj share a coincidence, two sharing contrat_id share a
/// contract — and among identifiers the first declared wins.
fn join_key(a: Option<&DatasetSettings>, b: Option<&DatasetSettings>) -> String {
    let (Some(a), Some(b)) = (a, b) else { return String::new() };
    let right: HashSet<&str> = b.columns.iter().map(|c| c.name.as_str()).collect();
    let mut fallback = String::new();
    for col in a.columns.iter().filter(|c| right.contains(c.name.as_str())) {
        let lower = col.name.to_lowercase();
        if lower.ends_with("_id") || lower == "id" || lower.ends_with("_key") {
            return col.name.clone();
        }
        if fallback.is_empty() {
            fallback = col.name.clone();
        }
    }
    fallback
}

/// Where a dataset's rows are, qualified as far as its address goes; a dataset
/// whose address this client cannot read is named after itself.
fn table_ref(s: &DatasetSettings, name: &str) -> String {
    let table = field_value(&s.storage, "table");
    if table.is_empty() {
        return quote_ident(name);
    }
    let mut parts: Vec<&str> = ["catalog", "database", "project", "schema"]
        .iter()
        .map(|k| field_value(&s.storage, k))
        .filter(|v| !v.is_empty())
        .collect();
    parts.push(table);
    parts.iter().map(|p| quote_ident(p)).collect::<Vec<_>>().join(".")
}

/// A dataset name as something Python will accept as a variable.
fn py_ident(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '_' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            _ => '_',
        })
        .collect();
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out = format!("df_{out}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dss::datasets::DatasetColumn;

    fn ds(name: &str, conn: &str, table: &str, managed: bool, cols: &[&str]) -> DatasetSettings {
        DatasetSettings {
            name: name.into(),
            r#type: "Snowflake".into(),
            managed,
            storage: vec![
                DatasetField { key: "connection".into(), label: "Connexion".into(), value: conn.into(), wide: true },
                DatasetField { key: "schema".into(), label: "Schéma".into(), value: "DKU".into(), wide: false },
                DatasetField { key: "table".into(), label: "Table".into(), value: table.into(), wide: true },
            ],
            columns: cols.iter().map(|c| DatasetColumn { name: c.to_string(), r#type: "string".into() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_join_draft_spells_the_query_and_lands_where_outputs_go() {
        let mut known = Known::new();
        known.insert("clients".into(), ds("clients", "src", "CLIENTS", false, &["client_id", "nom", "date_maj"]));
        known.insert("contrats".into(), ds("contrats", "src", "CONTRATS", false, &["contrat_id", "client_id", "date_maj"]));
        known.insert("out1".into(), ds("out1", "dwh", "OUT_ONE", true, &[]));
        let order = vec!["clients".into(), "contrats".into(), "out1".into()];
        let d = draft_derivation(&known, &order, vec!["clients".into(), "contrats".into()]);
        assert_eq!(d.name, "clients_joined");
        assert_eq!(field_value(&d.storage, "connection"), "dwh");
        assert_eq!(field_value(&d.storage, "table"), "CLIENTS_JOINED");
        assert!(d.payload.contains("LEFT JOIN   \"DKU\".\"CONTRATS\" AS c2\n       ON   c2.\"client_id\" = c.\"client_id\""), "{}", d.payload);
        assert!(!d.payload.contains("c2.\"date_maj\""));
        assert_eq!(d.recipe_type, "sql_query");
    }
}
