//! schema_test.go, inferschema_test.go, schemadiff_test.go and
//! recipeinputs_test.go, ported: a recipe's output schema brought up to date, a
//! dataset's schema read from its table, two schemas compared, a recipe's
//! inputs edited.

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;

use super::*;
use crate::config::{Instance, Role};
use crate::dss::Options;
use crate::dss::data::recipe_inputs;
use crate::dss::datasets::DatasetField;
use crate::dss::fake::{body, client, fake_dss};

// schema_test.go: a recipe's output schema.

/// A DSS answering `update` to the schema-update call and `current` to the
/// dataset's definition, and keeping what is posted to it: path and body.
async fn schema_client(update: &'static str, current: &'static str) -> (Client, Arc<Mutex<Option<(String, Value)>>>) {
    let posted = Arc::new(Mutex::new(None));
    let seen = posted.clone();
    let c = client(Arc::new(move |m, path, raw| {
        if *m == Method::POST {
            *seen.lock().unwrap() = Some((path.to_string(), serde_json::from_str(raw).unwrap()));
            return body("{}");
        }
        body(if path.ends_with("/schema-update") { update } else { current })
    }))
    .await;
    (c, posted)
}

/// The point of asking DSS about a recipe's output schema is to put a decision
/// to someone, and a decision needs the columns rather than a count.
#[tokio::test]
async fn output_schema_updates_names_the_columns() {
    let (c, _) = schema_client(
        r#"{"totalIncompatibilities": 1, "computables": [{"type": "DATASET", "datasetName": "portefeuille",
            "newSchema": {"columns": [{"name":"client_id","type":"bigint"},{"name":"prime","type":"double"},{"name":"score","type":"double"}]}}]}"#,
        r#"{"name":"portefeuille","schema":{"columns":[
            {"name":"client_id","type":"bigint"},{"name":"prime","type":"int"},{"name":"segment","type":"string"}]}}"#,
    )
    .await;
    let updates = c.output_schema_updates("P", "compute_portefeuille").await.unwrap();
    assert_eq!(updates.len(), 1);
    let u = &updates[0];
    assert!(u.object == "portefeuille" && u.r#type == "DATASET", "object = {:?}/{:?}", u.object, u.r#type);
    assert_eq!(u.added, ["score"]);
    assert_eq!(u.removed, ["segment"]);
    assert!(u.changed.len() == 1 && u.changed[0].contains("prime"), "changed = {:?}, want prime int → double", u.changed);
}

/// An output DSS lists but that would not actually change is not a decision,
/// and offering it as one would teach people to click through the question.
#[tokio::test]
async fn output_schema_updates_drops_no_ops() {
    let (c, _) = schema_client(
        r#"{"computables":[{"type":"DATASET","datasetName":"x","newSchema":{"columns":[{"name":"a","type":"string"}]}}]}"#,
        r#"{"schema":{"columns":[{"name":"a","type":"string"}]}}"#,
    )
    .await;
    assert!(c.output_schema_updates("P", "compute_x").await.unwrap().is_empty());
}

/// Applying hands DSS back the schema it gave, and says out loud whether the
/// table may be dropped — a flag this client must never set on its own.
#[tokio::test]
async fn apply_output_schema_sends_dsss_own_schema() {
    let (c, posted) = schema_client(
        r#"{"computables":[{"type":"DATASET","datasetName":"x",
            "newSchema":{"columns":[{"name":"a","type":"string"},{"name":"b","type":"int"}]}}]}"#,
        r#"{"schema":{"columns":[{"name":"a","type":"string"}]}}"#,
    )
    .await;
    let updates = c.output_schema_updates("P", "compute_x").await.unwrap();
    assert_eq!(updates.len(), 1);
    c.apply_output_schema("P", "compute_x", &updates[0], false).await.unwrap();
    let (path, sent) = posted.lock().unwrap().clone().expect("nothing posted");
    assert!(path.ends_with("/recipes/compute_x/actions/updateOutputSchema"), "path = {path:?}");
    assert!(sent["computableId"] == "x" && sent["computableType"] == "DATASET", "body names the wrong object: {sent}");
    assert_eq!(sent["dropAndRecreate"], false, "it was not asked for");
    assert_eq!(sent["newSchema"]["columns"].as_array().map_or(0, Vec::len), 2, "the 2 columns DSS gave");
}

// inferschema_test.go: a dataset's schema read from its table.

