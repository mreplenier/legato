//! datasets_test.go, ported: a dataset's settings read, saved on the definition
//! as read, renamed; a recipe's labels written the same way.

use std::sync::{Arc, Mutex};

use axum::http::Method;
use serde_json::json;

use super::*;
use crate::dss::fake::{body, client, field_list};
use crate::dss::projects::RecipeAndPayload;

const DATASET_DEF: &str = r#"{
  "projectKey": "P", "name": "clients", "type": "PostgreSQL", "managed": true,
  "shortDesc": "Les clients", "tags": ["socle"],
  "params": {"connection":"pg_dwh","schema":"dku","table":"clients","mode":"table"},
  "schema": {"columns":[{"name":"client_id","type":"bigint"}]},
  "partitioning": {"dimensions":[{"name":"date"}]},
  "versionTag": {"versionNumber": 7}
}"#;

/// A DSS answering `def` to every read and keeping what is sent to it: the
/// path and the body of the last write.
async fn keeping(def: &'static str) -> (Client, Arc<Mutex<(String, Value)>>) {
    let sent = Arc::new(Mutex::new((String::new(), Value::Null)));
    let seen = sent.clone();
    let c = client(Arc::new(move |m, path, raw| {
        if *m == Method::GET {
            return body(def);
        }
        *seen.lock().unwrap() = (path.to_string(), serde_json::from_str(raw).unwrap_or_default());
        body("{}")
    }))
    .await;
    (c, sent)
}

fn field(key: &str, value: &str) -> DatasetField {
    DatasetField { key: key.into(), value: value.into(), ..Default::default() }
}

#[tokio::test]
async fn dataset_settings_reads_what_the_panel_shows() {
    let (c, _) = keeping(DATASET_DEF).await;
    let s = c.dataset_settings("P", "clients").await.unwrap();
    // Read from the definition, in address order, and without the flags that
    // sit beside them: mode says how the table is read, not where it is.
    assert_eq!(field_list(&s.storage), "connection=pg_dwh schema=dku table=clients");
    assert!(s.managed && s.short_desc == "Les clients" && s.tags.len() == 1, "settings = {s:?}");
    assert!(s.columns.len() == 1 && s.columns[0].name == "client_id", "columns = {:?}", s.columns);
}

/// The rule the whole file rests on: a save is the definition that was read,
/// with the edited fields replaced. Everything this client does not show —
/// partitioning here — has to survive it.
#[tokio::test]
async fn save_dataset_settings_keeps_what_it_does_not_show() {
    let (c, sent) = keeping(DATASET_DEF).await;
    let input = DatasetSettings {
        storage: vec![field("connection", "pg_lab"), field("schema", "dku"), field("table", "clients_v2")],
        short_desc: "Repris".into(),
        tags: vec!["socle".into(), "revu".into()],
        ..Default::default()
    };
    c.save_dataset_settings("P", "clients", &input).await.unwrap();
    let w = sent.lock().unwrap().1.clone();
    assert!(!w["partitioning"].is_null() && !w["versionTag"].is_null(), "a field the panel never shows was dropped: {w}");
    let params = &w["params"];
    assert!(params["connection"] == "pg_lab" && params["table"] == "clients_v2", "params = {params}");
    assert_eq!(params["mode"], "table", "params.mode was dropped");
    assert_eq!(w["shortDesc"], "Repris");
}

