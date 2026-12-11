//! draft_test.go, ported: what « New » proposes before anything is created —
//! a derivation's output, recipe and query, or a source dataset.

use std::sync::Arc;

use super::*;
use crate::dss::datasets::DatasetColumn;
use crate::dss::fake::{PROJECT_DATASETS, body, client, field_list};

/// `draftClient`: a DSS answering `listing` to everything.
async fn draft_client(listing: String) -> Client {
    client(Arc::new(move |_, _, _| body(&listing))).await
}

async fn derive(listing: String, inputs: &[&str]) -> Draft {
    let inputs: Vec<String> = inputs.iter().map(|s| s.to_string()).collect();
    draft_client(listing).await.draft_derivation("P", &inputs).await.unwrap()
}

/// The address a new output gets is the one the project's *computed* datasets
/// share — not the one its inputs are read from. Proposing the source would be
/// proposing to write into someone else's database.
#[tokio::test]
async fn draft_puts_the_output_where_the_project_computes() {
    let d = derive(PROJECT_DATASETS.into(), &["clients"]).await;
    assert!(d.name == "clients_prepared" && d.recipe_name == "compute_clients_prepared", "noms = {:?} / {:?}", d.name, d.recipe_name);
    assert_eq!(d.r#type, "Snowflake", "la connexion de calcul");
    assert_eq!(field_list(&d.storage), "connection=snowflake_prod catalog=ANALYTICS schema=DKU table=CLIENTS_PREPARED");
}

/// And it is spelt the way its neighbours are spelt.
#[tokio::test]
async fn draft_follows_the_spelling_of_its_neighbours() {
    let lower = PROJECT_DATASETS.replace(r#""table":"KPI_AGENCE""#, r#""table":"kpi_agence""#).replace(r#""table":"CONTRATS""#, r#""table":"contrats""#);
    let d = derive(lower, &["clients"]).await;
    assert_eq!(field_value(&d.storage, "table"), "clients_prepared", "la casse des voisines");
}

#[tokio::test]
async fn draft_does_not_propose_a_name_already_taken() {
    let taken = PROJECT_DATASETS.replacen(r#""name":"contrats""#, r#""name":"clients_prepared""#, 1);
    assert_eq!(derive(taken, &["clients"]).await.name, "clients_prepared_2");
}

/// The query names the tables, not the datasets: it is what will run on the
/// warehouse, qualified as far as the address goes.
#[tokio::test]
async fn draft_query_reads_the_real_tables() {
    let d = derive(PROJECT_DATASETS.into(), &["contrats", "kpi_agence"]).await;
    assert_eq!(d.recipe_type, "sql_query", "du SQL entre deux tables");
    let sql = &d.payload;
    assert!(sql.contains(r#"FROM        "ANALYTICS"."DKU"."CONTRATS" AS c"#), "le FROM ne nomme pas la table:\n{sql}");
    assert!(sql.contains(r#"LEFT JOIN   "ANALYTICS"."DKU"."KPI_AGENCE" AS k"#), "la jointure ne nomme pas la table:\n{sql}");
    // The key is the identifier the two share, and it is selected once.
    assert!(sql.contains(r#"ON   k."client_id" = c."client_id""#), "clé de jointure manquée:\n{sql}");
    assert_eq!(sql.matches(r#""client_id""#).count(), 3, "une fois dans le SELECT, deux dans le ON:\n{sql}");
    for col in [r#"c."prime""#, r#"k."ca""#] {
        assert!(sql.contains(col), "{col} absent du SELECT:\n{sql}");
    }
}

/// A single input needs no alias: a query over one table that prefixes every
/// column is noise.
#[tokio::test]
async fn draft_of_one_input_has_no_aliases() {
    let d = derive(PROJECT_DATASETS.into(), &["clients"]).await;
    assert!(!d.payload.contains(" AS "), "alias inutile:\n{}", d.payload);
    assert!(d.payload.contains(r#"FROM    "public"."clients""#), "FROM = \n{}", d.payload);
    assert!(d.payload.contains("        \"nom\"\n"), "colonnes = \n{}", d.payload);
}

/// Two tables sharing nothing get a join that is visibly unfinished, and the
/// draft says so rather than letting it look right.
#[tokio::test]
async fn draft_says_when_it_had_to_guess() {
    let odd = PROJECT_DATASETS.replacen(
        r#"{"name":"client_id","type":"bigint"},{"name":"prime","type":"double"}"#,
        r#"{"name":"num_contrat","type":"bigint"},{"name":"prime","type":"double"}"#,
        1,
    );
    let d = derive(odd, &["kpi_agence", "contrats"]).await;
    assert!(d.payload.contains("ON   1 = 1"), "jointure inventée:\n{}", d.payload);
    assert!(d.note.contains("aucune colonne commune"), "note = {:?}", d.note);
}

/// Inputs a query cannot name are not forced into SQL.
#[tokio::test]
async fn draft_falls_back_to_python_on_files() {
    let files = r#"[
     {"name":"export","projectKey":"P","type":"Filesystem","managed":false,
      "params":{"connection":"filesystem_managed","path":"/data/export"},
      "schema":{"columns":[{"name":"client_id","type":"string"}]}},
     {"name":"brut","projectKey":"P","type":"S3","managed":true,
      "params":{"connection":"s3_lake","bucket":"dku","prefix":"raw/brut"},
      "schema":{"columns":[{"name":"client_id","type":"string"}]}}
    ]"#;
    let d = derive(files.into(), &["export", "brut"]).await;
    assert_eq!(d.recipe_type, "python");
    for want in [
        r#"export = dataiku.Dataset("export").get_dataframe()"#,
        r#"df = export.merge(brut, on="client_id", how="left")"#,
        r#"dataiku.Dataset("export_joined").write_with_schema(df)"#,
    ] {
        assert!(d.payload.contains(want), "{want:?} absent:\n{}", d.payload);
    }
    // A file dataset lands beside its neighbours, not at the root of the bucket.
    assert_eq!(field_value(&d.storage, "prefix"), "raw/export_joined");
}

#[tokio::test]
async fn draft_refuses_an_input_that_is_not_in_the_project() {
    let c = draft_client(PROJECT_DATASETS.into()).await;
    assert!(c.draft_derivation("P", &["inconnu".to_string()]).await.is_err(), "entrée inconnue acceptée");
}

/// A source dataset is proposed on the connection the project's other sources
/// are read from, with the address left to be filled in.
#[tokio::test]
async fn draft_dataset_proposes_the_source_connection() {
    let d = draft_client(PROJECT_DATASETS.into()).await.draft_dataset("P", "").await.unwrap();
    let f = |k| field_value(&d.storage, k);
    assert!(d.r#type == "PostgreSQL" && f("connection") == "pg_src", "connexion = {:?} / {:?}", d.r#type, f("connection"));
    assert_eq!(f("table"), "", "table vide");
    assert_eq!(f("schema"), "public", "celui des voisines");
}

// The Rust's own case before the port.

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
