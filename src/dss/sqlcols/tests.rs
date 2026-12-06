//! sqlcols_test.go, ported: where each output column of a query comes from.

use std::collections::HashSet;
use std::fmt::Write;
use std::time::Duration;

use super::*;

/// `origins`: a parse as "out <- src, src" lines, which is the whole of what
/// the trail needs and reads as the claim being made.
fn origins(q: &QueryColumns) -> String {
    let mut b = String::new();
    for c in &q.columns {
        let _ = write!(b, "{} <-", c.name);
        for s in &c.sources {
            if s.qualifier.is_empty() {
                let _ = write!(b, " {}", s.column);
            } else {
                let _ = write!(b, " {}.{}", s.qualifier, s.column);
            }
        }
        if c.derived {
            b.push_str(" (calculé)");
        }
        b.push('\n');
    }
    b
}

fn tables(q: &QueryColumns) -> String {
    q.from.iter().map(|f| if f.alias.is_empty() { f.table.clone() } else { format!("{} {}", f.table, f.alias) }).collect::<Vec<_>>().join(", ")
}

fn read(sql: &str) -> QueryColumns {
    let q = read_query_columns(sql);
    assert!(q.parsed, "not read: {}", q.reason);
    q
}

/// The four shapes a SELECT item can take, which is most of what a real
/// query is made of.
#[test]
fn reads_plain_columns_and_renames() {
    let q = read("\n\t\tSELECT client_id,\n\t\t       c.\"nom\",\n\t\t       c.client_id AS id,\n\t\t       \"montant prime\" AS montant\n\t\tFROM clients AS c");
    assert_eq!(origins(&q), "client_id <- client_id\nnom <- c.nom\nid <- c.client_id\nmontant <- montant prime\n");
    // A rename is not a computation, and the trail says so.
    for c in &q.columns {
        assert!(!c.derived, "{} is marked computed while it is a rename", c.name);
    }
}

/// The case the whole feature exists for: a name that changes on the way
/// through.
#[test]
fn follows_a_rename_through_an_expression() {
    let q = read("\n\t\tSELECT SUM(montant_prime) AS ca,\n\t\t       COALESCE(t.remise, 0) AS remise,\n\t\t       CASE WHEN nb_sinistres > 3 THEN 'RISQUE' ELSE segment END AS classe,\n\t\t       CURRENT_DATE AS date_calcul\n\t\tFROM contrats t");
    let got = origins(&q);
    for want in ["ca <- montant_prime (calculé)", "remise <- t.remise (calculé)", "classe <- nb_sinistres segment (calculé)"] {
        assert!(got.contains(want), "{want:?} missing from:\n{got}");
    }
    // A column made of nothing reads nothing, and is not given an invented
    // source to make the trail look continuous.
    assert!(got.contains("date_calcul <- (calculé)"), "date_calcul has sources it does not have:\n{got}");
}

#[test]
fn reads_star_and_its_qualifier() {
    let q = read_query_columns("SELECT b.*, h.nb AS nb_evenements FROM base b LEFT JOIN hist h ON h.id = b.id");
    assert!(q.star && q.star_qualifiers == ["b"], "star = {} {:?}", q.star, q.star_qualifiers);
    assert_eq!(origins(&q), "nb_evenements <- h.nb\n");
    assert_eq!(tables(&q), "base b, hist h");
}

/// The FROM is read for what a caller has to match against a dataset's
/// address: the last segment of the name, and the alias.
#[test]
fn reads_qualified_table_names() {
    let q = read_query_columns("\n\t\tSELECT s.\"contrat_id\"\n\t\tFROM \"ANALYTICS\".\"DKU\".\"SINISTRES_GARANTIES\" AS s\n\t\tLEFT JOIN \"ANALYTICS\".\"DKU\".\"QUITTANCES\" q ON q.\"contrat_id\" = s.\"contrat_id\"\n\t\tWHERE s.\"date_effet\" IS NOT NULL");
    assert_eq!(tables(&q), "SINISTRES_GARANTIES s, QUITTANCES q");
    // The WHERE is not a source of columns: only the output list is.
    assert_eq!(origins(&q), "contrat_id <- s.contrat_id\n");
}

