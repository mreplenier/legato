//! coltrace_test.go and collineage_test.go, ported: a column's trail across
//! recipes, and a whole dataset's lineage, over a fake DSS.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use serde_json::json;

use super::*;
use crate::dss::fake::{body, client};
use crate::dss::projects::RecipeAndPayload;
use crate::model::Graph;

/// Three steps, where the column is renamed once and aggregated once:
/// clients.client_id → compute_a → a.cid → compute_b → b.nb_clients.
const TRACE_FLOW: &str = r#"{"nodes":{
 "clients":{"ref":"clients","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["compute_a"]},
 "compute_a":{"ref":"compute_a","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["clients"],"successors":["a"]},
 "a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":["compute_a"],"successors":["compute_b"]},
 "compute_b":{"ref":"compute_b","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["a"],"successors":["b"]},
 "b":{"ref":"b","type":"COMPUTABLE_DATASET","predecessors":["compute_b"],"successors":[]}
}}"#;

const TRACE_DATASETS: &str = r#"[
 {"name":"clients","type":"Snowflake","params":{"connection":"snow","schema":"DKU","table":"CLIENTS"}},
 {"name":"a","type":"Snowflake","params":{"connection":"snow","schema":"DKU","table":"A"}},
 {"name":"b","type":"Snowflake","params":{"connection":"snow","schema":"DKU","table":"B"}}
]"#;

/// The same three steps with declared schemas: a carries a column nothing
/// downstream reads, and clients one nothing upstream writes.
const LINEAGE_DATASETS: &str = r#"[
 {"name":"clients","type":"Snowflake","params":{"connection":"snow","schema":"DKU","table":"CLIENTS"},
  "schema":{"columns":[{"name":"client_id","type":"bigint"},{"name":"nom","type":"string"},{"name":"ville","type":"string"}]}},
 {"name":"a","type":"Snowflake","params":{"connection":"snow","schema":"DKU","table":"A"},
  "schema":{"columns":[{"name":"cid","type":"bigint"},{"name":"nom","type":"string"},{"name":"charge_le","type":"date"}]}},
 {"name":"b","type":"Snowflake","params":{"connection":"snow","schema":"DKU","table":"B"},
  "schema":{"columns":[{"name":"nb_clients","type":"bigint"}]}}
]"#;

fn recipe(name: &str, payload: &str) -> axum::response::Response {
    body(&json!({"recipe": {"name": name, "type": "sql_query"}, "payload": payload}).to_string())
}