/// `importedTable`: a dataset pointed at an existing table and declaring
/// `declared`, the database that knows the table as `types`, and the save kept.
async fn imported_table(declared: &str, types: &str) -> (Client, Arc<Mutex<Option<Value>>>) {
    let saved = Arc::new(Mutex::new(None));
    let seen = saved.clone();
    let (declared, types) = (declared.to_string(), types.to_string());
    let url = fake_dss(Arc::new(move |m, path, raw| match path {
        "/public/api/sql/queries/" if *m == Method::POST => body(&format!(r#"{{"queryId":"q1","schema":{types}}}"#)),
        "/public/api/sql/queries/q1/stream" => body("id\tpays\n1\tFR\n"),
        "/public/api/sql/queries/q1/finish-streaming" => body("{}"),
        _ if *m == Method::PUT => {
            *seen.lock().unwrap() = Some(serde_json::from_str(raw).unwrap());
            body("{}")
        }
        _ if path.contains("/datasets/") => body(&format!(
            r#"{{"name":"ref_pays","type":"Snowflake","managed":false,"flowOptions":{{"virtualizable":false}},
              "params":{{"connection":"sf","catalog":"AN","schema":"DKU","table":"REF_PAYS","mode":"table"}},
              "schema":{{"columns":{declared},"userModified":false}}}}"#
        )),
        _ => StatusCode::NOT_FOUND.into_response(),
    }))
    .await;
    let c = Client::new(Instance { name: "t".into(), url, role: Role::design(), api_key: "k".into(), ..Default::default() }, Options::default())
        .unwrap();
    (c, saved)
}

fn written(saved: &Arc<Mutex<Option<Value>>>) -> Option<Value> {
    saved.lock().unwrap().clone()
}