/// A database and a schema written as variables are still a database and a
/// schema: what is left to match is the last part, variable and all.
#[test]
fn reads_table_names_written_with_variables() {
    let q = read_query_columns("\n\t\tWITH aux AS (\n\t\t\tSELECT * FROM ${DB}.${SCHEMA}.${projectKey}_stg_auxiliaires\n\t\t)\n\t\tSELECT aux.code, n.libelle\n\t\tFROM aux\n\t\tLEFT JOIN ${DB}.${SCHEMA}.${projectKey}_stg_natures n ON n.code = aux.code");
    assert_eq!(tables(&q), "${projectKey}_stg_auxiliaires, ${projectKey}_stg_natures n");
    assert_eq!(origins(&q), "code <- ${projectKey}_stg_auxiliaires.code\nlibelle <- n.libelle\n");
}

/// A query written with WITH names none of its real tables in the final
/// SELECT: without following through, every trail would stop at a CTE.
#[test]
fn follows_through_ctes() {
    let q = read("\n\t\tWITH base AS (\n\t\t    SELECT client_id AS cid, montant_prime FROM clients\n\t\t),\n\t\tagrege AS (\n\t\t    SELECT cid, SUM(montant_prime) AS total FROM base GROUP BY cid\n\t\t)\n\t\tSELECT a.cid AS identifiant, a.total AS ca\n\t\tFROM agrege a");
    let got = origins(&q);
    // Qualified with the table they really came from, not the CTE's alias.
    assert!(got.contains("identifiant <- clients.client_id"), "the rename through two CTEs is lost:\n{got}");
    assert!(got.contains("ca <- clients.montant_prime (calculé)"), "the aggregation through two CTEs is lost:\n{got}");
    let t = tables(&q);
    assert!(t.contains("clients") && !t.contains("agrege"), "tables = {t:?}, expected the real table");
}

/// A CTE that passes everything through keeps the trail going.
#[test]
fn a_cte_that_selects_star_passes_names_through() {
    let q = read_query_columns("\n\t\tWITH tout AS (SELECT * FROM clients)\n\t\tSELECT t.nom AS libelle FROM tout t");
    assert_eq!(origins(&q), "libelle <- clients.nom\n");
    assert_eq!(tables(&q), "clients");
}

/// A star over a CTE whose list is known is that list.
#[test]
fn a_star_over_a_known_cte_is_its_columns() {
    let q = read_query_columns(
        "
WITH
clients AS (SELECT * FROM raw_clients),
contrats AS (SELECT * FROM raw_contrats),
emails AS (SELECT * FROM raw_emails),
avec_email AS (
    SELECT
    clients.id_client
    , clients.nom
    -- emails
    , emails.adresse
    FROM clients
    LEFT JOIN emails ON TRUE AND emails.id_client = clients.id_client
    QUALIFY ROW_NUMBER() OVER (PARTITION BY clients.id_client ORDER BY emails.maj DESC) = 1
),
avec_contrat AS (
    SELECT
        avec_email.*
        , contrats.numero
    FROM avec_email
    LEFT JOIN contrats ON contrats.id_client = avec_email.id_client
)
SELECT DISTINCT * FROM avec_contrat",
    );
    assert!(!q.star, "star left: {q:?}");
    assert_eq!(origins(&q), "id_client <- raw_clients.id_client\nnom <- raw_clients.nom\nadresse <- raw_emails.adresse\nnumero <- raw_contrats.numero\n");
}