/// A client over `flow` and `datasets`, its recipes answered by name, and
/// the flow's graph.
async fn traced(flow: &'static str, datasets: String, payloads: HashMap<&'static str, String>) -> (Client, Graph) {
    let c = client(Arc::new(move |_, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(flow)
        } else if path.ends_with("/datasets/") {
            body(&datasets)
        } else if path.contains("/recipes/") {
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            match payloads.get(name) {
                Some(p) => recipe(name, p),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let g = c.flow_graph("P").await.expect("flow graph");
    (c, g)
}

/// `traceClient` / `traceClientWith`.
async fn trace_client(datasets: &str, payloads: &[(&'static str, &str)]) -> (Client, Graph) {
    traced(TRACE_FLOW, datasets.into(), payloads.iter().map(|(k, v)| (*k, v.to_string())).collect()).await
}

/// Two inputs joined into one output, which is where a star stops being
/// obvious: the column passed through, and which side it came from is not
/// in the query.
const JOIN_FLOW: &str = r#"{"nodes":{
 "clients":{"ref":"clients","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["jointure"]},
 "contrats":{"ref":"contrats","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["jointure"]},
 "jointure":{"ref":"jointure","type":"RUNNABLE_RECIPE","recipeType":"sql_query",
   "predecessors":["clients","contrats"],"successors":["a"]},
 "a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":["jointure"],"successors":[]}
}}"#;

/// `joinDatasets`, with declared schemas: `email` only on clients, `montant`
/// only on contrats, `client_id` on both.
fn join_datasets(with_schema: bool) -> String {
    let schema = |cols: &[&str]| {
        if !with_schema {
            return String::new();
        }
        let cols: Vec<String> = cols.iter().map(|c| format!(r#"{{"name":"{c}","type":"string"}}"#)).collect();
        format!(r#","schema":{{"columns":[{}]}}"#, cols.join(","))
    };
    format!(
        r#"[
 {{"name":"clients","type":"Snowflake","params":{{"connection":"snow","schema":"DKU","table":"CLIENTS"}}{}}},
 {{"name":"contrats","type":"Snowflake","params":{{"connection":"snow","schema":"DKU","table":"CONTRATS"}}{}}},
 {{"name":"a","type":"Snowflake","params":{{"connection":"snow","schema":"DKU","table":"A"}}{}}}
]"#,
        schema(&["client_id", "email"]),
        schema(&["client_id", "montant"]),
        schema(&["client_id", "email", "montant"])
    )
}

async fn join_client(sql: &str, with_schema: bool) -> (Client, Graph) {
    traced(JOIN_FLOW, join_datasets(with_schema), [("jointure", sql.to_string())].into_iter().collect()).await
}

async fn trace(c: &Client, g: &Graph, dataset: &str, column: &str) -> ColumnTrail {
    c.trace_column("P", g, dataset, column).await.expect("trace")
}

fn steps(tr: &ColumnTrail) -> String {
    tr.steps.iter().map(|s| format!("{}.{} → {}.{}{}\n", s.from_dataset, s.from_column, s.to_dataset, s.to_column, if s.derived { " (calculé)" } else { "" })).collect()
}

const A_B: [(&str, &str); 2] = [("compute_a", r#"SELECT client_id AS cid FROM "DKU"."CLIENTS""#), ("compute_b", r#"SELECT COUNT(cid) AS nb_clients FROM "DKU"."A""#)];

/// The case the whole feature exists for: a rename that the old
/// name-following lineage stopped at.
#[tokio::test]
async fn trace_follows_a_rename_across_two_recipes() {
    let (c, g) = trace_client(TRACE_DATASETS, &A_B).await;
    let tr = trace(&c, &g, "b", "nb_clients").await;
    assert_eq!(steps(&tr), "a.cid → b.nb_clients (calculé)\nclients.client_id → a.cid\n");
    // Everything it passed through is lit, recipes included.
    for r in ["clients", "compute_a", "a", "compute_b", "b"] {
        assert!(tr.objects.iter().any(|o| o == r), "{r} not lit: {:?}", tr.objects);
    }
    assert!(tr.lost.is_empty(), "lost on the way: {:?}", tr.lost);
}

/// Downstream is the same question the other way, and the rename has to hold.
#[tokio::test]
async fn trace_follows_a_column_downstream() {
    let (c, g) = trace_client(TRACE_DATASETS, &A_B).await;
    assert_eq!(steps(&trace(&c, &g, "clients", "client_id").await), "clients.client_id → a.cid\na.cid → b.nb_clients (calculé)\n");
}

/// The join between the two vocabularies: the query names a table, the flow
/// names a dataset, and the dataset's own address is what links them.
#[tokio::test]
async fn trace_matches_tables_to_datasets() {
    let (c, g) = trace_client(TRACE_DATASETS, &[("compute_a", r#"SELECT k."client_id" AS cid FROM "ANALYTICS"."DKU"."CLIENTS" AS k"#), ("compute_b", r#"SELECT cid AS nb_clients FROM "DKU"."A""#)]).await;
    let got = steps(&trace(&c, &g, "a", "cid").await);
    assert!(got.contains("clients.client_id → a.cid"), "the alias of a qualified table was not tied to its dataset:\n{got}");
}

/// Where the link cannot be made, the trail stops and says where.
#[tokio::test]
async fn trace_says_where_it_loses_the_column() {
    let (c, g) = trace_client(TRACE_DATASETS, &[("compute_a", r#"SELECT autre_chose AS x FROM "DKU"."CLIENTS""#), ("compute_b", r#"SELECT cid AS nb_clients FROM "DKU"."A""#)]).await;
    let tr = trace(&c, &g, "a", "cid").await;
    assert!(!tr.lost.is_empty(), "the trail stops without saying where");
    assert!(tr.lost[0].reason.contains("ne produit pas de colonne de ce nom"), "reason = {:?}", tr.lost[0].reason);
}

/// A recipe that is not SQL is a wall, and it says so rather than looking
/// like the end of the trail.
#[tokio::test]
async fn trace_says_when_a_recipe_is_not_a_query() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(TRACE_FLOW)
        } else if path.ends_with("/datasets/") {
            body(TRACE_DATASETS)
        } else {
            body(r#"{"recipe":{"name":"compute_a","type":"python"},"payload":"import dataiku"}"#)
        }
    }))
    .await;
    let g = c.flow_graph("P").await.unwrap();
    let tr = trace(&c, &g, "a", "cid").await;
    assert!(!tr.lost.is_empty(), "a python script did not visibly stop the trail");
    assert!(tr.lost[0].reason.contains("python"), "reason = {:?}", tr.lost[0].reason);
}

/// A star passes names through, and the trail keeps going.
#[tokio::test]
async fn trace_follows_through_a_select_star() {
    let (c, g) = trace_client(TRACE_DATASETS, &[("compute_a", r#"SELECT * FROM "DKU"."CLIENTS""#), ("compute_b", r#"SELECT client_id AS nb_clients FROM "DKU"."A""#)]).await;
    let got = steps(&trace(&c, &g, "b", "nb_clients").await);
    assert!(got.contains("clients.client_id → a.client_id"), "the star did not let the name through:\n{got}");
}

/// A query that does not name its columns has not lost them: a star over a
/// join is not a dead end, and the schemas say which side carried it.
#[tokio::test]
async fn trace_goes_through_a_star_over_a_join() {
    let (c, g) = join_client(r#"SELECT * FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, true).await;
    let tr = trace(&c, &g, "a", "email").await;
    assert!(tr.lost.is_empty(), "a star counted as a dead end: {:?}", tr.lost);
    let got = steps(&tr);
    assert!(got.contains("clients.email → a.email"), "the star did not bring the column back to its dataset:\n{got}");
    assert!(!got.contains("contrats"), "contrats does not declare email and is on the way:\n{got}");
}

/// A qualified star carries its own side and not what is joined to it.
#[tokio::test]
async fn trace_follows_a_qualified_star_to_its_own_side() {
    let (c, g) = join_client(r#"SELECT k.* FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, true).await;
    let tr = trace(&c, &g, "a", "client_id").await;
    assert!(tr.lost.is_empty(), "dead end on a qualified star: {:?}", tr.lost);
    let got = steps(&tr);
    assert!(got.contains("contrats.client_id → a.client_id") && !got.contains("clients."), "k.* brought back more than its side:\n{got}");
}

/// Nothing to narrow it with: the trail stops and says why.
#[tokio::test]
async fn trace_says_when_a_star_cannot_be_narrowed() {
    let (c, g) = join_client(r#"SELECT * FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, false).await;
    let tr = trace(&c, &g, "a", "email").await;
    assert!(tr.steps.is_empty(), "a star not settled was followed:\n{}", steps(&tr));
    assert!(tr.lost.len() == 1 && tr.lost[0].reason.contains("aucun schéma déclaré"), "expected a dead end saying why: {:?}", tr.lost);
}

/// What a star carries downstream lands only where the output declares it.
#[tokio::test]
async fn a_star_lands_only_what_the_output_declares() {
    let (c, g) = trace_client(LINEAGE_DATASETS, &[("compute_a", r#"SELECT * FROM "DKU"."CLIENTS""#), ("compute_b", r#"SELECT COUNT(cid) AS nb_clients FROM "DKU"."A""#)]).await;
    let tr = trace(&c, &g, "clients", "ville").await;
    assert!(!steps(&tr).contains("a.ville"), "ville is not in a's schema and was put there:\n{}", steps(&tr));
    assert!(tr.lost.is_empty(), "a column a star did not land is not a dead end: {:?}", tr.lost);
    let got = steps(&trace(&c, &g, "clients", "nom").await);
    assert!(got.contains("clients.nom → a.nom"), "nom is declared by a and does not arrive:\n{got}");
}

/// A column the query names and the output's schema does not have is a
/// disagreement between the two, and is said rather than drawn.
#[tokio::test]
async fn a_named_column_missing_from_the_schema_is_an_impasse() {
    let (c, g) = trace_client(LINEAGE_DATASETS, &[("compute_a", r#"SELECT client_id AS cid, ville AS commune FROM "DKU"."CLIENTS""#)]).await;
    let tr = trace(&c, &g, "clients", "ville").await;
    assert!(!steps(&tr).contains("a.commune"), "commune is not declared by a and was put there:\n{}", steps(&tr));
    assert!(tr.lost.len() == 1 && tr.lost[0].reason.contains("schéma déclaré de a"), "expected a dead end naming the schema: {:?}", tr.lost);
}

/// Downstream, a qualified star carries only what it covers.
#[tokio::test]
async fn trace_down_through_a_qualified_star() {
    let (c, g) = join_client(r#"SELECT c.* FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, true).await;
    let got = steps(&trace(&c, &g, "contrats", "montant").await);
    assert!(!got.contains("→ a.montant"), "c.* does not carry contrats' columns:\n{got}");
}

/// A chain of recipes, each writing what the next one reads.
const CHAIN_FLOW: &str = r#"{"nodes":{
 "src":{"ref":"src","type":"COMPUTABLE_DATASET","successors":["r1"]},
 "r1":{"ref":"r1","type":"RUNNABLE_RECIPE","recipeType":"sql_query","predecessors":["src"],"successors":["mid"]},
 "mid":{"ref":"mid","type":"COMPUTABLE_DATASET","predecessors":["r1"],"successors":["r2","r3"]},
 "r2":{"ref":"r2","type":"RUNNABLE_RECIPE","recipeType":"sql_query","predecessors":["mid"],"successors":["out"]},
 "out":{"ref":"out","type":"COMPUTABLE_DATASET","predecessors":["r2"]},
 "r3":{"ref":"r3","type":"RUNNABLE_RECIPE","recipeType":"sql_query","predecessors":["mid"],"successors":["aussi"]},
 "aussi":{"ref":"aussi","type":"COMPUTABLE_DATASET","predecessors":["r3"]}
}}"#;

/// The recipes of a trail are read in one wave rather than one after the
/// other: on an instance across a VPN, that is the whole cost of the feature.
// Several threads: the fake answers with a blocking sleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn trace_reads_the_recipes_together() {
    let flight = Arc::new(Mutex::new((0usize, 0usize)));
    let f = flight.clone();
    let c = client(Arc::new(move |_, path, _| {
        if path.ends_with("/flow/zones/") || path.ends_with("/datasets/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(CHAIN_FLOW)
        } else if path.contains("/recipes/") {
            {
                let mut g = f.lock().unwrap();
                g.0 += 1;
                g.1 = g.1.max(g.0);
            }
            // Long enough that a sequential walk could not overlap two of
            // them by accident.
            std::thread::sleep(Duration::from_millis(40));
            f.lock().unwrap().0 -= 1;
            body(r#"{"recipe":{"name":"r","type":"sql_query"},"payload":"SELECT client_id FROM T"}"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let g = c.flow_graph("P").await.unwrap();
    trace(&c, &g, "mid", "client_id").await;
    let peak = flight.lock().unwrap().1;
    assert!(peak >= 2, "{peak} script read(s) at once: the neighbourhood's scripts must leave together");
}

/// `email` is declared by clients alone, so a bare `email` over a join of the
/// two cannot be anything else: that is a reading of the schemas, and the
/// hop says so.
#[tokio::test]
async fn trace_settles_a_bare_column_by_schema() {
    let (c, g) = join_client(r#"SELECT email, montant FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, true).await;
    let tr = trace(&c, &g, "a", "email").await;
    assert!(tr.lost.is_empty(), "dead end although the schemas settle it: {:?}", tr.lost);
    assert_eq!(steps(&tr), "clients.email → a.email\n");
    assert!(tr.steps[0].note.contains("seul clients la déclare"), "the reading by the schema is not said: {:?}", tr.steps[0].note);
}

/// Both declare it: both ways are shown and the hop says why.
#[tokio::test]
async fn trace_shows_both_sides_of_a_bare_column_both_declare() {
    let (c, g) = join_client(r#"SELECT client_id FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k USING (client_id)"#, true).await;
    let tr = trace(&c, &g, "a", "client_id").await;
    let got = steps(&tr);
    assert!(got.contains("clients.client_id → a.client_id") && got.contains("contrats.client_id → a.client_id"), "both sides should be shown:\n{got}");
    assert!(tr.steps.iter().all(|s| !s.note.is_empty()), "a step without a note: {:?}", tr.steps);
}

/// No schema to ask: the trail stops there and says which schema was missing.
#[tokio::test]
async fn trace_stops_on_a_bare_column_when_schemas_are_missing() {
    let (c, g) = join_client(r#"SELECT email FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, false).await;
    let tr = trace(&c, &g, "a", "email").await;
    assert!(tr.steps.is_empty(), "a step was invented: {:?}", tr.steps);
    assert!(!tr.lost.is_empty() && tr.lost[0].reason.contains("n'est pas déclaré"), "the dead end should say which schema is missing: {:?}", tr.lost);
}

/// And downstream: a bare name no schema can place may be the column
/// followed, so the recipe is reported rather than skipped.
#[tokio::test]
async fn trace_down_stops_on_an_ambiguous_bare_column() {
    let (c, g) = join_client(r#"SELECT email FROM "DKU"."CLIENTS" c JOIN "DKU"."CONTRATS" k ON c.client_id = k.client_id"#, false).await;
    let tr = trace(&c, &g, "clients", "email").await;
    assert!(tr.steps.is_empty(), "a step was invented: {:?}", tr.steps);
    assert!(!tr.lost.is_empty(), "the script reading the column was passed over");
}

/// A column born in a query is where its trail ends for a good reason, and it
/// is not listed as a reading that failed.
#[tokio::test]
async fn trace_says_a_column_is_born_where_nothing_is_read() {
    let (c, g) = trace_client(TRACE_DATASETS, &[A_B[0], ("compute_b", r#"SELECT COUNT(*) AS nb FROM "DKU"."A""#)]).await;
    let tr = trace(&c, &g, "b", "nb").await;
    assert!(tr.lost.len() == 1 && tr.lost[0].origin && tr.lost[0].reason.contains("COUNT(*)"), "end = {:?}", tr.lost);
}

const FUNCTION: [(&str, &str); 2] = [("compute_a", r#"SELECT client_id AS cid, nom AS libelle FROM "DKU"."CLIENTS""#), ("compute_b", r#"SELECT CONCAT(libelle, '-', CAST(cid AS VARCHAR)) AS code FROM "DKU"."A""#)];

/// A column that is a function of two: both are followed, and each hop
/// carries the expression and what kind of computation it is.
#[tokio::test]
async fn trace_follows_every_column_a_function_reads() {
    let (c, g) = trace_client(TRACE_DATASETS, &FUNCTION).await;
    let tr = trace(&c, &g, "b", "code").await;
    let got = steps(&tr);
    for want in ["a.libelle → b.code (calculé)", "a.cid → b.code (calculé)", "clients.client_id → a.cid", "clients.nom → a.libelle"] {
        assert!(got.contains(want), "missing {want:?}:\n{got}");
    }
    for s in tr.steps.iter().filter(|s| s.to_column == "code") {
        assert!(s.kind == "func" && s.expr.starts_with("CONCAT("), "step = {s:?}");
    }
}

/// Downstream, a column feeding a function is followed into the column the
/// function makes.
#[tokio::test]
async fn trace_follows_a_column_down_into_a_function() {
    let (c, g) = trace_client(TRACE_DATASETS, &FUNCTION).await;
    let got = steps(&trace(&c, &g, "clients", "nom").await);
    assert!(got.contains("a.libelle → b.code (calculé)"), "the function was not followed downstream:\n{got}");
}

/// The computation lives in the CTE; the card must show it, not the rename.
#[tokio::test]
async fn trace_shows_the_computation_of_a_cte() {
    let (c, g) = trace_client(TRACE_DATASETS, &[A_B[0], ("compute_b", r#"WITH base AS (SELECT COUNT(cid) AS n FROM "DKU"."A") SELECT n AS nb FROM base"#)]).await;
    let tr = trace(&c, &g, "b", "nb").await;
    let hop = tr.steps.iter().rev().find(|s| s.to_dataset == "b");
    assert!(hop.is_some_and(|h| h.expr == "COUNT(cid)" && h.kind == "agg" && h.derived), "step = {hop:?}");
}

/// What a function holds that could not be read is an impasse, said where it is.
#[tokio::test]
async fn trace_says_when_an_expression_holds_a_query_it_cannot_read() {
    let (c, g) = trace_client(TRACE_DATASETS, &[A_B[0], ("compute_b", r#"SELECT cid + (SELECT * FROM fx) AS v FROM "DKU"."A""#)]).await;
    let tr = trace(&c, &g, "b", "v").await;
    assert!(!tr.lost.is_empty() && tr.lost[0].reason.contains("sous-requête") && !tr.lost[0].origin, "dead end = {:?}", tr.lost);
    assert!(steps(&tr).contains("a.cid → b.v"), "the readable part was lost:\n{}", steps(&tr));
}

/// The column may belong to a table that is not one of the recipe's datasets:
/// the impasse names it instead of blaming the schemas that were read.
#[tokio::test]
async fn trace_names_the_table_a_bare_column_may_come_from() {
    let (c, g) = join_client(r#"SELECT zz FROM "DKU"."CLIENTS" c JOIN "OTHER"."AILLEURS" x ON c.client_id = x.client_id"#, true).await;
    let tr = trace(&c, &g, "a", "zz").await;
    assert!(!tr.lost.is_empty() && tr.lost[0].reason.contains("AILLEURS"), "the dead end does not name the table from elsewhere: {:?}", tr.lost);
}

/// Each hop says where its recipe writes the column, which is what the editor
/// opens the code on.
#[tokio::test]
async fn trace_locates_each_hop_in_its_recipe() {
    let (c, g) = trace_client(TRACE_DATASETS, &[("compute_a", "SELECT\n  client_id AS cid\nFROM \"DKU\".\"CLIENTS\""), A_B[1]]).await;
    let tr = trace(&c, &g, "b", "nb_clients").await;
    for s in &tr.steps {
        let site = s.site.as_ref().unwrap_or_else(|| panic!("step without a site: {s:?}"));
        if s.recipe == "compute_a" {
            assert!(site.text == "client_id AS cid" && site.line == 2, "site of compute_a = {site:?}");
        }
        if s.recipe == "compute_b" {
            assert_eq!(site.text, "COUNT(cid) AS nb_clients");
        }
    }
}

/// `countingTraceClient`: the three steps, counting the recipes read.
async fn counting() -> (Client, Graph, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let r = reads.clone();
    let c = client(Arc::new(move |m, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(TRACE_FLOW)
        } else if path.ends_with("/datasets/") {
            body(TRACE_DATASETS)
        } else if path.contains("/recipes/") && m == Method::GET {
            r.fetch_add(1, Ordering::SeqCst);
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            recipe(name, A_B.iter().find(|(k, _)| *k == name).map_or("", |(_, p)| p))
        } else if m == Method::PUT {
            body("{}")
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let g = c.flow_graph("P").await.unwrap();
    (c, g, reads)
}

#[tokio::test]
async fn a_second_trail_does_not_read_the_recipes_again() {
    let (c, g, reads) = counting().await;
    trace(&c, &g, "b", "nb_clients").await;
    let first = reads.load(Ordering::SeqCst);
    assert!(first > 0, "no script read");
    let tr = trace(&c, &g, "clients", "client_id").await;
    assert_eq!(reads.load(Ordering::SeqCst), first, "more reads for a second trail");
    // Kept with their sites, not only their queries.
    assert!(tr.steps.first().is_some_and(|s| s.site.is_some()), "the trail served from the cache lost its sites: {:?}", tr.steps);
}

#[tokio::test]
async fn a_write_to_the_project_makes_the_next_trail_read_again() {
    let (c, g, reads) = counting().await;
    trace(&c, &g, "b", "nb_clients").await;
    let first = reads.load(Ordering::SeqCst);
    c.save_recipe("P", "compute_a", &RecipeAndPayload::default()).await.expect("save");
    trace(&c, &g, "b", "nb_clients").await;
    assert_ne!(reads.load(Ordering::SeqCst), first, "the trail answered with a script read before the write");
}

#[tokio::test]
async fn a_reload_makes_the_next_trail_read_again() {
    let (c, g, reads) = counting().await;
    trace(&c, &g, "b", "nb_clients").await;
    let first = reads.load(Ordering::SeqCst);
    let _ = crate::dss::fresh(c.list_datasets("P")).await;
    trace(&c, &g, "b", "nb_clients").await;
    assert_ne!(reads.load(Ordering::SeqCst), first, "a reload did not forget the scripts read");
}

/// A recipe that cannot be read is crossed by name when a column of the same
/// name is declared on the other side, and the hop says it was not read.
#[tokio::test]
async fn an_unread_recipe_is_crossed_by_name() {
    let (c, g) = trace_client(LINEAGE_DATASETS, &[A_B[1]]).await;
    let tr = trace(&c, &g, "a", "nom").await;
    assert_eq!(steps(&tr), "clients.nom → a.nom\n");
    let s = &tr.steps[0];
    assert!(s.by_name && s.recipe == "compute_a" && s.note.contains('≈') && s.note.contains("illisible"), "the jump by name does not say so: {s:?}");
    assert!(tr.lost.is_empty(), "a dead end crossed by name stayed one: {:?}", tr.lost);
    // The other way: what the unread recipe makes of clients.nom.
    let tr = trace(&c, &g, "clients", "nom").await;
    assert!(steps(&tr) == "clients.nom → a.nom\n" && tr.steps[0].by_name, "downstream:\n{}", steps(&tr));
}

/// Nothing of that name on the other side: the impasse stays, and says that
/// the name was looked for too.
#[tokio::test]
async fn an_unread_recipe_with_no_name_to_match_stays_an_impasse() {
    let (c, g) = trace_client(LINEAGE_DATASETS, &[]).await;
    let tr = trace(&c, &g, "a", "cid").await;
    assert!(tr.steps.is_empty(), "cid has no namesake and was linked:\n{}", steps(&tr));
    assert_eq!(tr.lost.len(), 2, "expected a dead end on each side: {:?}", tr.lost);
    for l in &tr.lost {
        assert!(l.reason.contains("aucun dataset à moins de quatre scripts"), "the dead end does not say the name was looked for: {:?}", l.reason);
    }
}

/// A column that the tables right behind the unread recipe do not carry is
/// looked for further up, and the hop names what it jumps over.
#[tokio::test]
async fn a_name_is_looked_for_past_the_tables_that_lack_it() {
    let datasets = LINEAGE_DATASETS.replacen(r#"[{"name":"nb_clients","type":"bigint"}]"#, r#"[{"name":"nb_clients","type":"bigint"},{"name":"VILLE","type":"string"}]"#, 1);
    let (c, g) = trace_client(&datasets, &[("compute_a", r#"SELECT client_id AS cid, nom, CURRENT_DATE AS charge_le FROM "DKU"."CLIENTS""#)]).await;
    let tr = trace(&c, &g, "b", "VILLE").await;
    assert_eq!(steps(&tr), "clients.ville → b.VILLE\n");
    let s = &tr.steps[0];
    assert!(s.by_name && s.recipe == "compute_b" && s.note.contains("après compute_a"), "the jump does not say where it goes through: {s:?}");
}

/// A query that types the project key out reads the table DSS stores as
/// `${projectKey}_…`: the key is known, so the two names are one.
#[tokio::test]
async fn a_table_named_with_the_project_key_typed_out_is_the_dataset() {
    let datasets = TRACE_DATASETS.replace(r#""table":"CLIENTS""#, r#""table":"${projectKey}_CLIENTS""#);
    let (c, g) = trace_client(&datasets, &[("compute_a", "SELECT c.client_id AS cid FROM DKU.P_clients c")]).await;
    let tr = trace(&c, &g, "a", "cid").await;
    assert_eq!(steps(&tr), "clients.client_id → a.cid\n", "dead ends: {:?}", tr.lost);
}

// collineage_test.go: every column of a dataset followed both ways at once.

fn lineage_links(l: &DatasetLineage) -> String {
    l.links.iter().map(|s| format!("{}.{} → {}.{}\n", s.from_dataset, s.from_column, s.to_dataset, s.to_column)).collect()
}

fn table_columns(t: &LineageTable) -> String {
    t.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(",")
}

/// Every column of the middle table is followed both ways at once, and each
/// table shows only the columns the lineage reaches — with a count of the rest.
#[tokio::test]
async fn a_dataset_lineage_follows_every_column_both_ways() {
    let (c, g) = trace_client(
        LINEAGE_DATASETS,
        &[
            ("compute_a", r#"SELECT client_id AS cid, nom, CURRENT_DATE AS charge_le FROM "DKU"."CLIENTS""#),
            ("compute_b", r#"SELECT COUNT(cid) AS nb_clients FROM "DKU"."A""#),
        ],
    )
    .await;
    let l = c.trace_dataset("P", Some(&g), "a").await.unwrap();
    let links = lineage_links(&l);
    for want in ["clients.client_id → a.cid", "clients.nom → a.nom", "a.cid → b.nb_clients"] {
        assert!(links.contains(want), "manque {want:?} dans\n{links}");
    }
    assert!(l.tables[0].name == "a" && table_columns(&l.tables[0]) == "cid,nom,charge_le", "la table demandée vient d'abord avec tout son schéma: {:?}", l.tables[0]);
    let clients = l.tables.iter().find(|t| t.name == "clients");
    assert!(clients.is_some_and(|t| table_columns(t) == "client_id,nom" && t.others == 1), "clients = {clients:?}, attendait client_id,nom et 1 autre");
    // A column born in the recipe is an end, said on the upstream side.
    let born = l.lost.iter().any(|e| e.end.column == "charge_le" && e.end.origin && e.side == "up");
    assert!(born, "charge_le n'est pas dite née dans compute_a: {:?}", l.lost);
}

/// A recipe that is not read stops every column it touches, on its side.
#[tokio::test]
async fn a_dataset_lineage_says_where_a_recipe_could_not_be_read() {
    let (c, g) = trace_client(LINEAGE_DATASETS, &[("compute_a", r#"SELECT client_id AS cid, nom, CURRENT_DATE AS charge_le FROM "DKU"."CLIENTS""#)]).await;
    let l = c.trace_dataset("P", Some(&g), "a").await.unwrap();
    let down: Vec<&LineageEnd> = l.lost.iter().filter(|e| e.end.recipe == "compute_b").collect();
    for e in &down {
        assert!(e.side == "down" && !e.end.reason.is_empty(), "impasse mal décrite: {e:?}");
    }
    let s = &l.stops;
    assert!(s.len() == 1 && s[0].recipe == "compute_b" && s[0].side == "down", "compute_b n'est pas une recipe illisible, une fois: {s:?}");
    assert_eq!(down.len(), 3, "colonnes arrêtées par compute_b: {:?}", l.lost);
}

/// Without a declared schema there is nothing to start from, and that is said.
#[tokio::test]
async fn a_dataset_lineage_without_a_schema_says_so() {
    let (c, g) = trace_client(TRACE_DATASETS, &[]).await;
    let l = c.trace_dataset("P", Some(&g), "a").await.unwrap();
    assert!(!l.reason.is_empty() && l.links.is_empty(), "attendait un refus motivé: {l:?}");
}
