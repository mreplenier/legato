//! scope_test.go, ported: what the caret can complete, case by case.

use std::collections::BTreeMap;

use super::*;
use crate::dss::projects::Column;

fn col(name: &str, ty: &str) -> Column {
    Column { name: name.into(), r#type: ty.into(), ..Default::default() }
}

fn inputs() -> Vec<InputSchema> {
    vec![
        InputSchema {
            dataset: "clients".into(),
            table: r#""AN"."DKU"."CLIENTS""#.into(),
            columns: vec![col("client_id", "bigint"), Column { comment: "nom complet".into(), ..col("nom", "string") }, col("ville", "string")],
            ..Default::default()
        },
        InputSchema {
            dataset: "contrats".into(),
            table: r#""AN"."DKU"."CONTRATS""#.into(),
            columns: vec![col("contrat_id", "bigint"), col("client_id", "bigint"), col("montant", "double")],
            ..Default::default()
        },
    ]
}

/// `scopeAt`: asks at the `|` in the text.
fn scope(text: &str, ask: &str) -> Scope {
    let at = text.find('|').unwrap_or_else(|| panic!("no caret in {text}"));
    let caret = text[..at].encode_utf16().count();
    scope_at(&ScopeAsk { text: text.replacen('|', "", 1), caret, ask: ask.into(), sql: true, inputs: inputs() })
}

/// `columnNames`: each relation's columns, by its label.
fn columns(s: &Scope) -> BTreeMap<String, Vec<String>> {
    s.relations.iter().map(|r| (r.label.clone(), r.columns.iter().map(|c| c.name.clone()).collect())).collect()
}

fn tables(s: &Scope) -> Vec<String> {
    s.tables.iter().map(|t| format!("{}:{}", t.kind, t.name)).collect()
}

fn prefixes(s: &Scope) -> Vec<&str> {
    s.relations.iter().map(|r| r.prefix.as_str()).collect()
}

fn of<'a>(got: &'a BTreeMap<String, Vec<String>>, label: &str) -> Vec<&'a str> {
    got.get(label).map_or(vec![], |v| v.iter().map(String::as_str).collect())
}

#[test]
fn columns_are_those_of_the_tables_the_from_reads() {
    let s = scope("SELECT | FROM clients c", "columns");
    let got = columns(&s);
    assert!(got.len() == 1 && of(&got, "clients (c)") == ["client_id", "nom", "ville"], "{got:?}");
    assert!(!s.open, "a FROM was written, the scope is not open");
}

#[test]
fn several_tables_are_qualified_by_their_alias() {
    let s = scope("SELECT | FROM clients c JOIN contrats k ON c.client_id = k.client_id", "columns");
    assert_eq!(prefixes(&s), ["c", "k"]);
}

