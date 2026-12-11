//! sqlerror_test.go, ported: a database's error read back onto the text that
//! was typed.

use serde_json::{Value, json};

use super::*;
use crate::dss::data::{SAMPLE_LIMIT, prepare_query};
use crate::dss::script::prepare_script;

/// Prepares a text the way a run does (`ui::run`'s `run_text`): variables
/// replaced, then one statement wrapped, or every statement of a script.
fn sent_for(typed: &str, vars: Value, script: bool) -> RunText {
    let src = VarSources { local: vars.as_object().cloned().unwrap_or_default(), ..Default::default() };
    let (text, _, missing) = substitute(typed, &src);
    assert!(missing.is_empty(), "missing {missing:?}");
    let stmts = split_statements(&text);
    let (sql, sent) = if script {
        (prepare_script(&stmts, "Snowflake", SAMPLE_LIMIT).unwrap().0.sql, (0..stmts.len()).collect())
    } else {
        (prepare_query(&text, "Snowflake", SAMPLE_LIMIT).unwrap().sql, vec![0])
    };
    RunText { typed: typed.into(), vars: src, substituted: text, sql, sent }
}

/// Line (1-based) and column (0-based) of byte `p` of `s`, as Snowflake counts
/// them on these ASCII lines.
fn line_col(s: &str, p: usize) -> (usize, usize) {
    (s[..p].matches('\n').count() + 1, p - s[..p].rfind('\n').map_or(0, |n| n + 1))
}

/// Snowflake's message for the first occurrence of `word` in what was sent.
fn snowflake_at(sent: &str, word: &str) -> String {
    let (line, col) = line_col(sent, sent.find(word).unwrap());
    format!("SQL compilation error:\nsyntax error line {line} at position {col} unexpected '{word}'.")
}

/// The stretches of the typed text the place marks.
fn marked(typed: &str, place: &Option<ErrorPlace>) -> Vec<String> {
    let units: Vec<u16> = typed.encode_utf16().collect();
    place.iter().flat_map(|p| &p.marks).map(|m| String::from_utf16(&units[m.from..m.to]).unwrap()).collect()
}

fn note(place: &Option<ErrorPlace>) -> &str {
    place.as_ref().map_or("", |p| p.note.as_str())
}

fn no_marks(place: &Option<ErrorPlace>) -> bool {
    place.as_ref().is_some_and(|p| p.marks.is_empty())
}

#[test]
fn an_error_in_the_wrapped_query_is_marked_on_the_typed_word() {
    let typed = "-- les comptes\n/* sur\n deux lignes */\nSELECT id\nFORM comptes\nWHERE d = '${jour}'";
    let rt = sent_for(typed, json!({"jour": "2026-01-01"}), false);
    let place = locate_error(&rt, &snowflake_at(&rt.sql, "FORM"));
    assert_eq!(marked(typed, &place), ["FORM"], "note {:?}", note(&place));
    let p = place.unwrap();
    assert!(p.marks[0].line == 5 && p.note.starts_with("Ligne 5"), "line {}, note {:?}", p.marks[0].line, p.note);
}

#[test]
fn an_error_after_a_variable_keeps_its_place() {
    let typed = "SELECT ${cols}, montant FORM t";
    let rt = sent_for(typed, json!({"cols": "a, b, c, d"}), false);
    let place = locate_error(&rt, &snowflake_at(&rt.sql, "FORM"));
    assert_eq!(marked(typed, &place), ["FORM"], "note {:?}", note(&place));
}

#[test]
fn an_error_in_a_value_marks_the_variable_and_says_so() {
    let typed = "SELECT a FROM ${table} WHERE x = 1";
    let rt = sent_for(typed, json!({"table": "db.sch.t ORDRE"}), false);
    let place = locate_error(&rt, &snowflake_at(&rt.sql, "ORDRE"));
    assert_eq!(marked(typed, &place), ["${table}"], "note {:?}", note(&place));
    assert!(note(&place).contains("dans la valeur de ${table}"), "note {:?}", note(&place));
}

/// Typed short, the query is found out at the wrapper's closing parenthesis.
/// That is the query's end, not something legato wrote.
#[test]
fn a_query_that_stops_short_is_marked_at_its_end() {
    let typed = "SELECT a, b\nFROM comptes WHERE";
    let rt = sent_for(typed, Value::Null, false);
    let (line, _) = line_col(&rt.sql, rt.sql.rfind(')').unwrap());
    let place = locate_error(&rt, &format!("syntax error line {line} at position 0 unexpected ')'."));
    assert_eq!(marked(typed, &place), ["WHERE"], "note {:?}", note(&place));
    assert!(note(&place).contains("fin de l'instruction"), "note {:?}", note(&place));
}

