//! diff_test.go, ported: two flows compared, and two recipes' lines.

use std::collections::HashMap;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::IntoResponse;

use super::*;
use crate::dss::fake::{body, client};

/// delete_test.go's flow: clients → compute_scores → scores →
/// compute_rapport → rapport, compute_rapport also reading quittances.
const REMOVAL_FLOW: &str = r#"{"nodes":{
 "clients":{"ref":"clients","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["compute_scores"]},
 "compute_scores":{"ref":"compute_scores","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["clients"],"successors":["scores"]},
 "scores":{"ref":"scores","type":"COMPUTABLE_DATASET","predecessors":["compute_scores"],"successors":["compute_rapport"]},
 "quittances":{"ref":"quittances","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["compute_rapport"]},
 "compute_rapport":{"ref":"compute_rapport","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["scores","quittances"],"successors":["rapport"]},
 "rapport":{"ref":"rapport","type":"COMPUTABLE_DATASET","predecessors":["compute_rapport"],"successors":[]}
}}"#;

const REMOVAL_DATASETS: &str = r#"[
 {"name":"clients","type":"PostgreSQL","managed":false,
  "params":{"connection":"pg_src","schema":"public","table":"clients"}},
 {"name":"scores","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"SCORES"}},
 {"name":"quittances","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"QUITTANCES"}},
 {"name":"rapport","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"RAPPORT"}}
]"#;

fn obj(r: &str, kind: &str) -> ObjectState {
    ObjectState { r#ref: r.into(), name: r.into(), kind: kind.into(), ..Default::default() }
}

fn snap(instance: &str, objects: Vec<ObjectState>) -> Snapshot {
    Snapshot { instance: instance.into(), project: "P".into(), objects: objects.into_iter().map(|o| (o.r#ref.clone(), o)).collect(), ..Default::default() }
}

fn verdicts(d: &FlowDiff) -> HashMap<String, DiffObject> {
    d.objects.iter().map(|o| (o.r#ref.clone(), o.clone())).collect()
}

fn cols(c: &[&str]) -> Vec<String> {
    c.iter().map(|s| s.to_string()).collect()
}

/// The four answers a comparison can give, and the counts that go on the pill.
#[test]
fn diff_separates_the_present_from_the_changed() {
    let here = snap("design", vec![
        ObjectState { columns: cols(&["id:bigint"]), ..obj("clients", "dataset") },
        obj("neuf", "dataset"),
        ObjectState { columns: cols(&["id:bigint", "score:double"]), ..obj("scores", "dataset") },
    ]);
    let there = snap("prod", vec![
        ObjectState { columns: cols(&["id:bigint"]), ..obj("clients", "dataset") },
        ObjectState { columns: cols(&["id:bigint"]), ..obj("scores", "dataset") },
        obj("vieux", "dataset"),
    ]);
    let d = diff_snapshots(&here, &there, DiffOptions::default());
    let got = verdicts(&d);
    assert_eq!(got["clients"].status, DIFF_SAME);
    assert_eq!(got["neuf"].status, DIFF_ONLY_HERE);
    assert_eq!(got["vieux"].status, DIFF_ONLY_THERE);
    assert_eq!(got["scores"].status, DIFF_CHANGED);
    assert_eq!(d.counts, DiffCounts { same: 1, only_here: 1, only_there: 1, changed: 1 });
    // Changed first: a diff is read as a list of things to do.
    assert_eq!(d.objects[0].status, DIFF_CHANGED);
    assert_eq!(d.objects.last().unwrap().status, DIFF_SAME);
}

/// Each difference says what it is, in the words someone would use about it.
#[test]
fn diff_says_what_differs() {
    let here = snap("design", vec![
        ObjectState { address: "snow:AN.DKU.KPI".into(), columns: cols(&["a:string", "b:int"]), producer: "compute_kpi".into(), ..obj("kpi", "dataset") },
        ObjectState { sub_type: "sql_query".into(), ..obj("compute_kpi", "recipe") },
    ]);
    let there = snap("prod", vec![
        ObjectState { address: "snow_rec:AN.DKU.KPI".into(), columns: cols(&["a:string"]), producer: "compute_kpi_v2".into(), ..obj("kpi", "dataset") },
        ObjectState { sub_type: "python".into(), ..obj("compute_kpi", "recipe") },
    ]);
    let got = verdicts(&diff_snapshots(&here, &there, DiffOptions::default()));
    let joined = got["kpi"].reasons.join(" | ");
    for want in ["adresse", "snow_rec", "écrit par compute_kpi ici", "schéma différent", "1 de plus ici"] {
        assert!(joined.contains(want), "{want:?} missing from the reasons: {joined}");
    }
    let r = got["compute_kpi"].reasons.join(" | ");
    assert!(r.contains("type sql_query ici, python sur prod"), "recipe type = {r:?}");
}

/// A dataset never built on one side declares no columns, and reporting that
/// as "every column has gone" would bury the differences that are real.
#[test]
fn diff_ignores_an_undeclared_schema() {
    let here = snap("design", vec![ObjectState { columns: cols(&["a:string", "b:int"]), ..obj("kpi", "dataset") }]);
    let there = snap("prod", vec![obj("kpi", "dataset")]);
    assert_eq!(verdicts(&diff_snapshots(&here, &there, DiffOptions::default()))["kpi"].status, DIFF_SAME, "same for lack of a declared schema opposite");
}

/// Two different kinds of object sharing a name have nothing else worth
/// comparing.
#[test]
fn diff_stops_at_a_different_kind() {
    let here = snap("design", vec![ObjectState { address: "a".into(), ..obj("x", "dataset") }]);
    let there = snap("prod", vec![ObjectState { sub_type: "python".into(), ..obj("x", "recipe") }]);
    let got = &verdicts(&diff_snapshots(&here, &there, DiffOptions::default()))["x"];
    assert!(got.status == DIFF_CHANGED && got.reasons.len() == 1, "x = {got:?}");
    assert!(got.reasons[0].contains("dataset ici, recipe là-bas"), "reason = {:?}", got.reasons[0]);
}

/// The snapshot reads what a comparison can see: the kind, the recipe type,
/// what writes what, the schema and the address.
#[tokio::test]
async fn snapshot_reads_the_flow_and_the_datasets() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(REMOVAL_FLOW)
        } else if path.ends_with("/datasets/") {
            body(REMOVAL_DATASETS)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let s = c.snapshot_flow("P").await.expect("snapshot");
    let scores = s.objects.get("scores").unwrap_or_else(|| panic!("objects = {:?}", s.objects.keys()));
    assert!(scores.kind == "dataset" && scores.producer == "compute_scores", "scores = {scores:?}");
    assert_eq!(scores.address, "snow:AN.DKU.SCORES");
    let recipe = &s.objects["compute_scores"];
    assert!(recipe.kind == "recipe" && recipe.sub_type == "sql_query", "compute_scores = {recipe:?}");
}

/// A dataset listing that cannot be read costs the schema and address, not
/// the whole answer.
#[tokio::test]
async fn snapshot_survives_an_unreadable_dataset_listing() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(REMOVAL_FLOW)
        } else {
            (StatusCode::FORBIDDEN, r#"{"message":"nope"}"#).into_response()
        }
    }))
    .await;
    let s = c.snapshot_flow("P").await.expect("snapshot");
    assert!(!s.objects.is_empty(), "no object despite a readable graph");
    assert_eq!(s.objects["scores"].address, "", "expected no address");
}

fn lines(n: usize, text: &str) -> Vec<String> {
    vec![text.to_string(); n]
}

/// The line comparison, and the folding that makes it readable: a change in
/// a long recipe should be a few lines to read, not the whole file.
#[test]
fn recipe_lines_are_compared_and_folded() {
    let a: Vec<String> = [lines(30, "identique"), cols(&["seulement ici"]), lines(30, "fin")].concat();
    let b: Vec<String> = [lines(30, "identique"), cols(&["seulement là-bas", "et ça aussi"]), lines(30, "fin")].concat();
    let got = diff_lines(&a, &b);
    let count = |k: &str| got.iter().filter(|l| l.kind == k).count();
    assert_eq!((count("+"), count("-")), (1, 2));
    assert_eq!(count("@"), 2, "one fold either side of the change");
    // Short enough to read: the context either side plus the change.
    assert!(got.len() <= 10, "{} lines shown for a change of three", got.len());
    for l in got.iter().filter(|l| l.kind == "@") {
        assert!(l.text.contains("28 lignes identiques"), "fold = {:?}", l.text);
    }
}

/// Each line says where it is in each of the two files — and where it is not.
#[test]
fn diff_lines_carry_both_sides_numbering() {
    let got: Vec<String> = diff_lines(&cols(&["un", "deux", "ajoutée ici", "trois"]), &cols(&["un", "deux", "trois", "et une de plus là-bas"]))
        .iter()
        .map(|l| format!("{}{}/{}", l.kind, l.here, l.there))
        .collect();
    assert_eq!(got.join(" "), " 1/1  2/2 +3/0  4/3 -0/4");
}

/// A folded run is not a line of either file, so it carries no number.
#[test]
fn folded_runs_are_not_numbered() {
    let a: Vec<String> = [lines(30, "identique"), cols(&["seulement ici"])].concat();
    for l in diff_lines(&a, &lines(30, "identique")).iter().filter(|l| l.kind == "@") {
        assert!(l.here == 0 && l.there == 0, "fold numbered {}/{}", l.here, l.there);
    }
}

#[tokio::test]
async fn identical_recipes_are_not_compared_line_by_line() {
    let c = client(Arc::new(|_, _, _| body(r#"{"recipe":{"name":"r","type":"sql_query"},"payload":"SELECT 1"}"#))).await;
    let d = compare_recipe(&c, &c, "P", "r").await.expect("compare");
    assert!(d.identical && d.lines.is_empty(), "diff = {d:?}");
}

/// The bulk pass: the code of every recipe, on both sides, in one go — and
/// the case it exists for, a query edited here and never deployed.
#[tokio::test]
async fn compare_code_finds_what_the_listings_cannot_see() {
    let payload = |code: &str| body(&format!(r#"{{"recipe":{{"name":"r","type":"sql_query"}},"payload":"{code}"}}"#));
    let here = client(Arc::new(move |_, path, _| if path.contains("/recipes/edite") { payload(r"SELECT a\nFROM t\nWHERE x > 1") } else { payload("SELECT 1") })).await;
    let there = client(Arc::new(move |_, path, _| {
        if path.contains("/recipes/edite") {
            payload(r"SELECT a\nFROM t")
        } else if path.contains("/recipes/illisible") {
            (StatusCode::INTERNAL_SERVER_ERROR, "boom").into_response()
        } else {
            payload("SELECT 1")
        }
    }))
    .await;
    let v = compare_code(&here, &there, "P", &cols(&["edite", "pareil", "illisible"])).await;
    let e = &v["edite"];
    assert!(e.differs && e.added == 1 && e.removed == 0, "edited recipe = {e:?}, expected one more line here");
    assert!(!v["pareil"].differs && v["pareil"].note.is_empty(), "identical recipe = {:?}", v["pareil"]);
    // Never silently identical: a code that could not be read is said so.
    assert!(!v["illisible"].differs && v["illisible"].note.contains("non lu"), "unreadable recipe = {:?}", v["illisible"]);
}

/// Folding the bulk pass into a comparison already made: a match becomes a
/// difference, the counts follow, and it moves up to where the differences are.
#[test]
fn add_code_diff_promotes_a_match_to_a_difference() {
    let mut d = FlowDiff {
        objects: vec![
            DiffObject { r#ref: "a_dataset".into(), kind: "dataset".into(), status: DIFF_ONLY_HERE.into(), ..Default::default() },
            DiffObject { r#ref: "z_recipe".into(), kind: "recipe".into(), status: DIFF_SAME.into(), ..Default::default() },
        ],
        counts: DiffCounts { same: 1, only_here: 1, ..Default::default() },
        ..Default::default()
    };
    add_code_diff(&mut d, &[("z_recipe".to_string(), CodeVerdict { differs: true, added: 4, removed: 2, ..Default::default() })].into_iter().collect());
    assert!(d.counts.same == 0 && d.counts.changed == 1, "counts = {:?}", d.counts);
    // Changed first, whatever the alphabet says.
    assert!(d.objects[0].r#ref == "z_recipe" && d.objects[0].status == DIFF_CHANGED, "order = {:?}", d.objects);
    assert!(d.objects[0].reasons.join(" ").contains("+4 ici, −2 là-bas"), "reason = {:?}", d.objects[0].reasons);
}

fn scenario(id: &str, active: bool, schedule: &[&str], steps: &[&str]) -> ObjectState {
    ObjectState {
        r#ref: scenario_ref(id),
        name: id.into(),
        kind: "scenario".into(),
        sub_type: "step_based".into(),
        active: Some(active),
        schedule: cols(schedule),
        steps: cols(steps),
        ..Default::default()
    }
}

fn reasons(a: &ObjectState, b: &ObjectState) -> Vec<String> {
    compare(a, b, "prod", DiffOptions::default())
}

/// The difference a deployment does not carry and that neither flow shows:
/// one instance that has quietly stopped building itself.
#[test]
fn a_scenario_switched_off_on_the_other_side_is_the_first_thing_said() {
    let r = reasons(&scenario("NUIT", true, &["Tous les jours à 02h00"], &["Construit x"]), &scenario("NUIT", false, &["Tous les jours à 02h00"], &["Construit x"]));
    assert_eq!(r, ["actif ici, désactivé sur prod"]);
}

#[test]
fn a_trigger_moved_is_reported_in_words() {
    let r = reasons(&scenario("NUIT", true, &["Tous les jours à 02h00"], &[]), &scenario("NUIT", true, &["Tous les jours à 05h00"], &[]));
    assert!(r.len() == 1 && r[0].contains("02h00") && r[0].contains("05h00"), "reasons = {r:?}, want both hours named");
}

/// A step that changed in place names its number.
#[test]
fn a_step_that_changed_in_place_names_its_number() {
    let r = reasons(&scenario("NUIT", true, &[], &["Construit x", "Envoie un rapport"]), &scenario("NUIT", true, &[], &["Construit x", "Étape exec_sql"]));
    assert!(r.len() == 1 && r[0].contains("étape 2"), "reasons = {r:?}, want step 2 named");
}

#[test]
fn an_extra_step_is_counted() {
    let r = reasons(&scenario("NUIT", true, &[], &["Construit x"]), &scenario("NUIT", true, &[], &["Construit x", "Étape exec_sql"]));
    assert!(r.len() == 1 && r[0].contains("1 étapes ici, 2 sur prod"), "reasons = {r:?}, want the counts");
}

/// Two identical scenarios are identical.
#[test]
fn two_identical_scenarios_differ_in_nothing() {
    let a = scenario("NUIT", true, &["Tous les jours à 02h00"], &["Construit x"]);
    assert!(reasons(&a, &a).is_empty());
}

/// A dataset has no active flag, and the scenario comparison must not run
/// over one.
#[test]
fn a_dataset_is_not_compared_as_a_scenario() {
    let a = ObjectState { sub_type: "Snowflake".into(), ..obj("clients", "dataset") };
    assert!(reasons(&a, &a.clone()).is_empty());
}

/// A real instance's flow graph carries no recipe type; the snapshot takes it
/// from the recipe listing, and says when that listing could not be read.
#[tokio::test]
async fn snapshot_types_recipes_from_the_listing() {
    let untyped = REMOVAL_FLOW.replace(r#""recipeType":"sql_query","#, "");
    let serve = |status: StatusCode| {
        let untyped = untyped.clone();
        client(Arc::new(move |_, path, _| {
            if path.ends_with("/flow/zones/") {
                body("[]")
            } else if path.ends_with("/flow/graph/") {
                body(&untyped)
            } else if path.ends_with("/recipes/") && status == StatusCode::OK {
                body(r#"[{"name":"compute_scores","type":"python"}]"#)
            } else if path.ends_with("/recipes/") {
                (status, r#"{"message":"nope"}"#).into_response()
            } else {
                body("[]")
            }
        }))
    };
    let s = serve(StatusCode::OK).await.snapshot_flow("P").await.unwrap();
    assert!(s.objects["compute_scores"].sub_type == "python" && s.types_unread.is_empty(), "type = {:?}, unread = {:?}", s.objects["compute_scores"].sub_type, s.types_unread);
    let s = serve(StatusCode::FORBIDDEN).await.snapshot_flow("P").await.unwrap();
    assert!(!s.types_unread.is_empty(), "an unreadable recipe listing was not said");
}
