//! variables_test.go, ported: which scope a variable is read from, what it
//! hides, and a text with its variables put in.

use super::*;
use serde_json::json;

fn obj(v: Value) -> Obj {
    v.as_object().unwrap().clone()
}

fn test_sources() -> VarSources {
    VarSources {
        project: "SINISTRES".into(),
        standard: obj(json!({"date_arrete": "2026-06-30", "schema_cible": "DKU_DEV", "seuil": 12.0})),
        local: obj(json!({"date_arrete": "2026-09-30", "codes": ["A", "B"]})),
        ..Default::default()
    }
}

#[test]
fn a_local_variable_wins_and_says_what_it_hides() {
    let r = test_sources().lookup("date_arrete");
    assert!(r.scope == SCOPE_LOCAL && r.value == "2026-09-30", "got {r:?}, want the local value");
    assert_eq!(r.shadows, [VarShadow { scope: SCOPE_STANDARD.into(), value: "2026-06-30".into() }], "the standard value named");
}

#[test]
fn a_variable_nobody_defines_is_unknown_and_says_where_it_looked() {
    let mut src = test_sources();
    src.instance_unread = "403".into();
    let r = src.lookup("nulle_part");
    assert!(r.unknown && r.note.contains("d'instance n'ont pas pu être lues"), "got {r:?}, want unknown with the unread instance said");
    src.instance_unread.clear();
    let r = src.lookup("nulle_part");
    assert!(r.unknown && r.note.contains("nulle part"), "got {r:?}, want unknown everywhere");
}

#[test]
fn a_partition_variable_has_no_value_before_the_build() {
    let r = test_sources().lookup("DKU_DST_DATE");
    assert!(r.scope == SCOPE_PARTITION && r.value.is_empty() && !r.unknown, "got {r:?}");
}

#[test]
fn project_key_is_built_in() {
    let r = test_sources().lookup("projectKey");
    assert!(r.scope == SCOPE_BUILTIN && r.value == "SINISTRES", "got {r:?}");
}

#[test]
fn values_that_are_not_text_are_written_as_json_and_said_so() {
    let src = test_sources();
    let r = src.lookup("seuil");
    assert!(r.value == "12" && r.note.is_empty(), "number: {r:?}");
    let r = src.lookup("codes");
    assert!(r.value == r#"["A","B"]"# && !r.note.is_empty(), "list: {r:?}");
}

#[test]
fn used_variables_are_listed_once_with_their_lines() {
    let sql = "SELECT *\nFROM ${schema_cible}.contrats\nWHERE date_effet <= '${date_arrete}'\n  AND date_maj <= '${date_arrete}' AND x > ${seuil}";
    let refs = used_variables(sql, &test_sources());
    let names: Vec<&str> = refs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["schema_cible", "date_arrete", "seuil"]);
    assert_eq!(refs[1].lines, [3, 4], "lines of date_arrete");
}

#[test]
fn substitute_refuses_rather_than_run_with_a_hole() {
    let (out, _, missing) = substitute("WHERE d = '${date_arrete}' AND p = '${DKU_DST_DATE}'", &test_sources());
    assert!(out.is_empty() && missing == ["DKU_DST_DATE"], "out={out:?} missing={missing:?}");
    let (out, _, missing) = substitute("FROM ${schema_cible}.t WHERE d = '${date_arrete}'", &test_sources());
    assert!(missing.is_empty() && out == "FROM DKU_DEV.t WHERE d = '2026-09-30'", "out={out:?} missing={missing:?}");
}

#[test]
fn resolved_rows_cover_every_scope_once() {
    let names: Vec<String> = resolved_rows(&test_sources()).iter().map(|r| format!("{}={}", r.name, r.scope)).collect();
    assert_eq!(names.join(" "), "codes=local date_arrete=local schema_cible=standard seuil=standard");
}

