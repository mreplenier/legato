//! rowfilter_test.go, ported: a filter written in DSS formulas and checked on
//! the rows that come back, and a sample's columns profiled and sorted.

use std::sync::{Arc, Mutex};

use super::*;
use crate::config::{Instance, Role};
use crate::dss::data::{CELL_LIMIT, build_sample};
use crate::dss::fake::{body, fake_dss_q};
use crate::dss::sampleprofile::{ValueCount, profile_column};
use crate::dss::tablesql::ReadSpec;
use crate::dss::{Client, Options};

fn term(column: &str, op: &str, value: &str) -> FilterTerm {
    FilterTerm { column: column.into(), op: op.into(), value: value.into(), values: vec![] }
}

fn filter_schema() -> Vec<Column> {
    vec![Column::new("statut", "string"), Column::new("montant", "double")]
}

fn rows(vals: &[&str]) -> Vec<Vec<String>> {
    vals.iter().map(|v| vec![v.to_string()]).collect()
}

/// A client on a DSS answering `answer` to the query parameters it is sent.
async fn client_q(answer: impl Fn(&HashMap<String, String>) -> String + Send + Sync + 'static) -> Client {
    let url = fake_dss_q(Arc::new(move |_, _, q, _| body(&answer(q)))).await;
    Client::new(Instance { name: "t".into(), url, role: Role::design(), api_key: "k".into(), ..Default::default() }, Options::default()).unwrap()
}

