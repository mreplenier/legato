//! delete_test.go, ported (its zone cases are in `zones`): a deletion planned
//! on the flow, then carried out recipes first.

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;

use super::*;
use crate::dss::fake::{REMOVAL_DATASETS, REMOVAL_FLOW, body, client, client_q};

/// `deleteServer`: the removal flow, and every DELETE kept as "path?query".
async fn delete_server() -> (Client, Arc<Mutex<Vec<String>>>) {
    let deleted = Arc::new(Mutex::new(Vec::new()));
    let seen = deleted.clone();
    let c = client_q(Arc::new(move |m, path, q, _| {
        if *m == Method::DELETE {
            let query: Vec<String> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
            seen.lock().unwrap().push(format!("{path}?{}", query.join("&")));
            return body("{}");
        }
        if path.ends_with("/flow/graph/") {
            body(REMOVAL_FLOW)
        } else if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/datasets/") {
            body(REMOVAL_DATASETS)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    (c, deleted)
}

fn names(items: &[RemovalItem]) -> String {
    items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(",")
}

fn refs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Deleting a dataset is never only that: the recipe that writes it would be
/// left with no output, which DSS cannot open — so the plan pulls it in and
/// says why.
#[tokio::test]
async fn plan_pulls_in_the_recipe_that_would_write_nothing() {
    let (c, _) = delete_server().await;
    let plan = c.plan_removal("P", &refs(&["scores"])).await.unwrap();
    assert_eq!(names(&plan.objects), "compute_scores,scores", "la recipe puis le dataset");
    assert!(!plan.objects[0].why.is_empty(), "la recipe ajoutée n'explique pas pourquoi elle est là");
    assert!(plan.objects[1].why.is_empty(), "le dataset demandé a une justification, alors qu'il a été demandé");
    // And the recipe reading it is listed, not deleted.
    assert!(plan.breaks.len() == 1 && plan.breaks[0].name == "compute_rapport", "casse = {:?}", plan.breaks);
    assert_eq!(plan.breaks[0].reads, ["scores"]);
}

/// The data question is only asked where it can be answered without destroying
/// something this project does not own.
#[tokio::test]
async fn plan_offers_to_drop_only_managed_data() {
    let (c, _) = delete_server().await;
    let managed = c.plan_removal("P", &refs(&["scores"])).await.unwrap();
    assert_eq!(managed.data, ["AN.DKU.SCORES"]);
    // clients only reads a table someone else owns. Nothing here may drop it.
    let source = c.plan_removal("P", &refs(&["clients"])).await.unwrap();
    assert!(source.data.is_empty(), "données = {:?}, aucune proposition sur une table non managée", source.data);
    assert!(!source.objects[0].managed, "clients est annoncé comme managed");
}

/// Deleting a recipe on its own leaves its output with nothing writing it.
/// That is allowed — the data is still there — and it is said.
#[tokio::test]
async fn plan_reports_what_is_left_orphaned() {
    let (c, _) = delete_server().await;
    let plan = c.plan_removal("P", &refs(&["compute_scores"])).await.unwrap();
    assert_eq!(names(&plan.objects), "compute_scores", "la recipe seule");
    assert_eq!(plan.orphans, ["scores"]);
}

#[tokio::test]
async fn plan_refuses_what_it_cannot_delete() {
    let (c, _) = delete_server().await;
    assert!(c.plan_removal("P", &refs(&["inexistant"])).await.is_err(), "un objet absent du flow a été accepté");
    assert!(c.plan_removal("P", &[]).await.is_err(), "une suppression vide a été acceptée");
}

/// The order is the whole of the execution's correctness: a dataset deleted
/// before the recipe that writes it leaves that recipe broken in between.
#[tokio::test]
async fn remove_deletes_recipes_before_datasets() {
    let (c, deleted) = delete_server().await;
    let plan = c.plan_removal("P", &refs(&["scores"])).await.unwrap();
    let (done, res) = c.remove("P", &plan.objects, true).await;
    res.unwrap();
    assert_eq!(done, ["compute_scores", "scores"]);
    let d = deleted.lock().unwrap().clone();
    assert_eq!(d.len(), 2, "appels = {d:?}");
    assert!(d[0].contains("/recipes/compute_scores"), "premier appel = {:?}", d[0]);
    assert!(d[1].contains("/datasets/scores") && d[1].contains("dropData=true"), "second appel = {:?}", d[1]);
}

/// Asking to drop the data of a dataset this project only reads is refused by
/// the execution, not only by the panel: a request can arrive without one.
#[tokio::test]
async fn remove_never_drops_data_it_does_not_own() {
    let (c, deleted) = delete_server().await;
    let item = RemovalItem { r#ref: "clients".into(), name: "clients".into(), kind: "dataset".into(), managed: false, ..Default::default() };
    c.remove("P", &[item], true).await.1.unwrap();
    let d = deleted.lock().unwrap().clone();
    assert_eq!(d.len(), 1, "appels = {d:?}");
    assert!(!d[0].contains("dropData"), "dropData envoyé sur une table non managée: {:?}", d[0]);
}

/// An object someone else has already deleted is the state that was wanted.
#[tokio::test]
async fn remove_treats_already_gone_as_done() {
    let c = client(Arc::new(|_, _, _| (StatusCode::NOT_FOUND, r#"{"message":"not found"}"#).into_response())).await;
    let item = RemovalItem { name: "parti".into(), kind: "dataset".into(), ..Default::default() };
    let (done, res) = c.remove("P", &[item], false).await;
    res.unwrap();
    assert_eq!(done.len(), 1, "supprimés = {done:?}");
}
