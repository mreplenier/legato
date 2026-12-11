//! scenarios_test.go of the server, ported: one named change applied to a
//! scenario's settings as DSS sent them.

use serde_json::json;

use super::*;

fn settings(v: Value) -> Obj {
    v.as_object().unwrap().clone()
}

fn update(v: Value) -> ScenarioUpdate {
    serde_json::from_value(v).unwrap()
}

fn refused(r: Result<bool, Refused>) -> String {
    match r {
        Err(Refused::Bad(m)) => format!("bad: {m}"),
        Err(Refused::Stale(m)) => format!("stale: {m}"),
        Ok(c) => format!("ok: {c}"),
    }
}

fn apply(s: &mut Obj, change: Value) -> String {
    refused(apply_change(s, &update(change)))
}

fn steps(s: &Obj) -> &Vec<Value> {
    s["params"]["steps"].as_array().unwrap()
}

/// The point of reaching into the map rather than rebuilding it: everything
/// this client has never heard of goes back exactly as DSS sent it.
#[test]
fn a_change_leaves_everything_else_untouched() {
    let payload = json!({
      "id": "NUIT", "active": false, "type": "step_based",
      "aFieldThisVersionInvented": {"nested": [1, 2, {"deep": true}]},
      "params": {"steps": [{"type": "build_flowitem", "enabled": true}], "reporters": [{"type": "mail", "recipients": ["x@y.z"]}]}
    });
    let mut s = settings(payload.clone());
    assert_eq!(apply(&mut s, json!({"active": true})), "ok: true");
    assert_eq!(s["active"], true);
    // Everything but the one field is byte-for-byte what came in.
    let mut before = settings(payload);
    s.remove("active");
    before.remove("active");
    assert_eq!(s, before, "the rest of the definition changed");
}

/// Asking for a change that is already the state is not a change: writing it
/// anyway puts a new version of the scenario in the project's history.
#[test]
fn setting_active_to_what_it_already_is_writes_nothing() {
    assert_eq!(apply(&mut settings(json!({"id": "S", "active": true})), json!({"active": true})), "ok: false");
}

/// Both spellings are kept in step: leaving a stale "disabled" beside a fresh
/// "enabled" makes the result depend on which one the instance reads first.
#[test]
fn toggling_a_step_keeps_both_spellings_in_step() {
    let mut s = settings(json!({"id": "S", "params": {"steps": [{"type": "build_flowitem", "enabled": true, "disabled": false}]}}));
    assert_eq!(apply(&mut s, json!({"step": {"index": 1, "enabled": false}})), "ok: true");
    let step = &steps(&s)[0];
    assert!(step["enabled"] == false && step["disabled"] == true, "step = {step}, want both spellings agreeing that it is off");
}

#[test]
fn a_step_out_of_range_is_refused() {
    let mut s = settings(json!({"id": "S", "params": {"steps": [{"type": "build_flowitem", "enabled": true}]}}));
    let got = apply(&mut s, json!({"step": {"index": 4, "enabled": false}}));
    assert!(got.starts_with("bad: "), "want a refusal naming the count, not a silent no-op: {got}");
}

/// A trigger whose shape was never read cannot have an hour written into it:
/// that is how a trigger of a kind this client does not know gets quietly
/// rewritten into one it does.
#[test]
fn a_trigger_with_no_readable_shape_refuses_the_change() {
    let mut s = settings(json!({"id": "S", "triggers": [{"type": "custom_python"}]}));
    let got = apply(&mut s, json!({"trigger": {"index": 1, "hour": 3}}));
    assert!(got.starts_with("bad: "), "want a refusal rather than a params map invented for it: {got}");
    assert!(s["triggers"][0].get("params").is_none(), "the refusal must not have left a params map behind");
}

