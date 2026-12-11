//! create_test.go and elsewhere_test.go, ported: a dataset created by copying
//! a neighbour on its connection, a recipe wired then given its code, and a
//! derivation creating its output first.

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;

use super::*;
use crate::dss::projects::RecipeAndPayload;
use crate::dss::fake::{PROJECT_DATASETS, body, client};

/// What a creation server saw: each request as "METHOD path", the bodies
/// posted, and the payload of the recipe saved.
#[derive(Default)]
struct Seen {
    paths: Vec<String>,
    posted: Vec<Value>,
    payload: String,
}

/// `creationServer`: the listing a creation copies from, the POST itself, the
/// read-back, and the recipe endpoints.
async fn creation_server() -> (Client, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let s = seen.clone();
    let c = client(Arc::new(move |m, path, raw| {
        let mut s = s.lock().unwrap();
        s.paths.push(format!("{m} {path}"));
        if *m == Method::POST {
            s.posted.push(serde_json::from_str(raw).expect("corps du POST illisible"));
            body(r#"{"name":"compute_clients_prepared"}"#)
        } else if *m == Method::PUT {
            s.payload = serde_json::from_str::<RecipeAndPayload>(raw).map(|rp| rp.payload).unwrap_or_default();
            body("{}")
        } else if path.contains("/recipes/") {
            body(r#"{"recipe":{"name":"compute_clients_prepared","type":"sql_query","optionalDependencies":false},"payload":""}"#)
        } else if path.ends_with("/datasets/") {
            body(PROJECT_DATASETS)
        } else {
            // One dataset, read back after its creation.
            body(
                r#"{"name":"clients_prepared","type":"Snowflake","managed":true,
                  "params":{"connection":"snowflake_prod","catalog":"ANALYTICS","schema":"DKU","table":"CLIENTS_PREPARED"}}"#,
            )
        }
    }))
    .await;
    (c, seen)
}

fn field(key: &str, value: &str) -> DatasetField {
    DatasetField { key: key.into(), value: value.into(), ..Default::default() }
}

fn new_dataset(name: &str, managed: bool, storage: &[(&str, &str)]) -> NewDataset {
    NewDataset { name: name.into(), managed, storage: storage.iter().map(|(k, v)| field(k, v)).collect(), ..Default::default() }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// `refsOf`: the refs of a role's main items.
fn refs_of(role: &Value) -> String {
    role["main"]["items"].as_array().into_iter().flatten().map(|it| it["ref"].as_str().unwrap_or("")).collect::<Vec<_>>().join(",")
}

fn posts(seen: &Seen) -> Vec<&String> {
    seen.paths.iter().filter(|p| p.starts_with("POST ")).collect()
}

/// The rule the file rests on: a new dataset is a dataset that already works on
/// that connection, with its identity and its data taken out.
#[tokio::test]
async fn create_dataset_copies_a_neighbour_on_the_same_connection() {
    let (c, seen) = creation_server().await;
    let input = new_dataset(
        "clients_prepared",
        true,
        &[("connection", "snowflake_prod"), ("catalog", "ANALYTICS"), ("schema", "DKU"), ("table", "CLIENTS_PREPARED")],
    );
    c.create_dataset("P", &input).await.unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.posted.len(), 1, "{:?}", seen.paths);
    let def = &seen.posted[0];
    assert_eq!(def["type"], "Snowflake", "celui du voisin copié");
    assert!(def["name"] == "clients_prepared" && def["projectKey"] == "P" && def["managed"] == true, "identité = {def}");
    let params = &def["params"];
    assert!(params["table"] == "CLIENTS_PREPARED" && params["schema"] == "DKU" && params["catalog"] == "ANALYTICS", "adresse = {params}");
    // The flag that is not an address, and that nobody typed, came along for
    // the ride — which is the entire point of copying rather than building.
    assert_eq!(params["mode"], "table", "celui du voisin");
    assert_eq!(def["flowOptions"]["virtualizable"], false, "flowOptions = {}", def["flowOptions"]);
}

/// What must not be copied: the neighbour's identity, its history, and above
/// all its data.
#[tokio::test]
async fn create_dataset_leaves_the_neighbours_identity_behind() {
    let (c, seen) = creation_server().await;
    c.create_dataset("P", &new_dataset("clients_prepared", true, &[("connection", "snowflake_prod"), ("table", "X")])).await.unwrap();
    let def = seen.lock().unwrap().posted[0].clone();
    for gone in ["shortDesc", "tags", "versionTag", "metrics"] {
        assert!(def.get(gone).is_none(), "{gone} a été recopié du voisin");
    }
    assert!(def["schema"]["columns"].as_array().is_none_or(Vec::is_empty), "schema = {}, attendait vide", def["schema"]);
    assert!(def["partitioning"]["dimensions"].as_array().is_none_or(Vec::is_empty), "partitioning = {}", def["partitioning"]);
}

/// A connection this project has never used has no neighbour to copy. Rather
/// than posting a definition made up field by field, the creation says so.
#[tokio::test]
async fn create_dataset_refuses_to_invent_a_definition() {
    let (c, seen) = creation_server().await;
    let res = c.create_dataset("P", &new_dataset("ailleurs", false, &[("connection", "bigquery_lab")])).await;
    assert!(res.is_err(), "création acceptée sans rien à copier ni adresse");
    assert!(seen.lock().unwrap().posted.is_empty(), "une définition inventée a été postée");
}

#[tokio::test]
async fn create_dataset_refuses_an_impossible_name() {
    let (c, _) = creation_server().await;
    assert!(c.create_dataset("P", &new_dataset("mes clients", false, &[])).await.is_err(), "un nom avec une espace a été accepté");
}

#[tokio::test]
async fn create_recipe_wires_it_then_writes_its_code() {
    let (c, seen) = creation_server().await;
    let input = NewRecipe {
        name: "compute_clients_prepared".into(),
        r#type: "sql_query".into(),
        inputs: strings(&["clients", "contrats"]),
        outputs: strings(&["clients_prepared"]),
        payload: "SELECT 1".into(),
    };
    assert_eq!(c.create_recipe("P", &input).await.unwrap(), "compute_clients_prepared");
    let seen = seen.lock().unwrap();
    let proto = &seen.posted[0]["recipePrototype"];
    assert!(proto["type"] == "sql_query" && proto["projectKey"] == "P", "prototype = {proto}");
    assert_eq!(refs_of(&proto["inputs"]), "clients,contrats");
    assert_eq!(refs_of(&proto["outputs"]), "clients_prepared");
    // The code goes through the ordinary save, on a read of the recipe DSS has
    // just created — not in the creation body.
    assert_eq!(seen.payload, "SELECT 1", "payload écrit");
    let last = seen.paths.last().unwrap();
    assert!(last.starts_with("PUT "), "dernier appel = {last:?}, attendait la sauvegarde du code");
}

/// The output exists before the recipe that writes it: DSS refuses a recipe
/// pointing at nothing, while a dataset nobody writes is merely empty.
#[tokio::test]
async fn create_derivation_creates_the_output_first() {
    let (c, seen) = creation_server().await;
    let input = NewDerivation {
        inputs: strings(&["clients"]),
        output: new_dataset("clients_prepared", false, &[("connection", "snowflake_prod"), ("table", "CLIENTS_PREPARED")]),
        recipe_type: "sql_query".into(),
        payload: "SELECT 1".into(),
        ..Default::default()
    };
    let (out, recipe, res) = c.create_derivation("P", &input).await;
    res.unwrap();
    assert!(out == "clients_prepared" && recipe == "compute_clients_prepared", "créé {out:?} et {recipe:?}");
    let seen = seen.lock().unwrap();
    let order = posts(&seen);
    assert!(order.len() == 2 && order[0].ends_with("/datasets/") && order[1].ends_with("/recipes/"), "ordre des créations = {order:?}");
    // And the output is managed whatever the caller said: it is about to be
    // written by a recipe, which is what managed means.
    assert_eq!(seen.posted[0]["managed"], true, "la sortie n'est pas managed");
}

/// Writing into a dataset that already exists: nothing about the output is
/// created, and nothing about it is written either.
#[tokio::test]
async fn create_derivation_can_write_into_an_existing_output() {
    let (c, seen) = creation_server().await;
    let input = NewDerivation {
        inputs: strings(&["clients"]),
        output: new_dataset("clients_prepared", false, &[("table", "AUTRE")]),
        recipe_type: "sql_query".into(),
        payload: "SELECT 1".into(),
        reuse_output: true,
        ..Default::default()
    };
    let (out, recipe, res) = c.create_derivation("P", &input).await;
    res.unwrap();
    assert!(out == "clients_prepared" && recipe == "compute_clients_prepared", "créé {out:?} et {recipe:?}");
    let seen = seen.lock().unwrap();
    let posted = posts(&seen);
    assert!(posted.len() == 1 && posted[0].ends_with("/recipes/"), "POST = {posted:?}, attendait la recipe seule");
    for p in seen.paths.iter().filter(|p| p.starts_with("PUT ") && p.contains("/datasets/")) {
        panic!("le dataset existant a été réécrit: {p:?}");
    }
}

fn not_found() -> axum::response::Response {
    (StatusCode::NOT_FOUND, r#"{"message":"not found"}"#).into_response()
}

/// A name that is not there is refused rather than quietly created: the panel
/// said « existing ».
#[tokio::test]
async fn create_derivation_refuses_a_missing_existing_output() {
    let c = client(Arc::new(|_, _, _| not_found())).await;
    let input = NewDerivation {
        inputs: strings(&["clients"]),
        output: new_dataset("jamais_vu", false, &[]),
        recipe_type: "sql_query".into(),
        reuse_output: true,
        ..Default::default()
    };
    let err = c.create_derivation("P", &input).await.2.expect_err("une sortie inexistante a été acceptée comme existante");
    assert!(err.to_string().contains("jamais_vu"), "message = {err}");
}

#[tokio::test]
async fn output_exists_distinguishes_absent_from_broken() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/present") {
            body(r#"{"name":"present"}"#)
        } else if path.ends_with("/absent") {
            not_found()
        } else {
            (StatusCode::INTERNAL_SERVER_ERROR, r#"{"message":"boom"}"#).into_response()
        }
    }))
    .await;
    assert!(c.output_exists("P", "present").await.unwrap());
    assert!(!c.output_exists("P", "absent").await.unwrap());
    // An instance that will not answer is not the same as an absent dataset.
    assert!(c.output_exists("P", "cassé").await.is_err(), "une erreur d'instance a été lue comme une absence");
}