#[test]
fn parse_scope_says_where_the_json_broke() {
    let err = parse_scope("{\n  \"a\": 1,\n  \"b\": \n}").unwrap_err();
    assert!(err.to_string().contains("ligne 4"), "err = {err}, want the line");
    assert!(parse_scope(r#"["a"]"#).is_err(), "a list is not a scope");
    let got = parse_scope(r#"{"n": 12, "s": "x"}"#).unwrap();
    assert_eq!(got["n"], 12, "got {got:?}");
}

#[test]
fn same_scope_ignores_layout_and_order() {
    assert!(same_scope(r#"{"a":1,"b":"x"}"#, "{\n  \"b\": \"x\",\n  \"a\": 1\n}"), "same values, different layout");
    assert!(!same_scope(r#"{"a":1}"#, r#"{"a":2}"#), "different values");
}

#[test]
fn scope_text_of_a_missing_scope_is_an_empty_object() {
    assert_eq!(scope_text(&Obj::new(), "local"), "{}");
}

#[test]
fn substitute_expands_variables_that_use_variables() {
    let src = VarSources {
        local: obj(json!({"db": "${env}_DB", "env": "DEV", "loop_a": "${loop_b}", "loop_b": "${loop_a}", "hole": "${nowhere}_x"})),
        ..Default::default()
    };
    let (out, refs, missing) = substitute("FROM ${db}.t", &src);
    assert!(out == "FROM DEV_DB.t" && missing.is_empty() && refs.len() == 2, "out={out:?} refs={refs:?} missing={missing:?}");
    assert_eq!(substitute("${hole}", &src).2, ["nowhere"], "the inner variable named");
    let (out, _, missing) = substitute("${loop_a}", &src);
    assert!(out.is_empty() && !missing.is_empty(), "a variable that refers to itself must be refused, got {out:?} {missing:?}");
}

#[test]
fn a_declared_instance_variable_fills_in_what_the_key_cannot_read() {
    let mut src = VarSources {
        standard: obj(json!({"db": "${snowflake_env}_DB"})),
        declared: BTreeMap::from([("snowflake_env".to_string(), "DEV".to_string())]),
        instance_unread: "réservées aux administrateurs".into(),
        ..Default::default()
    };
    let (out, refs, missing) = substitute("FROM ${db}", &src);
    assert!(out == "FROM DEV_DB" && missing.is_empty(), "out={out:?} missing={missing:?}");
    assert!(refs[1].name == "snowflake_env" && refs[1].scope == SCOPE_DECLARED, "refs = {refs:?}, want the declared value named as such");
    src.instance = obj(json!({"snowflake_env": "PRD"}));
    let r = src.lookup("snowflake_env");
    assert!(r.value == "PRD" && r.shadows.len() == 1, "a value DSS gave must win: {r:?}");
}

// The Rust's own cases before the port.
#[test]
fn a_local_variable_hides_a_standard_one_and_says_so() {
    let src = VarSources {
        project: "P".into(),
        local: obj(json!({"d": "2024", "n": 12})),
        standard: obj(json!({"d": "2023", "l": [1, "<"]})),
        ..Default::default()
    };
    let d = src.lookup("d");
    assert_eq!((d.scope.as_str(), d.value.as_str()), ("local", "2024"));
    assert_eq!(d.shadows, vec![VarShadow { scope: "standard".into(), value: "2023".into() }]);
    assert_eq!(src.lookup("n").value, "12");
    assert_eq!(src.lookup("l").value, "[1,\"\\u003c\"]");
    assert_eq!(src.lookup("projectKey").scope, "builtin");
    assert!(src.lookup("zz").unknown);
    assert_eq!(src.lookup("DKU_DST_date").scope, "partition");
}

#[test]
fn substitution_expands_values_and_refuses_what_it_cannot() {
    let src = VarSources {
        local: obj(json!({"db": "${env}_DB", "env": "PROD", "me": "${me}"})),
        ..Default::default()
    };
    let (out, refs, missing) = substitute("select * from ${db}.t -- ${env}", &src);
    assert_eq!(out, "select * from PROD_DB.t -- PROD");
    assert!(missing.is_empty());
    assert_eq!(refs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["db", "env"]);
    assert_eq!(substitute("${nope}", &src).2, vec!["nope"]);
    assert_eq!(substitute("${me}", &src).2, vec!["me"]);
}

#[test]
fn scopes_compare_by_value() {
    assert!(same_scope("{\"a\": 12, \"b\": [1]}", "{ \"b\":[1],\"a\":12.0 }"));
    assert_eq!(scope_text(&obj(json!({"local": {"b": 1, "a": "x"}})), "local"), "{\n  \"a\": \"x\",\n  \"b\": 1\n}");
    assert_eq!(scope_text(&Obj::new(), "local"), "{}");
    assert!(parse_scope("[1]").is_err());
    assert!(parse_scope("{\"a\":1} x").unwrap_err().to_string().contains("après"));
    assert!(parse_scope("{\n  \"a\": }").unwrap_err().to_string().contains("ligne 2"));
    // The positions the Go client gave for the same texts.
    assert_eq!(parse_scope("{bad").unwrap_err().to_string(), "JSON illisible ligne 1, colonne 3");
    assert_eq!(parse_scope("{\n  \"a\": 1,\n  \"b\": \n}").unwrap_err().to_string(), "JSON illisible ligne 4, colonne 2");
    assert_eq!(parse_scope("{\"a\": tru}").unwrap_err().to_string(), "JSON illisible ligne 1, colonne 11");
    assert_eq!(parse_scope("{\"é\": x}").unwrap_err().to_string(), "JSON illisible ligne 1, colonne 9");
    assert_eq!(parse_scope("{").unwrap_err().to_string(), "JSON illisible : unexpected EOF");
}
