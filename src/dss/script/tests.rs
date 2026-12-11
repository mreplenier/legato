//! script_test.go, ported: a script sent in one go, its last read limited and
//! its writes named.

use super::*;
use crate::dss::data::split_statements;

fn prepare(text: &str) -> (PreparedQuery, Vec<Statement>) {
    prepare_script(&split_statements(text), "Snowflake", 100).unwrap_or_else(|e| panic!("{text:?} refused: {e}"))
}

fn indices(writes: &[Statement]) -> Vec<usize> {
    writes.iter().map(|w| w.index).collect()
}

#[test]
fn a_script_keeps_its_session_statements_and_limits_only_the_last() {
    let (p, writes) = prepare("SET d = '2026-01-01';\nCREATE TEMPORARY TABLE tmp AS SELECT 1 AS n;\nSELECT n FROM tmp;\nDROP TABLE IF EXISTS tmp;\nSELECT n FROM tmp");
    let want = "SET d = '2026-01-01';\nCREATE TEMPORARY TABLE tmp AS SELECT 1 AS n;\nSELECT n FROM tmp;\nDROP TABLE IF EXISTS tmp;\nSELECT * FROM (\nSELECT n FROM tmp\n) app_apercu LIMIT 101";
    assert!(p.sql == want && p.bounded && writes.is_empty(), "sent {:?} bounded={} writes={writes:?}", p.sql, p.bounded);
}

/// Nothing is refused: what can change more than the session is named, in
/// order, and sent as written when it is asked for.
#[test]
fn a_script_names_what_changes_more_than_its_session() {
    for (name, text, want) in [
        ("insert", "INSERT INTO t VALUES (1);\nSELECT 1", vec![1]),
        ("persistent", "CREATE TABLE t AS SELECT 1;\nSELECT * FROM t", vec![1]),
        ("transient", "CREATE TRANSIENT TABLE t AS SELECT 1;\nSELECT * FROM t", vec![1]),
        ("drop of a real", "DROP TABLE t;\nSELECT 1", vec![1]),
        ("drop before", "DROP TABLE tmp;\nCREATE TEMP TABLE tmp AS SELECT 1;\nSELECT * FROM tmp", vec![1]),
        ("hidden in a set", "SET x = (DELETE FROM t);\nSELECT 1", vec![1]),
        ("two of them", "DELETE FROM t;\nSELECT 1;\nALTER TABLE t ADD COLUMN c INT;\nSELECT 2", vec![1, 3]),
        ("a write last", "SET x = 1;\nINSERT INTO t SELECT 1", vec![2]),
    ] {
        let (p, writes) = prepare(text);
        assert_eq!(indices(&writes), want, "{name}");
        if name == "a write last" {
            assert_eq!(p.sql, "SET x = 1;\nINSERT INTO t SELECT 1", "a write is sent as it is, not wrapped");
        }
    }
}

#[test]
fn a_word_inside_a_string_is_not_a_write() {
    let (_, writes) = prepare("SET s = 'DELETE';\nSELECT 'DROP' AS w");
    assert!(writes.is_empty(), "{writes:?}");
}

/// What the console is mostly used for: looking at what is there before
/// writing the query. None of it changes anything, so none of it asks first.
#[test]
fn the_catalogues_statements_are_reads_and_never_asked() {
    for text in [
        "SHOW TABLES IN SCHEMA ANALYTICS.PUBLIC",
        "USE SCHEMA ANALYTICS.PUBLIC;\nSHOW TABLES",
        "DESCRIBE TABLE ANALYTICS.PUBLIC.CLIENTS",
        "DESC TABLE clients",
        "EXPLAIN SELECT * FROM clients",
        "SHOW GRANTS ON TABLE clients",
        "LIST @stage",
    ] {
        let (p, writes) = prepare(text);
        assert!(writes.is_empty() && p.bounded, "{text:?}: writes {writes:?} bounded {}", p.bounded);
    }
    // A look that hides a write is still a write.
    assert_eq!(prepare("EXPLAIN INSERT INTO t SELECT 1").1.len(), 1, "an EXPLAIN naming an INSERT must be named");
}