#[test]
fn a_trigger_hour_is_written_where_it_was_read() {
    let mut s = settings(json!({"id": "S", "triggers": [
      {"type": "temporal", "params": {"repeatFrequencyUnit": "DAILY", "hour": 2, "minute": 0, "kept": "yes"}}]}));
    assert_eq!(apply(&mut s, json!({"trigger": {"index": 1, "hour": 4, "minute": 30}})), "ok: true");
    let p = &s["triggers"][0]["params"];
    assert!(p["hour"] == 4 && p["minute"] == 30, "params = {p}, want 04:30");
    assert!(p["kept"] == "yes" && p["repeatFrequencyUnit"] == "DAILY", "params = {p}, want the rest of the trigger untouched");
}

#[test]
fn an_empty_update_is_refused() {
    let empty = update(json!({}));
    assert!(!empty.names_a_change(), "an empty update names a change");
    assert!(apply(&mut settings(json!({"id": "S"})), json!({})).starts_with("bad: "), "want a refusal rather than a save of nothing");
}

/// On a real instance a step carries no on/off state: writing one would write a
/// field the instance does not read, a switch that seems to work and does
/// nothing.
#[test]
fn toggling_a_step_with_no_such_field_is_refused() {
    let mut s = settings(json!({"id": "S", "params": {"steps": [{"type": "build_flowitem", "id": "build_x", "params": {"builds": [{"itemId": "x"}]}}]}}));
    let got = apply(&mut s, json!({"step": {"index": 1, "enabled": false}}));
    assert!(got.starts_with("bad: "), "want a refusal rather than a field invented for it: {got}");
    assert!(steps(&s)[0].get("enabled").is_none(), "the refusal must not have left an enabled field behind");
}

fn build_step_def() -> Obj {
    settings(json!({"id": "S", "params": {"steps": [
      {"type": "build_flowitem", "id": "build_1", "name": "Step #1", "maxRetriesOnFail": 0,
       "runConditionType": "RUN_IF_STATUS_MATCH",
       "params": {"jobType": "RECURSIVE_BUILD", "refreshHiveMetastore": true,
                  "builds": [{"itemId": "clients", "partitionsSpec": "", "type": "DATASET"}]}},
      {"type": "send_report", "id": "report", "params": {}}
    ]}}))
}

fn builds(s: &Obj) -> &Vec<Value> {
    steps(s)[0]["params"]["builds"].as_array().unwrap()
}

/// Adding an object copies the shape of an item already there rather than
/// writing one: an item carries more than the name, and a copy keeps it.
#[test]
fn adding_an_object_copies_the_shape_of_one_already_there() {
    let mut s = build_step_def();
    assert_eq!(apply(&mut s, json!({"objects": {"index": 1, "add": "contrats", "kind": "DATASET"}})), "ok: true");
    let b = builds(&s);
    assert_eq!(b.len(), 2, "builds = {b:?}");
    assert!(b[1]["itemId"] == "contrats" && b[1]["type"] == "DATASET", "added = {}", b[1]);
    assert!(b[1].get("partitionsSpec").is_some(), "la forme du modèle n'a pas été copiée : partitionsSpec manque");
    assert_eq!(b[0]["itemId"], "clients", "l'ajout a modifié l'item qui lui servait de modèle");
}

/// An object of another project is written in two halves, as DSS expects.
#[test]
fn adding_a_cross_project_object_splits_the_ref() {
    let mut s = build_step_def();
    apply(&mut s, json!({"objects": {"index": 1, "add": "AUTRE.table", "kind": "DATASET"}}));
    let added = builds(&s).last().unwrap();
    assert!(added["projectKey"] == "AUTRE" && added["itemId"] == "table", "added = {added}, want the two halves");
}

/// With nothing to copy, the change is refused — the same rule as creating a
/// scenario without a model.
#[test]
fn adding_to_a_step_that_builds_nothing_refuses() {
    let mut s = settings(json!({"id": "S", "params": {"steps": [{"type": "build_flowitem", "params": {"jobType": "RECURSIVE_BUILD"}}]}}));
    let got = apply(&mut s, json!({"objects": {"index": 1, "add": "clients", "kind": "DATASET"}}));
    assert!(got.starts_with("bad: "), "want a refusal rather than an item written from nothing: {got}");
}