/// elsewhere_test.go: the first dataset of a project is proposed and created
/// from a dataset of another project on the same connection, cleaned of what
/// was that dataset's.
#[tokio::test]
async fn the_first_dataset_is_copied_from_another_project() {
    let posted = Arc::new(Mutex::new(Value::Null));
    let seen = posted.clone();
    let c = client(Arc::new(move |m, path, raw| match path {
        "/public/api/projects/" => body(r#"[{"projectKey":"NEW"},{"projectKey":"OLD"}]"#),
        "/public/api/projects/NEW/datasets/" if *m == Method::POST => {
            *seen.lock().unwrap() = serde_json::from_str(raw).unwrap();
            body("{}")
        }
        "/public/api/projects/NEW/datasets/" => body("[]"),
        "/public/api/projects/OLD/datasets/" => body(
            r#"[{"name":"clients","type":"Snowflake","managed":false,"tags":["x"],"secretField":7,
              "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"CLIENTS","mode":"table"},
              "schema":{"columns":[{"name":"id","type":"bigint"}]}}]"#,
        ),
        _ if path.starts_with("/public/api/projects/NEW/datasets/") => body(r#"{"name":"pays","type":"Snowflake","params":{"connection":"snow"}}"#),
        _ => not_found(),
    }))
    .await;
    let d = c.draft_dataset("NEW", "").await.unwrap();
    assert!(
        d.r#type == "Snowflake" && field_value(&d.storage, "connection") == "snow" && d.connections.len() == 1 && d.note.contains("OLD.clients"),
        "brouillon = {d:?}"
    );
    c.create_dataset("NEW", &new_dataset("pays", false, &[("connection", "snow"), ("schema", "DKU"), ("table", "PAYS")])).await.unwrap();
    let p = posted.lock().unwrap().clone();
    assert!(p["name"] == "pays" && p["projectKey"] == "NEW" && p["params"]["table"] == "PAYS" && p["secretField"] == 7, "définition envoyée = {p}");
    assert!(p.get("tags").is_none(), "les tags du modèle ont été recopiés");
    assert!(p["schema"]["columns"].as_array().is_some_and(Vec::is_empty), "le schéma du modèle a été recopié");
}