/// The statements a Snowflake recipe opens with set up the session and
/// produce nothing: the WITH after them is the query.
#[test]
fn a_session_preamble_does_not_hide_the_ctes() {
    let q = read_query_columns(
        "ALTER session SET timezone = 'UTC';
-- DKU_END_STATEMENT
use database ${PROJET_DB};
-- DKU_END_STATEMENT
use schema ${PROJET_SCHEMA};
-- DKU_END_STATEMENT

WITH clients AS (SELECT * FROM raw_clients)
, emails AS (SELECT * FROM raw_emails)
, joined AS (
    SELECT clients.id_client, emails.adresse
    FROM clients LEFT JOIN emails ON emails.id_client = clients.id_client
)
SELECT DISTINCT * FROM joined",
    );
    assert!(!q.star && origins(&q) == "id_client <- raw_clients.id_client\nadresse <- raw_emails.adresse\n", "origins =\n{}(star {})", origins(&q), q.star);
    assert_eq!(tables(&q), "raw_clients, raw_emails");
}

/// A star over a CTE that is itself a star over a real table stays a star,
/// said by the real table.
#[test]
fn a_star_over_a_star_cte_names_the_real_table() {
    let q = read_query_columns("\nWITH base AS (SELECT * FROM raw_clients)\nSELECT b.*, h.nb FROM base b JOIN hist h ON h.id = b.id");
    assert!(q.star && !q.star_bare && q.star_qualifiers == ["raw_clients"], "star = {} {} {:?}", q.star, q.star_bare, q.star_qualifiers);
    assert_eq!(origins(&q), "nb <- h.nb\n");
}

/// Comments carry commas, quotes and the word SELECT. None of it is syntax.
#[test]
fn comments_are_not_syntax() {
    let q = read_query_columns("\n\t\t-- SELECT a, b FROM autre_chose\n\t\tSELECT montant /* , remise */ AS m\n\t\tFROM contrats -- WHERE faux\n\t\t");
    assert_eq!(origins(&q), "m <- montant\n");
    assert_eq!(tables(&q), "contrats");
}

/// A comma inside a call is not a separator, and a quoted string is not a name.
#[test]
fn brackets_and_strings_are_not_separators() {
    let q = read_query_columns("\n\t\tSELECT COALESCE(a, b, 'valeur, avec virgule') AS x,\n\t\t       ROUND(AVG(montant), 2) AS moyenne\n\t\tFROM t");
    assert_eq!(q.columns.len(), 2, "{}", origins(&q));
    let got = origins(&q);
    assert!(got.contains("x <- a b (calculé)"), "the string was read as a column:\n{got}");
    assert!(got.contains("moyenne <- montant (calculé)"), "moyenne =\n{got}");
}

/// The rule the file rests on: never guess.
#[test]
fn refuses_what_it_cannot_read() {
    for sql in ["", "   ", "INSERT INTO t VALUES (1)", "DROP TABLE t"] {
        let q = read_query_columns(sql);
        assert!(!q.parsed, "{sql:?} was read while it is not a SELECT");
        assert!(!q.reason.is_empty(), "{sql:?} refused without saying why");
    }
}

/// A subquery written in the FROM is followed as a CTE is.
#[test]
fn follows_into_a_subquery_in_the_from() {
    let q = read("SELECT x.a AS v FROM (SELECT b AS a FROM t) x");
    assert_eq!(origins(&q), "v <- t.b\n", "expected the real table's column");
    assert_eq!(tables(&q), "t");
}

/// The shape the demo's own generated SQL uses: a CTE whose body is a
/// subquery, read through twice over.
#[test]
fn follows_through_a_cte_over_a_subquery() {
    let q = read_query_columns("\n\t\tWITH dedoublonnees AS (\n\t\t    SELECT * FROM (\n\t\t        SELECT r.*, ROW_NUMBER() OVER (PARTITION BY \"contrat_id\") AS n\n\t\t        FROM \"portefeuille_tarife\" AS r\n\t\t    ) AS x\n\t\t    WHERE x.n = 1\n\t\t),\n\t\tcumuls AS (\n\t\t    SELECT \"statut\", SUM(\"nb_lignes\") AS nb_lignes_total\n\t\t    FROM dedoublonnees GROUP BY \"statut\"\n\t\t)\n\t\tSELECT c.\"statut\", c.nb_lignes_total\n\t\tFROM cumuls AS c");
    assert_eq!(tables(&q), "portefeuille_tarife", "expected the table at the end of the chain");
    let got = origins(&q);
    assert!(got.contains("nb_lignes_total <- portefeuille_tarife.nb_lignes (calculé)"), "origins =\n{got}");
}