#[test]
fn a_table_without_alias_is_qualified_by_its_name() {
    let s = scope(r#"SELECT | FROM "AN"."DKU"."CLIENTS" JOIN contrats USING (client_id)"#, "columns");
    assert_eq!(prefixes(&s), [r#""CLIENTS""#, "contrats"]);
}

#[test]
fn one_table_is_not_qualified() {
    assert_eq!(prefixes(&scope("SELECT | FROM clients", "columns")), [""]);
}

#[test]
fn without_a_from_everything_in_reach_is_offered() {
    let s = scope("WITH base AS (SELECT client_id AS id FROM clients)\nSELECT |", "columns");
    assert!(s.open, "no FROM: the scope is open");
    let got = columns(&s);
    assert!(of(&got, "CTE base") == ["id"] && of(&got, "clients").len() == 3 && of(&got, "contrats").len() == 3, "{got:?}");
    assert!(!s.notes.is_empty(), "an open scope says so");
}

#[test]
fn a_cte_hands_over_what_it_selects_not_what_it_reads() {
    let s = scope(
        "WITH base AS (\n    SELECT client_id AS id, UPPER(nom) AS nom_maj, COUNT(*) AS n\n    FROM clients GROUP BY 1, 2\n)\nSELECT | FROM base",
        "columns",
    );
    let got = columns(&s);
    assert!(got.len() == 1 && of(&got, "CTE base") == ["id", "nom_maj", "n"], "{got:?}");
    let find = |name: &str| s.relations[0].columns.iter().find(|c| c.name == name).cloned().unwrap_or_default();
    let (id, maj) = (find("id"), find("nom_maj"));
    assert!(id.r#type == "bigint" && id.via == "renommée de client_id" && !id.derived, "a rename keeps the type: {id:?}");
    assert!(maj.derived && maj.via.contains("nom") && maj.r#type.is_empty(), "a computed column is marked, with no type of its own: {maj:?}");
}

#[test]
fn a_star_through_a_cte_follows_the_lineage_to_the_input() {
    let s = scope("WITH a AS (SELECT * FROM clients),\nb AS (SELECT a.*, 1 AS un FROM a)\nSELECT | FROM b", "columns");
    let got = columns(&s);
    assert_eq!(of(&got, "CTE b"), ["client_id", "nom", "ville", "un"]);
    assert_eq!(s.relations[0].columns[1].r#type, "string", "the type travels through two stars");
}

#[test]
fn a_joined_cte_and_table_both_are_in_scope() {
    let s = scope("WITH tot AS (SELECT client_id, SUM(montant) AS total FROM contrats GROUP BY 1)\nSELECT | FROM clients c JOIN tot t ON t.client_id = c.client_id", "columns");
    let got = columns(&s);
    assert!(of(&got, "clients (c)") == ["client_id", "nom", "ville"] && of(&got, "CTE tot (t)") == ["client_id", "total"], "{got:?}");
}

#[test]
fn a_cte_only_sees_the_ones_declared_above_it() {
    let text = "WITH a AS (SELECT client_id FROM clients),\nb AS (SELECT | FROM a),\nc AS (SELECT 1 AS x)\nSELECT * FROM b";
    let got = columns(&scope(text, "columns"));
    assert!(of(&got, "CTE a") == ["client_id"] && got.len() == 1, "{got:?}");
    let s = scope(&text.replacen("SELECT | FROM a", "SELECT * FROM |", 1), "tables");
    assert_eq!(tables(&s), ["cte:a", r#"input:"AN"."DKU"."CLIENTS""#, r#"input:"AN"."DKU"."CONTRATS""#]);
}

#[test]
fn a_cte_with_the_name_of_an_input_reads_the_input() {
    let got = columns(&scope("WITH clients AS (SELECT client_id FROM clients)\nSELECT | FROM clients", "columns"));
    assert_eq!(of(&got, "CTE clients"), ["client_id"]);
}

#[test]
fn tables_after_a_join_include_the_ctes() {
    let s = scope("WITH tot AS (SELECT 1 AS x), par_ville AS (SELECT 2 AS y)\nSELECT * FROM clients c JOIN |", "");
    assert_eq!(s.want, "tables", "after JOIN a table is meant");
    assert_eq!(tables(&s), ["cte:tot", "cte:par_ville", r#"input:"AN"."DKU"."CLIENTS""#, r#"input:"AN"."DKU"."CONTRATS""#]);
}

#[test]
fn the_clause_decides_what_is_wanted() {
    for (text, want) in [
        ("SELECT a, | FROM clients", "columns"),
        ("SELECT a FROM |", "tables"),
        ("SELECT a FROM clients, |", "tables"),
        ("SELECT a FROM clients c |", "none"),
        ("SELECT a FROM clients c JOIN contrats |", "none"),
        ("SELECT a FROM clients c JOIN contrats k ON |", "columns"),
        ("SELECT a FROM clients WHERE |", "columns"),
        ("SELECT a FROM clients GROUP BY |", "columns"),
        ("SELECT a FROM clients c JOIN con|", "tables"),
        ("|", "any"),
    ] {
        assert_eq!(scope(text, "").want, want, "{text:?}");
    }
}

#[test]
fn an_alias_prefix_keeps_that_table_only() {
    let s = scope("SELECT k.| FROM clients c JOIN contrats k ON 1 = 1", "");
    let got = columns(&s);
    assert!(got.len() == 1 && of(&got, "contrats (k)") == ["contrat_id", "client_id", "montant"], "{got:?}");
    assert_eq!(s.relations[0].prefix, "", "the alias is already typed");
}

#[test]
fn a_prefix_that_names_nothing_is_said() {
    let s = scope("SELECT zz.| FROM clients c", "");
    assert!(!s.notes.is_empty() && s.relations.len() == 1, "an unplaceable qualifier offers what is in scope and says so: {s:?}");
}

#[test]
fn a_subquery_in_the_from_hands_over_its_own_columns() {
    let got = columns(&scope("SELECT | FROM (SELECT client_id AS id, ville FROM clients) x", "columns"));
    assert_eq!(of(&got, "sous-requête x"), ["id", "ville"]);
}

#[test]
fn a_derived_table_does_not_see_the_outer_from() {
    let got = columns(&scope("SELECT * FROM clients c JOIN (SELECT | FROM contrats) k ON 1 = 1", "columns"));
    assert!(got.len() == 1 && of(&got, "contrats").len() == 3, "{got:?}");
}

#[test]
fn a_correlated_subquery_also_sees_the_outer_from() {
    let got = columns(&scope("SELECT * FROM clients c WHERE EXISTS (SELECT 1 FROM contrats k WHERE k.client_id = |)", "columns"));
    assert!(of(&got, "contrats (k)").len() == 3 && of(&got, "clients (c)").len() == 3, "{got:?}");
}

#[test]
fn what_cannot_be_read_is_said() {
    let s = scope("WITH b AS (SELECT client_id, nom + ville FROM clients)\nSELECT | FROM b JOIN mystere m ON 1 = 1", "columns");
    let notes = s.notes.join("\n");
    assert!(notes.contains("sans alias") && notes.contains("mystere"), "notes: {notes:?}");
    assert_eq!(of(&columns(&s), "CTE b"), ["client_id"]);
}

#[test]
fn a_cte_column_list_renames_by_position() {
    let got = columns(&scope("WITH r(a, b) AS (SELECT client_id, nom FROM clients)\nSELECT | FROM r", "columns"));
    assert_eq!(of(&got, "CTE r"), ["a", "b"]);
}

#[test]
fn a_union_names_its_columns_after_the_first_branch() {
    let got = columns(&scope("WITH u AS (SELECT client_id AS k FROM clients UNION ALL SELECT contrat_id FROM contrats)\nSELECT | FROM u", "columns"));
    assert_eq!(of(&got, "CTE u"), ["k"]);
}

#[test]
fn an_unknown_table_being_typed_is_not_reported_as_unknown() {
    let s = scope("SELECT a FROM clients c JOIN mys|", "columns");
    assert!(s.notes.iter().all(|n| !n.contains("mys")), "being typed, not read: {:?}", s.notes);
}

#[test]
fn only_the_statement_under_the_caret_is_read() {
    let got = columns(&scope("WITH x AS (SELECT 1 AS un);\nSELECT | FROM clients", "columns"));
    assert!(got.len() == 1 && of(&got, "clients").len() == 3, "{got:?}");
}

#[test]
fn comments_and_strings_are_not_syntax() {
    let got = columns(&scope("SELECT '(from x)' AS s, -- from nowhere\n | FROM clients /* , contrats */", "columns"));
    assert!(got.len() == 1 && of(&got, "clients").len() == 3, "{got:?}");
}

#[test]
fn the_caret_is_an_utf16_offset() {
    // An emoji is two UTF-16 units and four bytes.
    let text = "-- 😀 é\nSELECT  FROM clients";
    let at = text.find("SELECT ").unwrap() + "SELECT ".len();
    let caret = text[..at].encode_utf16().count();
    let s = scope_at(&ScopeAsk { text: text.into(), caret, ask: "columns".into(), sql: true, inputs: inputs() });
    assert_eq!(of(&columns(&s), "clients").len(), 3);
}

#[test]
fn code_that_is_not_sql_gets_every_input() {
    let s = scope_at(&ScopeAsk { text: "df = ".into(), caret: 5, ask: "columns".into(), inputs: inputs(), ..Default::default() });
    assert!(s.want == "columns" && s.relations.len() == 2 && s.tables.is_empty(), "{s:?}");
    let s = scope_at(&ScopeAsk { text: "df = ".into(), caret: 5, ask: "tables".into(), inputs: inputs(), ..Default::default() });
    assert!(s.tables.len() == 2 && s.relations.is_empty(), "{s:?}");
}

#[test]
fn an_input_without_a_schema_says_so() {
    let inputs = vec![InputSchema { dataset: "vide".into(), note: "aucun schéma déclaré".into(), ..Default::default() }];
    let s = scope_at(&ScopeAsk { text: "SELECT  FROM vide".into(), caret: 7, ask: "columns".into(), sql: true, inputs });
    assert!(s.relations.is_empty() && !s.notes.is_empty(), "{s:?}");
}

#[test]
fn a_recursive_cte_never_loops() {
    let got = columns(&scope("WITH RECURSIVE r AS (SELECT 1 AS n UNION ALL SELECT n + 1 AS n FROM r WHERE n < 5)\nSELECT | FROM r", "columns"));
    assert_eq!(of(&got, "CTE r"), ["n"]);
}

#[test]
fn nesting_is_bounded() {
    // a reads the input of that name, which does not exist: said, not looped.
    let text = "WITH a AS (SELECT * FROM a) SELECT | FROM a";
    let s = scope_at(&ScopeAsk { text: text.replacen('|', "", 1), caret: text.find('|').unwrap(), ask: "columns".into(), sql: true, ..Default::default() });
    assert!(!s.notes.is_empty(), "{s:?}");
}

#[test]
fn ctes_in_a_join_are_qualified_by_their_name_or_alias() {
    let s = scope("WITH a AS (SELECT client_id FROM clients), b AS (SELECT client_id FROM contrats)\nSELECT | FROM a JOIN b x ON a.client_id = x.client_id", "columns");
    assert_eq!(prefixes(&s), ["a", "x"]);
}

#[test]
fn a_comma_join_is_qualified_too() {
    assert_eq!(prefixes(&scope("SELECT | FROM clients c, contrats k", "columns")), ["c", "k"]);
}

#[test]
fn a_correlated_subquery_over_one_table_is_not_qualified() {
    let s = scope("SELECT * FROM clients c WHERE EXISTS (SELECT | FROM contrats k)", "columns");
    for r in &s.relations {
        assert_eq!(r.prefix, "", "{} prefixed with no join anywhere", r.label);
    }
}

#[test]
fn a_correlated_subquery_under_a_join_keeps_the_outer_prefixes() {
    let s = scope("SELECT * FROM clients c JOIN contrats k ON 1=1 WHERE EXISTS (SELECT | FROM contrats z)", "columns");
    assert!(s.relations.len() == 3 && s.relations[0].prefix == "z", "prefixes: {:?}", prefixes(&s));
}

#[test]
fn the_froms_aliases_are_offered_with_the_tables_asked() {
    let s = scope(r#"SELECT | FROM "AN"."DKU"."CLIENTS" cl LEFT JOIN contrats AS "ct" ON 1=1"#, "tables");
    let names: Vec<&str> = s.aliases.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["cl", r#""ct""#]);
    assert!(s.aliases[0].target == "CLIENTS" && s.aliases[1].target == "contrats", "targets: {:?}", s.aliases);
    assert!(s.relations.is_empty(), "columns came with the tables: {:?}", s.relations);
    // Asking for columns does not carry them.
    assert!(scope("SELECT | FROM clients cl", "columns").aliases.is_empty(), "aliases among the columns");
    assert!(scope("SELECT | FROM clients", "tables").aliases.is_empty(), "aliases without any");
}

/// The completion writes the columns and the tables an input provides in the
/// case asked for. A name in quotes is another name to the database once its
/// case changes, and a CTE is what the person wrote: both stay as they are.
#[test]
fn recasing_the_scope_leaves_quoted_names_and_ctes_alone() {
    let table = |kind: &str, name: &str| ScopeTable { kind: kind.into(), name: name.into(), ..Default::default() };
    let column = |name: &str| ScopeColumn { name: name.into(), ..Default::default() };
    let mut s = Scope {
        tables: vec![table("input", "Clients"), table("input", r#""DB"."Sc"."Clients""#), table("cte", "Base")],
        relations: vec![ScopeRelation { columns: vec![column("Client_Id"), column(r#""Mixed""#)], ..Default::default() }],
        ..Default::default()
    };
    s.recase(KeywordCase::Lower);
    let names: Vec<&str> = s.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names.join(" "), r#"clients "DB"."Sc"."Clients" Base"#);
    assert_eq!((s.relations[0].columns[0].name.as_str(), s.relations[0].columns[1].name.as_str()), ("client_id", r#""Mixed""#));
    s.recase(KeywordCase::Upper);
    assert_eq!((s.tables[0].name.as_str(), s.relations[0].columns[0].name.as_str()), ("CLIENTS", "CLIENT_ID"));
    s.recase(KeywordCase::Keep);
    assert_eq!(s.tables[0].name, "CLIENTS", "keep changed a name");
}

/// DSS stores a table as `${projectKey}_CLIENTS` and a recipe reads it under
/// that name; the input arrives with its table substituted, which no longer
/// reads like what the recipe wrote.
#[test]
fn an_input_is_found_by_the_table_name_its_definition_writes() {
    let inputs = vec![InputSchema {
        dataset: "clients_joined".into(),
        table: r#""AN"."DKU"."PROJ_CLIENTS_JOINED""#.into(),
        written: "${projectKey}_clients_joined".into(),
        columns: vec![col("client_id", ""), col("nom", "")],
        ..Default::default()
    }];
    let text = "WITH c AS (SELECT * FROM ${DB}.${SCHEMA}.${projectKey}_clients_joined)\nSELECT | FROM c";
    let at = text.find('|').unwrap();
    let s = scope_at(&ScopeAsk { text: text.replacen('|', "", 1), caret: at, ask: "columns".into(), sql: true, inputs });
    assert!(of(&columns(&s), "CTE c") == ["client_id", "nom"] && s.notes.is_empty(), "{:?}, notes {:?}", columns(&s), s.notes);
}

#[test]
fn input_schemas_keep_the_table_as_written() {
    let def = serde_json::json!({"type": "Snowflake", "params": {"connection": "sf", "schema": "DKU", "table": "${projectKey}_CLIENTS"}});
    let defs = [("clients".to_string(), def.as_object().unwrap().clone())].into_iter().collect();
    let got = crate::dss::completion::input_schemas(&["clients".into()], &defs, &Default::default());
    assert_eq!(got[0].written, "${projectKey}_CLIENTS");
}