#[test]
fn the_wrapper_itself_is_not_marked() {
    let rt = sent_for("SELECT a FROM t", Value::Null, false);
    let place = locate_error(&rt, "syntax error line 1 at position 0 unexpected 'SELECT'.");
    // Line 1 of what was sent is the wrapper's "SELECT * FROM (".
    assert!(no_marks(&place) && note(&place).contains("autour de la requête"), "{place:?}");
}

/// A script's line may count from the start of the text or of the statement;
/// the word the message quotes is what tells them apart.
#[test]
fn a_scripts_line_is_read_against_the_word_quoted() {
    let typed = "CREATE TEMP TABLE x AS SELECT 1 AS a;\nSELECT a\nFORM x;";
    let rt = sent_for(typed, Value::Null, true);
    let second = rt.sql.find(";\n").unwrap() + 2;
    let in_statement = snowflake_at(&rt.sql[second..], "FORM");
    let whole = snowflake_at(&rt.sql, "FORM");
    assert_ne!(in_statement, whole, "the two readings should differ");
    for msg in [in_statement, whole] {
        let place = locate_error(&rt, &msg);
        assert_eq!(marked(typed, &place), ["FORM"], "{msg}: note {:?}", note(&place));
    }
}

#[test]
fn a_place_that_does_not_hold_the_quoted_word_is_not_marked() {
    let rt = sent_for("SELECT a\nFROM t", Value::Null, false);
    let place = locate_error(&rt, "syntax error line 2 at position 0 unexpected 'WHERE'.");
    assert!(no_marks(&place) && note(&place).contains("ne porte pas « WHERE »"), "{place:?}");
}

#[test]
fn a_postgres_position_counts_characters() {
    let typed = "SELECT 'année', colonne_absente FROM t";
    let rt = sent_for(typed, Value::Null, false);
    let n = rt.sql[..rt.sql.find("colonne_absente").unwrap()].chars().count() + 1;
    let place = locate_error(&rt, &format!("ERROR: column \"colonne_absente\" does not exist\n  Position: {n}"));
    assert_eq!(marked(typed, &place), ["colonne_absente"], "note {:?}", note(&place));
}

/// Snowflake upper-cases the names it reports and drops their quotes.
#[test]
fn an_identifier_is_found_whatever_its_case() {
    let typed = "SELECT c.\"Montant\"\nFROM comptes c";
    let rt = sent_for(typed, Value::Null, false);
    let (line, col) = line_col(&rt.sql, rt.sql.find("c.\"Montant\"").unwrap());
    let msg = format!("SQL compilation error: error line {line} at position {col}\ninvalid identifier 'C.MONTANT'");
    let place = locate_error(&rt, &msg);
    assert_eq!(marked(typed, &place), ["c.\"Montant\""], "note {:?}", note(&place));
}

#[test]
fn a_name_without_position_is_marked_wherever_it_is_written() {
    let typed = "SELECT * FROM db.sch.ventes v -- db.sch.ventes\nJOIN DB.SCH.VENTES w ON 1 = 1 WHERE x = 'db.sch.ventes'";
    let rt = RunText { typed: typed.into(), ..Default::default() };
    let place = locate_error(&rt, "SQL compilation error:\nObject 'DB.SCH.VENTES' does not exist or not authorized.");
    assert_eq!(marked(typed, &place).len(), 2, "marks {:?}, note {:?}", marked(typed, &place), note(&place));
    let place = locate_error(&rt, "Object 'DB.SCH.ACHATS' does not exist or not authorized.");
    assert!(no_marks(&place), "{place:?}");
}

#[test]
fn a_message_without_place_says_nothing() {
    let rt = RunText { typed: "SELECT 1".into(), ..Default::default() };
    let place = locate_error(&rt, "Warehouse 'X' cannot be resumed.");
    assert!(place.is_none(), "{place:?}");
}

#[test]
fn an_accent_before_the_error_counts_in_utf16() {
    let typed = "-- l'année écoulée\nSELECT 'é'\nFORM t";
    let rt = sent_for(typed, Value::Null, false);
    let place = locate_error(&rt, &snowflake_at(&rt.sql, "FORM"));
    assert_eq!(marked(typed, &place), ["FORM"], "note {:?}", note(&place));
}