/// A subquery this cannot read leaves the source where it was instead of
/// inventing one.
#[test]
fn an_unreadable_subquery_leaves_the_source_alone() {
    let q = read("SELECT x.a AS v FROM (INSERT INTO t VALUES (1)) x");
    assert_eq!(origins(&q), "v <- x.a\n");
    assert_eq!(tables(&q), "", "expected nothing rather than an invention");
}

/// The outer SELECT is the one that writes the output; one in a WHERE is not.
#[test]
fn takes_the_outermost_select() {
    let q = read_query_columns("\n\t\tSELECT contrat_id, montant\n\t\tFROM contrats\n\t\tWHERE client_id IN (SELECT id FROM clients_actifs)");
    assert_eq!(origins(&q), "contrat_id <- contrat_id\nmontant <- montant\n");
    assert_eq!(tables(&q), "contrats");
}

/// A CTE read from inside a subquery: without the WITH block carried into
/// the subquery, the trail named a table called `retenues`.
#[test]
fn subquery_reads_the_querys_ctes() {
    let q = read(
        r#"
WITH retenues AS (
    SELECT * FROM "ANALYTICS"."DKU"."PORTEFEUILLE" WHERE statut <> 'RESILIE'
), dedoublonnees AS (
    SELECT * FROM (
        SELECT r.*, ROW_NUMBER() OVER (PARTITION BY r.contrat_id ORDER BY r.date_effet DESC) AS n
        FROM retenues r
    ) AS x
    WHERE x.n = 1
)
SELECT d.contrat_id, d.taux FROM dedoublonnees d"#,
    );
    assert!(q.from.len() == 1 && q.from[0].table == "PORTEFEUILLE", "tables = {:?}, expected the real table, not the CTE's name", q.from);
    for col in &q.columns {
        assert!(col.sources.len() == 1 && col.sources[0].qualifier == "PORTEFEUILLE", "{} ← {:?}", col.name, col.sources);
    }
}

/// A UNION is several queries, lined up by position: every branch is read.
#[test]
fn union_reads_every_branch() {
    let q = read("\nSELECT id, nom FROM \"DB\".\"S\".\"CLIENTS\"\nUNION ALL\nSELECT client_id AS id, raison_sociale AS nom FROM \"DB\".\"S\".\"PROSPECTS\"");
    assert_eq!(q.columns.len(), 2, "columns = {:?}", q.columns);
    let got: HashSet<String> = q.columns[0].sources.iter().map(|s| format!("{}.{}", s.qualifier, s.column)).collect();
    assert!(got.contains("CLIENTS.id") && got.contains("PROSPECTS.client_id"), "sources of id = {:?}", q.columns[0].sources);
    assert_eq!(q.from.len(), 2, "tables = {:?}, expected both branches", q.from);
}

/// A union whose branches are stars carries both tables too.
#[test]
fn union_of_stars_carries_both_tables() {
    let q = read_query_columns("\nSELECT * FROM \"DB\".\"S\".\"UPDATES\" WHERE op <> 'nc'\nUNION ALL\nSELECT * FROM \"DB\".\"S\".\"DELETIONS\"");
    assert!(q.star && q.star_bare, "star = {q:?}");
    assert_eq!(q.from.len(), 2, "tables = {:?}", q.from);
}

/// `INSERT INTO cible (a, b) SELECT x, y …`: the names that come out are the
/// ones in the brackets.
#[test]
fn insert_names_its_output_columns() {
    let q = read_query_columns("\nINSERT INTO \"DB\".\"S\".\"CIBLE\" (id, nom)\nSELECT client_id, raison_sociale FROM \"DB\".\"S\".\"CLIENTS\"");
    let names: Vec<&str> = q.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["id", "nom"], "columns = {:?}", q.columns);
    assert_eq!(q.columns[0].sources[0].column, "client_id");
}