#[test]
fn dropping_an_object_leaves_the_others() {
    let mut s = build_step_def();
    apply(&mut s, json!({"objects": {"index": 1, "add": "contrats"}}));
    assert_eq!(apply(&mut s, json!({"objects": {"index": 1, "drop": "clients"}})), "ok: true");
    let b = builds(&s);
    assert!(b.len() == 1 && b[0]["itemId"] == "contrats", "builds = {b:?}, want contrats alone");
}

/// The mode is written where the instance put it: two spellings would leave a
/// scenario with two modes, and which one wins would be DSS's call.
#[test]
fn the_mode_is_written_where_it_was_read() {
    let mut s = build_step_def();
    apply(&mut s, json!({"mode": {"index": 1, "mode": "RECURSIVE_FORCED_BUILD"}}));
    let p = &steps(&s)[0]["params"];
    assert_eq!(p["jobType"], "RECURSIVE_FORCED_BUILD");
    assert!(p.get("buildMode").is_none(), "une seconde orthographe a été introduite");
    assert_eq!(p["refreshHiveMetastore"], true, "le reste des paramètres a bougé");
}

/// Duplicating a step copies it whole — the only way to add one without
/// writing a payload nobody saw DSS accept — and gives it its own identity.
#[test]
fn duplicating_a_step_keeps_its_shape_and_changes_its_identity() {
    let mut s = build_step_def();
    assert_eq!(apply(&mut s, json!({"copy": {"index": 1}})), "ok: true");
    assert_eq!(steps(&s).len(), 3);
    let (original, clone) = (&steps(&s)[0], &steps(&s)[1]);
    assert_ne!(clone["id"], original["id"], "la copie a gardé l'identifiant de son modèle");
    assert_eq!(clone["runConditionType"], "RUN_IF_STATUS_MATCH", "la copie a perdu un champ que ce client ne lit pas");
    // And changing the copy does not touch the original.
    s["params"]["steps"][1]["params"]["jobType"] = json!("AUTRE");
    assert_eq!(steps(&s)[0]["params"]["jobType"], "RECURSIVE_BUILD", "la copie partage ses paramètres avec son modèle");
}

#[test]
fn moving_a_step_reorders_them() {
    let mut s = build_step_def();
    apply(&mut s, json!({"move": {"index": 1, "to": 2}}));
    assert!(steps(&s)[0]["type"] == "send_report" && steps(&s)[1]["type"] == "build_flowitem", "order = {:?}", steps(&s));
}

#[test]
fn removing_a_step_leaves_the_others() {
    let mut s = build_step_def();
    apply(&mut s, json!({"remove": {"index": 1}}));
    assert!(steps(&s).len() == 1 && steps(&s)[0]["type"] == "send_report", "steps = {:?}", steps(&s));
}

/// A step whose parameters were not read is not given any: creating the map to
/// write into would invent the half of the step that matters.
#[test]
fn a_step_with_no_readable_params_refuses_the_change() {
    let mut s = settings(json!({"id": "S", "params": {"steps": [{"type": "build_flowitem"}]}}));
    let got = apply(&mut s, json!({"mode": {"index": 1, "mode": "RECURSIVE_BUILD"}}));
    assert!(got.starts_with("bad: "), "want a refusal: {got}");
    assert!(steps(&s)[0].get("params").is_none(), "le refus a laissé une carte de paramètres derrière lui");
}

/// A code step's query is written where the read found it, and everything
/// else in the step goes back as it came.
#[test]
fn a_code_step_is_written_where_its_code_was_read() {
    let payload = json!({"id": "S", "params": {"steps": [
      {"type": "build_flowitem", "params": {"builds": []}},
      {"type": "exec_sql", "name": "Purge", "params": {"connection": "dwh", "sql": "DELETE FROM t", "extraConf": [1]}}]}});
    let mut s = settings(payload.clone());
    assert_eq!(apply(&mut s, json!({"code": {"index": 2, "text": "DELETE FROM u", "was": "DELETE FROM t"}})), "ok: true");
    let mut want = payload["params"]["steps"][1]["params"].clone();
    want["sql"] = json!("DELETE FROM u");
    assert_eq!(steps(&s)[1]["params"], want);
    // The same text again is not a save.
    assert_eq!(apply(&mut s, json!({"code": {"index": 2, "text": "DELETE FROM u"}})), "ok: false", "same text: want nothing written");
}

