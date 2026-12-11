//! storage_test.go, ported: a set of datasets pointed elsewhere, planned then
//! written.

use serde_json::json;

use super::*;
use crate::model::Node;

fn node(id: &str, name: &str, kind: NodeKind, foreign: &str) -> Node {
    Node { id: id.into(), name: name.into(), kind, foreign_project: foreign.into(), ..Default::default() }
}

fn storage_graph() -> Graph {
    let ds = |n: &str| node(n, n, NodeKind::Dataset, "");
    Graph::new(
        "P",
        vec![ds("a"), ds("b"), ds("c"), ds("files"), node("r", "r", NodeKind::Recipe, ""), node("O.x", "x", NodeKind::Dataset, "O")],
        vec![],
    )
}

fn as_obj(v: Value) -> Obj {
    match v {
        Value::Object(o) => o,
        _ => unreachable!(),
    }
}

fn storage_defs() -> Vec<Obj> {
    let pg = |name: &str, conn: &str, schema: &str, managed: bool| {
        json!({"name": name, "type": "PostgreSQL", "managed": managed,
            "params": {"connection": conn, "schema": schema, "table": name, "mode": "table"}})
    };
    [
        pg("a", "pg_dev", "sandbox", true),
        pg("b", "pg_dev", "sandbox", false),
        pg("c", "pg_rec", "shared", false),
        json!({"name": "files", "type": "Filesystem", "params": {"connection": "fs_local", "path": "/sandbox/files"}}),
        json!({"name": "snow", "type": "Snowflake",
            "params": {"connection": "snowflake", "catalog": "A", "schema": "S", "table": "T"}}),
    ]
    .into_iter()
    .map(as_obj)
    .collect()
}

fn refs(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn set(key: &str, value: &str) -> StorageEdit {
    StorageEdit { key: key.into(), value: value.into(), find: String::new() }
}

fn replace(key: &str, find: &str, value: &str) -> StorageEdit {
    StorageEdit { key: key.into(), value: value.into(), find: find.into() }
}

fn none() -> BTreeMap<String, Vec<String>> {
    BTreeMap::new()
}

fn listed() -> BTreeMap<String, Vec<String>> {
    BTreeMap::from([("PostgreSQL".to_string(), refs(&["pg_dev", "pg_rec", "pg_prod"]))])
}

fn plan(names: &[&str], edits: &[StorageEdit], instance: &BTreeMap<String, Vec<String>>) -> StoragePlan {
    plan_storage(&storage_graph(), &storage_defs(), &refs(names), edits, instance).unwrap()
}

/// With no edit, the plan is what the set looks like now: each field it carries,
/// with its values most frequent first, and what is not a dataset counted aside.
#[test]
fn a_storage_survey_says_what_the_set_carries() {
    let plan = plan(&["a", "b", "c", "files", "r"], &[], &none());
    let s = &plan.survey;
    assert!(s.datasets == 4 && s.others == 1, "datasets={} others={}", s.datasets, s.others);
    let keys: Vec<&str> = s.fields.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["connection", "schema", "table", "path"]);
    let conn = &s.fields[0];
    assert!(conn.carried == 4 && conn.values[0].value == "pg_dev" && conn.values[0].count == 2, "connection = {conn:?}");
    assert_eq!(s.fields[1].carried, 3, "schema carried");
    assert!(plan.changing.is_empty() && !s.instance_connections, "a survey changes nothing: {plan:?}");
}

/// A schema set across the set changes the datasets that have one, leaves the
/// one already there quiet, and says why the file dataset is left alone.
#[test]
fn a_storage_plan_sorts_what_changes_from_what_does_not() {
    let plan = plan(&["a", "b", "c", "files", "O.x", "gone"], &[set("schema", "shared")], &none());
    let changing: Vec<String> =
        plan.changing.iter().map(|c| format!("{}:{}>{}", c.name, c.fields[0].from, c.fields[0].to)).collect();
    assert_eq!(changing, ["a:sandbox>shared", "b:sandbox>shared"]);
    let u = &plan.unchanged;
    assert!(
        u.len() == 2 && u[0].already && u[0].name == "c" && u[1].reason.contains("pas de champ « schéma »"),
        "unchanged = {u:?}"
    );
    assert!(plan.refused.len() == 2 && plan.refused[0].reason.contains("projet O"), "refused = {:?}", plan.refused);
    // a is managed: its data stays where it is, and the plan says it.
    assert!(plan.notes.len() == 1 && plan.notes[0].contains("1 dataset managé"), "notes = {:?}", plan.notes);
}