/// A Snowflake script that picks its table at run time still has one query
/// in it, and the table it reads is written in the script.
#[test]
fn reads_a_script_that_names_its_table_through_a_session_variable() {
    let q = read_query_columns(
        "ALTER SESSION SET TIMEZONE = 'UTC';
-- DKU_END_STATEMENT
USE DATABASE ${DB};
-- DKU_END_STATEMENT
SET full_table_name = '${RAW_DB}.${RAW_SCHEMA}.B_R_GARAGES';
-- DKU_END_STATEMENT
CALL GET_LATEST_PARTITION($full_table_name, '${RUN_START_DATE}'::DATE)
->> SET year_month_partition = (SELECT GET_LATEST_PARTITION FROM $1)
;
-- DKU_END_STATEMENT
WITH source AS (
    SELECT * FROM IDENTIFIER($full_table_name)
    WHERE dt_partition = $year_month_partition
)
, renamed AS (
    SELECT BLANK_STRING_TO_NULL(garc) AS code_garage, dt_partition
    FROM source
)
SELECT * FROM renamed",
    );
    assert!(q.parsed && !q.star, "read = {}, star = {} ({})", q.parsed, q.star, q.reason);
    assert_eq!(tables(&q), "B_R_GARAGES");
    assert_eq!(origins(&q), "code_garage <- B_R_GARAGES.garc (calculé)\ndt_partition <- B_R_GARAGES.dt_partition\n");
}

/// Snowflake's star modifiers: over a real table the star stays one, without
/// the names it gave back; over a CTE they act on the CTE's own list.
#[test]
fn reads_the_modifiers_of_a_star() {
    let q = read_query_columns(r#"SELECT * REPLACE (CURRENT_TIMESTAMP() AS built_at) FROM "DKU"."CLIENTS""#);
    assert!(q.star && !q.star_carries("built_at") && q.star_carries("nom"), "REPLACE on a table: star = {}, except {:?}", q.star, q.star_except);
    assert_eq!(origins(&q), "built_at <- (calculé)\n");

    let q = read_query_columns("\n\t\tWITH c AS (SELECT client_id, nom, ville, UPPER(code) AS code FROM \"DKU\".\"CLIENTS\")\n\t\tSELECT * EXCLUDE (ville) RENAME (nom AS nom_client), 1 AS un FROM c");
    assert!(!q.star, "a star over a read CTE stayed a star: {:?}", q.star_qualifiers);
    assert_eq!(origins(&q), "client_id <- CLIENTS.client_id\ncode <- CLIENTS.code (calculé)\nnom_client <- CLIENTS.nom\nun <- (calculé)\n");

    let q = read_query_columns(r#"SELECT c.* EXCLUDE ville FROM "DKU"."CLIENTS" c"#);
    assert!(q.star && !q.star_carries("ville") && q.columns.is_empty(), "EXCLUDE without brackets: {q:?}");
    let q = read_query_columns(r#"SELECT * ILIKE '%id%' FROM "DKU"."CLIENTS""#);
    assert!(q.star && q.parsed, "ILIKE: {q:?}");
}

/// A long chain of CTEs is read to its end, and one that each step reads
/// twice is read once per step rather than once per path.
#[test]
fn a_long_chain_of_ctes_is_read_to_the_table() {
    let mut sql = String::from("WITH c0 AS (SELECT client_id, nom FROM DKU.CLIENTS)");
    for i in 1..=20 {
        let _ = write!(sql, ", c{i} AS (SELECT l.client_id, r.nom FROM c{} l JOIN c{} r ON l.client_id = r.client_id)", i - 1, i - 1);
    }
    sql.push_str(" SELECT client_id, nom FROM c20");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_query_columns(&sql));
    });
    let q = rx.recv_timeout(Duration::from_secs(5)).expect("twenty CTEs in a diamond are not read in five seconds");
    assert_eq!(origins(&q), "client_id <- CLIENTS.client_id\nnom <- CLIENTS.nom\n");
}