/// Somebody changed the query in DSS since the editor opened: the keystroke
/// here does not get to overwrite it.
#[test]
fn a_code_edit_made_against_an_older_text_is_refused_as_stale() {
    let mut s = settings(json!({"id": "S", "params": {"steps": [{"type": "custom_python", "params": {"script": "x = 2"}}]}}));
    let got = apply(&mut s, json!({"code": {"index": 1, "text": "x = 3", "was": "x = 1"}}));
    assert!(got.starts_with("stale: "), "want a stale refusal: {got}");
    assert_eq!(steps(&s)[0]["params"]["script"], "x = 2", "the text DSS holds was replaced anyway");
}

/// A code step whose text is not where this client looks is not given one,
/// and a step that is not code has no code to replace.
#[test]
fn code_is_never_written_under_a_key_that_was_not_read() {
    let payload = json!({"id": "S", "params": {"steps": [
      {"type": "exec_sql", "params": {"query": "SELECT 1"}},
      {"type": "build_flowitem", "params": {"builds": []}}]}});
    let mut s = settings(payload.clone());
    for i in [1, 2] {
        let got = apply(&mut s, json!({"code": {"index": i, "text": "SELECT 2"}}));
        assert!(got.starts_with("bad: "), "step {i}: want a refusal: {got}");
    }
    assert_eq!(s, settings(payload), "settings changed");
}

// The Rust's own cases before the port.

#[test]
fn a_step_without_an_on_off_field_is_not_given_one() {
    let mut s = settings(json!({"params": {"steps": [{"type": "build_flowitem", "params": {}}]}}));
    let got = refused(apply_change(&mut s, &update(json!({"step": {"index": 1, "enabled": false}}))));
    assert!(got.starts_with("bad: étape 1 : cette instance ne porte pas"), "{got}");
    assert!(!s["params"]["steps"][0].as_object().unwrap().contains_key("enabled"));

    let mut s = settings(json!({"params": {"steps": [{"enabled": true, "disabled": false}]}}));
    assert_eq!(refused(apply_change(&mut s, &update(json!({"step": {"index": 1, "enabled": false}})))), "ok: true");
    assert_eq!(s["params"]["steps"][0], json!({"enabled": false, "disabled": true}));
}

// A build item carries fields beyond the name; with none to copy, adding
// one is refused rather than invented.
#[test]
fn an_object_is_added_as_a_copy_of_an_item_already_built() {
    let mut s = settings(json!({"params": {"steps": [{"params": {"builds": []}}]}}));
    let got = refused(apply_change(&mut s, &update(json!({"objects": {"index": 1, "add": "x"}}))));
    assert!(got.contains("ne construit encore rien"), "{got}");

    let mut s = settings(json!({"params": {"steps": [{"params": {"builds": [
        {"itemId": "a", "type": "DATASET", "partitionsSpec": "", "projectKey": "P"}
    ]}}]}}));
    assert_eq!(refused(apply_change(&mut s, &update(json!({"objects": {"index": 1, "add": "b"}})))), "ok: true");
    assert_eq!(s["params"]["steps"][0]["params"]["builds"][1], json!({"itemId": "b", "type": "DATASET", "partitionsSpec": ""}));
    // Already there under the flow's spelling: nothing to do.
    assert_eq!(refused(apply_change(&mut s, &update(json!({"objects": {"index": 1, "add": "P.a"}})))), "ok: false");
}

#[test]
fn a_code_step_edited_in_dss_meanwhile_is_not_overwritten() {
    let mut s = settings(json!({"params": {"steps": [{"type": "exec_sql", "params": {"sql": "select 1"}}]}}));
    let got = refused(apply_change(&mut s, &update(json!({"code": {"index": 1, "text": "select 2", "was": "select 0"}}))));
    assert!(got.starts_with("stale: étape 1"), "{got}");
    assert_eq!(s["params"]["steps"][0]["params"]["sql"], "select 1");
}