/// The imported table has no recipe to compute its schema, so the table is
/// asked, and the dataset is saved as read with only its columns replaced.
#[tokio::test]
async fn infer_schema_declares_the_tables_columns() {
    let (c, saved) = imported_table("[]", r#"[{"name":"id","type":"bigint"},{"name":"pays","type":"string"}]"#).await;
    let cols = c.infer_schema("P", "ref_pays", &VarSources::default()).await.unwrap();
    assert_eq!(cols.len(), 2, "colonnes = {cols:?}");
    let w = written(&saved).expect("rien d'écrit");
    let got = &w["schema"]["columns"];
    assert!(got.as_array().unwrap().len() == 2 && got[1]["name"] == "pays" && got[0]["type"] == "bigint", "schéma écrit = {got}");
    assert!(!w["flowOptions"].is_null(), "ce que la lecture portait a disparu à l'écriture");
}

/// A schema someone computed is not replaced by whatever the table says today.
#[tokio::test]
async fn infer_schema_leaves_a_declared_schema_alone() {
    let (c, saved) = imported_table(r#"[{"name":"id","type":"bigint"}]"#, r#"[{"name":"id","type":"bigint"},{"name":"pays","type":"string"}]"#).await;
    let err = c.infer_schema("P", "ref_pays", &VarSources::default()).await.unwrap_err();
    assert!(err.to_string().contains("déclare déjà"), "err = {err}");
    assert!(written(&saved).is_none(), "un schéma déclaré a été réécrit");
}

/// DSS needs a type for every column, and one made up would be believed.
#[tokio::test]
async fn infer_schema_does_not_invent_a_type_the_database_did_not_give() {
    let (c, saved) = imported_table("[]", r#"[{"name":"id"},{"name":"pays","type":"string"}]"#).await;
    let err = c.infer_schema("P", "ref_pays", &VarSources::default()).await.unwrap_err();
    assert!(err.to_string().contains("id"), "err = {err}");
    assert!(written(&saved).is_none(), "un schéma sans type a été écrit");
}

/// The table gained a column, lost one and changed a type: each says so, and
/// the columns the two share are not reported as changes.
#[tokio::test]
async fn preview_schema_says_what_the_table_changed() {
    let (c, saved) = imported_table(
        r#"[{"name":"id","type":"bigint"},{"name":"pays","type":"string"},{"name":"ancien","type":"string"}]"#,
        r#"[{"name":"id","type":"bigint"},{"name":"pays","type":"int"},{"name":"region","type":"string"}]"#,
    )
    .await;
    let r = c.preview_schema("P", "ref_pays", &VarSources::default()).await.unwrap();
    let kind = |name: &str| r.columns.iter().find(|c| c.name == name).map_or("", |c| c.kind.as_str());
    assert!(kind("id") == " " && kind("pays") == "~" && kind("region") == "+" && kind("ancien") == "-", "colonnes = {:?}", r.columns);
    assert!(!r.identical && !r.token.is_empty(), "identique = {}, jeton = {:?}", r.identical, r.token);
    assert_eq!(r.summary, "1 colonne ajoutée, 1 retirée, 1 type changé");
    assert!(written(&saved).is_none(), "un aperçu a écrit");
}

/// What the schema said of a column the table still has survives the replace:
/// only the type is the table's to give.
#[tokio::test]
async fn replace_schema_keeps_what_the_schema_said_of_a_kept_column() {
    let (c, saved) = imported_table(
        r#"[{"name":"id","type":"bigint","comment":"clé"},{"name":"pays","type":"string","maxLength":2,"comment":"ISO"}]"#,
        r#"[{"name":"region","type":"string"},{"name":"pays","type":"int"},{"name":"id","type":"bigint"}]"#,
    )
    .await;
    let src = VarSources::default();
    let r = c.preview_schema("P", "ref_pays", &src).await.unwrap();
    c.replace_schema("P", "ref_pays", &src, &r.token).await.unwrap();
    let w = written(&saved).expect("rien d'écrit");
    let got = w["schema"]["columns"].as_array().unwrap();
    assert_eq!(got.len(), 3, "schéma écrit = {got:?}");
    let (region, pays, id) = (&got[0], &got[1], &got[2]);
    assert!(region["name"] == "region" && pays["name"] == "pays" && id["name"] == "id", "l'ordre n'est pas celui de la table : {got:?}");
    assert!(id["comment"] == "clé" && pays["comment"] == "ISO", "commentaires perdus : {got:?}");
    assert!(pays["type"] == "int" && pays["maxLength"].is_null(), "pays = {pays}");
    assert!(!w["flowOptions"].is_null(), "ce que la lecture portait a disparu à l'écriture");
}

/// A replace sent on a comparison that no longer holds writes nothing.
#[tokio::test]
async fn replace_schema_refuses_a_comparison_that_no_longer_holds() {
    let (c, saved) = imported_table(r#"[{"name":"id","type":"bigint"}]"#, r#"[{"name":"id","type":"bigint"},{"name":"pays","type":"string"}]"#).await;
    let err = c.replace_schema("P", "ref_pays", &VarSources::default(), "ancien-jeton").await.unwrap_err();
    assert_eq!(err.to_string(), schema_moved());
    assert!(written(&saved).is_none(), "écrit sur une comparaison périmée");
}

/// A schema that already says what the table says is not written again.
#[tokio::test]
async fn replace_schema_leaves_an_identical_schema_alone() {
    let (c, saved) = imported_table(r#"[{"name":"id","type":"bigint"}]"#, r#"[{"name":"ID","type":"BIGINT"}]"#).await;
    let src = VarSources::default();
    let r = c.preview_schema("P", "ref_pays", &src).await.unwrap();
    assert!(r.identical, "r = {r:?}");
    c.replace_schema("P", "ref_pays", &src, &r.token).await.unwrap();
    assert!(written(&saved).is_none(), "un schéma identique a été réécrit");
}

// schemadiff_test.go: one dataset's schema on two instances.

fn cols(pairs: &[&str]) -> Vec<DatasetColumn> {
    pairs
        .iter()
        .map(|p| {
            let (name, ty) = p.split_once(':').unwrap();
            DatasetColumn { name: name.into(), r#type: ty.into(), ..Default::default() }
        })
        .collect()
}

fn settings(columns: Vec<DatasetColumn>) -> DatasetSettings {
    DatasetSettings { columns, ..Default::default() }
}

fn on(connection: &str, columns: Vec<DatasetColumn>) -> DatasetSettings {
    let field = |key: &str, value: &str| DatasetField { key: key.into(), value: value.into(), ..Default::default() };
    DatasetSettings { r#type: "Snowflake".into(), storage: vec![field("connection", connection), field("table", "T")], ..settings(columns) }
}

/// Compared by name, which is what makes a moved column a moved column rather
/// than one added and one removed.
#[test]
fn schema_diff_reads_by_name_and_not_by_position() {
    let a = settings(cols(&["client_id:bigint", "email:string", "segment:string"]));
    let b = settings(cols(&["client_id:bigint", "segment:string", "montant:double"]));
    let d = diff_schemas("clients", &a, &b, "prod");
    let col = |name: &str| d.columns.iter().find(|c| c.name == name).unwrap();
    let c = col("client_id");
    assert!(c.kind == " " && !c.moved, "client_id = {c:?}, attendait identique et à sa place");
    let c = col("email");
    assert!(c.kind == "+" && c.there_pos == 0, "email = {c:?}, attendait seulement ici");
    // Third here, second over there: la même colonne, ailleurs — et c'est un
    // écart, pas un détail.
    let c = col("segment");
    assert!(c.kind == " " && c.moved && c.here_pos == 3 && c.there_pos == 2, "segment = {c:?}, attendait déplacée");
    let c = col("montant");
    assert!(c.kind == "-" && c.here_pos == 0, "montant = {c:?}, attendait seulement là-bas");
    assert!(!d.identical);
}

/// A type change is one row that says so, not a removal and an addition.
#[test]
fn schema_diff_says_when_a_type_changed() {
    let d = diff_schemas("ventes", &settings(cols(&["montant:double"])), &settings(cols(&["montant:string"])), "prod");
    assert_eq!(d.columns.len(), 1, "colonnes = {:?}", d.columns);
    let c = &d.columns[0];
    assert!(c.kind == "~" && c.here_type == "double" && c.there_type == "string", "montant = {c:?}");
    let s = d.summary("dev", "prod");
    assert!(s.contains("1 de type différent"), "résumé = {s:?}");
}

/// Two schemas that match on everything, including the table they point at.
#[test]
fn schema_diff_is_identical_when_nothing_differs() {
    let c = cols(&["a:string", "b:bigint"]);
    let d = diff_schemas("t", &on("snow", c.clone()), &on("snow", c), "prod");
    assert!(d.identical, "identique = false : {d:?}");
    let s = d.summary("dev", "prod");
    assert!(s.contains("mêmes colonnes"), "résumé = {s:?}");
}

/// Same columns, another table: a schema that matches on a table that is not
/// the same table is not a match.
#[test]
fn schema_diff_catches_a_different_address() {
    let c = cols(&["a:string"]);
    let d = diff_schemas("t", &on("snow_prod", c.clone()), &on("snow_rec", c), "prod");
    assert!(!d.identical, "identique alors que l'adresse diffère");
    assert_ne!(d.here_address, d.there_address);
}

/// A dataset that has never been built declares nothing, which is not the same
/// fact as a schema that lost its columns.
#[test]
fn schema_diff_says_when_a_side_declares_nothing() {
    let d = diff_schemas("t", &settings(cols(&["a:string"])), &DatasetSettings::default(), "prod");
    assert!(d.note.contains("prod") && d.note.contains("construit"), "note = {:?}", d.note);
}

// recipeinputs_test.go: a recipe's inputs edited.

fn two_inputs() -> Obj {
    serde_json::from_str(
        r#"{"name":"compute_x","type":"sql_query","unknownField":42,
         "inputs":{"main":{"items":[{"ref":"a","deps":[{"func":"equals"}],"appendMode":false},{"ref":"b","deps":[]}]}},
         "outputs":{"main":{"items":[{"ref":"x","appendMode":false}]}}}"#,
    )
    .unwrap()
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// An input added takes the shape of the ones already there, with its own
/// (empty) dependencies; one removed goes; everything else is left as read.
#[test]
fn edit_recipe_inputs_adds_and_removes() {
    let mut r = two_inputs();
    assert!(edit_recipe_inputs(&mut r, &names(&["c"]), &names(&["b"])).unwrap());
    assert_eq!(recipe_inputs(&r), ["a", "c"]);
    let c = &r["inputs"]["main"]["items"][1];
    assert!(c["deps"].as_array().is_some_and(Vec::is_empty) && c["appendMode"] == false, "nouvelle entrée = {c}");
    assert_eq!(r["unknownField"], 42, "un champ inconnu a été perdu");
}

#[test]
fn edit_recipe_inputs_refuses() {
    assert!(edit_recipe_inputs(&mut two_inputs(), &[], &names(&["a", "b"])).is_err(), "une recipe sans entrée a été acceptée");
    assert!(edit_recipe_inputs(&mut two_inputs(), &names(&["x"]), &[]).is_err(), "sa propre sortie acceptée en entrée");
    assert!(!edit_recipe_inputs(&mut two_inputs(), &names(&["a"]), &names(&["zz"])).unwrap(), "rien à changer");
}

// The Rust's own cases before the port.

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