/// A dataset that has no table must not grow one: writing an empty setting its
/// type does not have is how a definition ends up describing something else.
#[tokio::test]
async fn save_dataset_settings_does_not_invent_fields() {
    let (c, sent) = keeping(r#"{"name":"fichiers","type":"Filesystem","params":{"connection":"fs_local","path":"/data/in"}}"#).await;
    // A table is asked for on a dataset that has none — the way a stale panel
    // or a hand-written request would — and must not create one.
    let input = DatasetSettings {
        storage: vec![field("connection", "fs_local"), field("path", "/data/out"), field("table", "inventée")],
        ..Default::default()
    };
    c.save_dataset_settings("P", "fichiers", &input).await.unwrap();
    let params = sent.lock().unwrap().1["params"].clone();
    assert!(params.get("table").is_none(), "a filesystem dataset was given a table: {params}");
    assert_eq!(params["path"], "/data/out");
}

#[tokio::test]
async fn rename_dataset_goes_through_its_own_action() {
    let (c, sent) = keeping("{}").await;
    c.rename_dataset("P", "clients", "clients_v2").await.unwrap();
    let (path, b) = sent.lock().unwrap().clone();
    assert!(path.ends_with("/projects/P/actions/renameDataset"), "path = {path:?}");
    assert!(b["oldName"] == "clients" && b["newName"] == "clients_v2", "body = {b}");
    // A rename to the same name is a no-op that would still rewrite every
    // recipe referencing it, so it is refused before it leaves.
    assert!(c.rename_dataset("P", "clients", "clients").await.is_err(), "renaming to the same name was accepted");
}

#[tokio::test]
async fn rename_recipe_goes_through_its_own_action() {
    let (c, sent) = keeping("{}").await;
    c.rename_recipe("P", "compute_clients", " prepare_clients ").await.unwrap();
    let (path, b) = sent.lock().unwrap().clone();
    assert!(path.ends_with("/projects/P/actions/renameRecipe"), "path = {path:?}");
    assert!(b["oldName"] == "compute_clients" && b["newName"] == "prepare_clients", "body = {b}");
    assert!(c.rename_recipe("P", "compute_clients", "compute_clients").await.is_err(), "renaming to the same name was accepted");
    sent.lock().unwrap().0.clear();
    let res = c.rename_recipe("P", "compute_clients", "préparer clients").await;
    let path = sent.lock().unwrap().0.clone();
    assert!(res.is_err() && path.is_empty(), "a name DSS refuses was sent: {res:?} path={path:?}");
}

/// A Snowflake dataset is a catalog, a schema and a table, and the panel has
/// to show all three.
#[tokio::test]
async fn snowflake_carries_its_catalog() {
    let (c, _) = keeping(
        r#"{"name":"kpi","type":"Snowflake","params":{
          "connection":"snowflake_prod","catalog":"ANALYTICS","schema":"DKU",
          "table":"KPI_AGENCE","mode":"table","normalizeDoubles":true}}"#,
    )
    .await;
    let s = c.dataset_settings("P", "kpi").await.unwrap();
    assert_eq!(field_list(&s.storage), "connection=snowflake_prod catalog=ANALYTICS schema=DKU table=KPI_AGENCE");
    for f in &s.storage {
        assert!(!f.label.is_empty(), "field {:?} has no label to put on screen", f.key);
    }
}

#[tokio::test]
async fn project_connections_ranks_by_use() {
    let (c, _) = keeping(
        r#"[{"name":"a","params":{"connection":"pg_dwh"}},{"name":"b","params":{"connection":"pg_dwh"}},
            {"name":"c","params":{"connection":"s3_lake"}},{"name":"d","params":{}}]"#,
    )
    .await;
    assert_eq!(c.project_connections("P").await.unwrap(), ["pg_dwh", "s3_lake"], "the most used first");
}

/// A path is glued with slashes and named for what the parts are together; an
/// empty part is not a line.
#[test]
fn a_datasets_lines_say_where_it_lives() {
    let labelled = |key: &str, label: &str, value: &str| DatasetField { key: key.into(), label: label.into(), value: value.into(), ..Default::default() };
    let s3 = DatasetSettings {
        storage: vec![
            labelled("connection", "Connexion", "s3_raw"),
            labelled("bucket", "Bucket", "raw"),
            labelled("path", "Chemin", "sinistres/"),
            labelled("prefix", "Préfixe", ""),
        ],
        ..Default::default()
    };
    let got = s3.details();
    assert!(got.len() == 2 && got[1].label == "Emplacement" && got[1].value == "raw/sinistres/", "s3 = {got:?}");
    assert!(DatasetSettings::default().details().is_empty(), "a definition that says nothing has no lines");
}

/// A recipe's labels are written into the definition as read: every other
/// field, the ones this client knows nothing of included, goes back as it came.
#[test]
fn recipe_labels_keep_the_rest_of_the_definition() {
    let recipe = json!({"type": "sql_query", "shortDesc": "avant", "tags": ["a"], "neverHeardOf": {"x": 1.0}});
    let mut rp = RecipeAndPayload { recipe: recipe.as_object().unwrap().clone(), ..Default::default() };
    assert_eq!(rp.labels(), ("avant".to_string(), vec!["a".to_string()]));
    assert!(!rp.set_labels("avant", &["a".into()]), "the same labels were reported as a change");
    assert!(rp.set_labels("avant", &["a".into(), "b".into()]), "a new tag was not a change");
    assert_eq!(rp.labels().1.len(), 2, "labels just set read back");
    assert!(rp.set_labels("après", &[]), "a new description was not a change");
    let r = &rp.recipe;
    assert!(r["shortDesc"] == "après" && !r["neverHeardOf"].is_null() && r["type"] == "sql_query", "definition = {r:?}");
    assert_eq!(r["tags"], json!([]), "no tags must be written as an empty list, not null");
}