/// A connection the project uses with another type is refused, by name and
/// type; one the project uses with the same type is taken.
#[test]
fn a_connection_of_another_type_is_refused() {
    let plan = plan(&["a", "files"], &[set("connection", "pg_rec")], &none());
    assert!(plan.changing.len() == 1 && plan.changing[0].name == "a", "changing = {:?}", plan.changing);
    assert!(
        plan.refused.len() == 1
            && plan.refused[0].reason.contains("pg_rec est une connexion PostgreSQL et ce dataset est Filesystem"),
        "refused = {:?}",
        plan.refused
    );
}

/// A connection nothing in the project uses is checked against what the
/// instance lists — and when the instance did not list anything, it goes
/// through with a note rather than being either trusted or refused in silence.
#[test]
fn an_unknown_connection_is_checked_or_said_unverified() {
    let edit = [set("connection", "pg_prod")];

    let p = plan(&["a"], &edit, &none());
    assert!(
        p.changing.len() == 1 && p.notes.len() == 2 && p.notes[0].contains("pg_prod : type non vérifié"),
        "unverified: changing={:?} notes={:?}",
        p.changing,
        p.notes
    );

    let p = plan(&["a"], &edit, &listed());
    assert!(
        p.changing.len() == 1 && !p.notes.concat().contains("non vérifié"),
        "listed: changing={:?} notes={:?}",
        p.changing,
        p.notes
    );
    assert!(p.survey.instance_connections, "the instance answered, and the plan should say so");
    let names: Vec<&str> = p.survey.connections.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"pg_prod"), "suggestions = {names:?}");

    let p = plan(&["a"], &[set("connection", "pg_typo")], &listed());
    assert!(
        p.refused.len() == 1 && p.refused[0].reason.contains("aucune connexion PostgreSQL nommée pg_typo"),
        "typo: refused = {:?}",
        p.refused
    );
}

/// A table or a path is each dataset's own: it is changed by replacing a part,
/// and a dataset where that part is absent says so.
#[test]
fn an_object_field_is_replaced_not_set() {
    let (g, defs) = (storage_graph(), storage_defs());
    assert!(
        plan_storage(&g, &defs, &refs(&["a"]), &[set("table", "same_for_all")], &none()).is_err(),
        "setting every table to one name should be refused"
    );
    assert!(plan_storage(&g, &defs, &refs(&["a"]), &[replace("schema", "s", "x")], &none()).is_err(), "a schema is set whole");
    let p = plan(&["a", "files"], &[replace("path", "/sandbox/", "/shared/"), replace("table", "zz", "y")], &none());
    assert!(p.changing.len() == 1 && p.changing[0].fields[0].to == "/shared/files", "changing = {:?}", p.changing);
    assert!(
        p.unchanged.len() == 1 && p.unchanged[0].reason.contains("« zz » absent de a"),
        "unchanged = {:?}",
        p.unchanged
    );
}

fn change(key: &str, from: &str, to: &str) -> FieldChange {
    FieldChange { key: key.into(), from: from.into(), to: to.into(), ..Default::default() }
}

/// The write checks every field still holds what the plan saw before touching
/// any: a dataset changed in DSS in between is refused whole.
#[test]
fn a_storage_write_refuses_what_changed_since_the_plan() {
    let mut def = as_obj(json!({"params": {"connection": "pg_dev", "schema": "other", "extra": 1}}));
    let err = apply_fields(&mut def, &[change("connection", "pg_dev", "pg_rec"), change("schema", "sandbox", "shared")])
        .expect_err("a field changed since the plan");
    assert!(err.to_string().contains("modifié depuis le plan"), "err = {err}");
    assert_eq!(def["params"]["connection"], "pg_dev", "a refused dataset was half written");

    def["params"]["schema"] = json!("sandbox");
    apply_fields(&mut def, &[change("schema", "sandbox", "shared")]).unwrap();
    let params = &def["params"];
    assert!(params["schema"] == "shared" && params["extra"] == 1, "params = {params}");
}

/// A connection the instance lists under another type than the dataset's is
/// refused by that type, even when nothing in the project sits on it — the S3
/// case, whose own type the instance spells differently and answers nothing for.
#[test]
fn a_connection_listed_under_another_type_is_refused() {
    let mut defs = storage_defs();
    defs.push(as_obj(json!({"name": "s3", "type": "S3", "params": {"connection": "s3_lake", "bucket": "b", "path": "/x"}})));
    let g = Graph::new("P", vec![node("s3", "s3", NodeKind::Dataset, "")], vec![]);
    let listed = BTreeMap::from([("PostgreSQL".to_string(), refs(&["pg_new"]))]);
    let p = plan_storage(&g, &defs, &refs(&["s3"]), &[set("connection", "pg_new")], &listed).unwrap();
    assert!(
        p.refused.len() == 1 && p.refused[0].reason.contains("pg_new est une connexion PostgreSQL et ce dataset est S3"),
        "refused = {:?}",
        p.refused
    );
}