#[test]
fn a_filter_is_written_in_dss_formulas() {
    let got = filter_formula(
        &[term("statut", "eq", r#"dit "oui""#), term("statut", "contains", "PARIS"), term("montant", "ge", "1 234,5"), term("montant", "empty", "")],
        &filter_schema(),
    )
    .unwrap();
    let want = r#"strval("statut") == "dit \"oui\"" && contains(toLowercase(strval("statut")), "paris") && "#.to_string()
        + r#"numval("montant") >= 1234.5 && isBlank(strval("montant"))"#;
    assert_eq!(got, want);
}

#[test]
fn a_filter_that_does_not_fit_the_schema_is_refused() {
    for t in [term("absente", "eq", "x"), term("statut", "gt", "x"), term("montant", "starts", "1"), term("montant", "eq", "beaucoup")] {
        if let Ok(f) = filter_formula(std::slice::from_ref(&t), &filter_schema()) {
            panic!("{t:?}: sent {f}");
        }
    }
}

#[test]
fn the_check_on_returned_rows_leans_towards_accepting() {
    for (t, numeric, v, want) in [
        (term("", "contains", "paris"), false, "PARIS OPERA", true),
        (term("", "eq", "ACTIF"), false, "RESILIE", false),
        (term("", "gt", "9"), true, "10", true),
        (term("", "gt", "9"), true, "8", false),
        // What numval makes of an empty cell is not certain: no alarm.
        (term("", "lt", "9"), true, "", true),
        (term("", "empty", ""), false, "  ", true),
    ] {
        assert_eq!(t.matches(v, numeric), want, "{t:?} on {v:?}");
    }
}

#[tokio::test]
async fn an_instance_that_ignores_the_filter_is_caught() {
    let sent = Arc::new(Mutex::new(String::new()));
    let seen = sent.clone();
    let c = client_q(move |q| {
        *seen.lock().unwrap() = q.get("filter").cloned().unwrap_or_default();
        // Every row, whatever was asked.
        "statut\tmontant\nACTIF\t1\nRESILIE\t2\nACTIF\t3\n".into()
    })
    .await;
    let spec = ReadSpec { filter: vec![term("statut", "eq", "ACTIF")], ..Default::default() };
    let s = c.dataset_sample("P", "d", &filter_schema(), 10, &spec).await.unwrap().sample;
    assert_eq!(*sent.lock().unwrap(), r#"strval("statut") == "ACTIF""#);
    assert!(
        s.filter.as_ref().is_some_and(|f| f.ignored == 1) && s.notes[0].contains("pas été appliqué"),
        "filter={:?} notes={:?}",
        s.filter,
        s.notes
    );
}

#[test]
fn a_column_sorts_as_what_it_holds() {
    let (p, o) = profile_column(&rows(&["10", "", "9", "n/a", "9", "-1"]), 0, true);
    assert_eq!(o.asc, [5, 2, 4, 0, 3, 1]);
    // What is not a number, then the empty cells, last both ways.
    assert_eq!(o.desc, [0, 4, 2, 5, 3, 1]);
    assert!(
        p.min == "-1" && p.max == "10" && p.empty == 1 && p.unreadable == 1 && p.distinct == 4 && !p.unique,
        "profile = {p:?}"
    );
    assert_eq!(p.top, [ValueCount { value: "9".into(), count: 2 }]);
    assert!(p.bins.iter().sum::<usize>() == 4 && p.bins[0] == 1 && *p.bins.last().unwrap() == 1, "bins = {:?}", p.bins);
}

#[test]
fn a_text_column_sorts_without_case() {
    let (_, o) = profile_column(&rows(&["b", "A", "a", "C"]), 0, false);
    assert_eq!(o.asc, [1, 2, 0, 3]);
    let (p, _) = profile_column(&rows(&["x1", "x2", ""]), 0, false);
    assert!(p.unique && p.top.is_empty(), "all different: {p:?}");
}

#[test]
fn a_cut_cell_is_named() {
    let long = "a".repeat(CELL_LIMIT + 5);
    let header = vec!["a".to_string(), "b".to_string()];
    let s = build_sample(&header, &[], vec![vec!["x".into(), "y".into()], vec!["z".into(), long]], false, 10);
    assert_eq!(s.cut, [[1, 1]]);
    assert!(s.profiles.len() == 2 && s.orders.len() == 2, "profiles={} orders={}", s.profiles.len(), s.orders.len());
}

/// A sampling parameter an instance ignores gives the first rows: caught by
/// reading the first rows again and comparing.
#[tokio::test]
async fn a_draw_dss_did_not_make_is_caught() {
    for applies in [false, true] {
        let sent = Arc::new(Mutex::new(String::new()));
        let seen = sent.clone();
        let c = client_q(move |q| {
            let mut out = "statut\tmontant\n".to_string();
            if let Some(s) = q.get("sampling").filter(|s| !s.is_empty()) {
                *seen.lock().unwrap() = s.clone();
                if applies {
                    return out + "RESILIE\t9\nACTIF\t1\n";
                }
            }
            out.push_str("ACTIF\t1\nRESILIE\t2\nACTIF\t3\n");
            out
        })
        .await;
        let spec = ReadSpec { random: true, ..Default::default() };
        let s = c.dataset_sample("P", "d", &filter_schema(), 2, &spec).await.unwrap();
        let sampling = sent.lock().unwrap().clone();
        assert!(
            sampling.contains(r#""RANDOM_FIXED_NB""#) && s.random == applies,
            "applies={applies}: sampling {sampling:?} random {} notes {:?}",
            s.random,
            s.sample.notes
        );
        assert!(applies || s.sample.notes[0].contains("n'a pas appliqué"), "notes {:?}", s.sample.notes);
    }
}

// The Rust's own cases before the port.

#[test]
fn terms_become_one_formula() {
    let schema = vec![Column::new("ville", "string"), Column::new("n", "bigint")];
    let f = filter_formula(&[term("ville", "contains", "PARIS"), term("n", "ge", "1 000,5")], &schema).unwrap();
    assert_eq!(f, r#"contains(toLowercase(strval("ville")), "paris") && numval("n") >= 1000.5"#);
    assert!(filter_formula(&[term("x", "eq", "1")], &schema).is_err());
    assert!(filter_formula(&[term("n", "contains", "1")], &schema).is_err());
    assert!(filter_formula(&[term("n", "eq", "abc")], &schema).is_err());
    assert_eq!(filter_formula(&[term("ville", "empty", "")], &schema).unwrap(), r#"isBlank(strval("ville"))"#);
}

#[test]
fn rows_are_checked_against_the_terms() {
    let header = vec!["n".to_string()];
    let schema = vec![Column::new("n", "double")];
    let rows = vec![vec!["10".to_string()], vec!["9".to_string()], vec![String::new()]];
    assert_eq!(unfiltered(&header, &schema, &rows, &[term("n", "gt", "9")]), 1);
    assert!(term("n", "ne", "1").matches("", true));
    assert!(FilterTerm { op: "in".into(), values: vec!["1721.70".into()], ..Default::default() }.matches("1721.7", true));
}
