//! scenariodiff_test.go, ported: one scenario compared on two instances, step
//! by step and field by field.

use serde_json::{Value, json};

use super::*;
use crate::dss::diff::{compare, scenario_state};
use crate::dss::scenarios::set_settings_script;

fn settings_of(payload: &str) -> Obj {
    serde_json::from_str(payload).expect("settings")
}

fn purge_def(version: u32, days: u32) -> ScenarioDefinition {
    let s = r#"{
      "id": "BALE", "name": "Bâle", "type": "step_based", "active": true,
      "versionTag": {"versionNumber": VERSION},
      "triggers": [
        {"id": "t1", "name": "Mensuel", "type": "temporal", "active": true,
         "params": {"frequency": "Monthly", "hour": 3, "minute": 0}}
      ],
      "params": {"reporters": [], "steps": [
        {"id": "s1", "type": "build_flowitem", "name": "RWA",
         "params": {"jobType": "RECURSIVE_BUILD", "builds": [{"type": "DATASET", "itemId": "rwa"}]}},
        {"id": "s2", "type": "exec_sql", "name": "Purge",
         "params": {"connection": "dwh", "sql": "DELETE FROM tmp\nWHERE d < current_date - DAYS"}}
      ]}
    }"#;
    let s = s.replace("VERSION", &version.to_string()).replace("DAYS", &days.to_string());
    ScenarioDefinition { settings: settings_of(&s), ..Default::default() }
}

fn diff(a: &ScenarioDefinition, b: &ScenarioDefinition, opts: DiffOptions) -> ScenarioDiff {
    diff_scenarios("BALE", Some(a), Some(b), "prod", opts)
}

fn params(d: &mut ScenarioDefinition) -> &mut Obj {
    d.settings.get_mut("params").and_then(Value::as_object_mut).unwrap()
}

/// The case the whole drill-down exists for: two SQL steps that read the same
/// in words — « Exécute du SQL » on both sides — and differ in their query.
#[test]
fn a_step_that_reads_the_same_and_is_not_says_which_field_moved() {
    let d = diff(&purge_def(3, 90), &purge_def(3, 30), DiffOptions::default());
    assert!(!d.identical, "two purges with different retention are not identical");
    assert!(d.steps.len() == 2 && d.steps[0].kind == " " && d.steps[1].kind == "~", "steps = {:?}", d.steps);
    let f = &d.steps[1].fields;
    assert!(f.len() == 1 && f[0].path == "params.sql", "fields = {f:?}, want params.sql alone");
    // A query is text of several lines, and is read the way code is.
    let count = |k: &str| f[0].lines.iter().filter(|l| l.kind == k).count();
    assert!(count("+") == 1 && count("-") == 1, "lines = {:?}, want the one line that moved, once each way", f[0].lines);
}

/// The history each instance keeps of its own copy differs by construction,
/// and is named as left out rather than reported or silently dropped.
#[test]
fn the_version_number_is_not_a_difference_but_is_said_to_be_left_out() {
    let d = diff(&purge_def(3, 90), &purge_def(7, 90), DiffOptions::default());
    assert!(d.identical, "diff = {d:?}");
    assert_eq!(d.ignored, ["versionTag"]);
    assert_eq!(d.summary("dev", "prod"), "dev → prod · identiques");
}

/// A step inserted in the middle is one step added, not every step after it
/// changed: steps are aligned, not compared by position.
#[test]
fn a_step_inserted_is_one_step_added() {
    let mut a = purge_def(3, 90);
    let b = purge_def(3, 90);
    let p = params(&mut a);
    let steps = p["steps"].as_array().unwrap().clone();
    p["steps"] = json!([steps[0], {"id": "s9", "type": "send_report", "name": "Rapport"}, steps[1]]);

    let d = diff(&a, &b, DiffOptions::default());
    let kinds: String = d.steps.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(kinds, " + ");
    let added = &d.steps[1];
    assert!(added.here.as_ref().is_some_and(|s| s.index == 2) && added.there.is_none(), "added step = {added:?}");
    let got = d.summary("dev", "prod");
    assert!(got.contains("1 étape de plus ici"), "summary = {got:?}");
}

/// A field this client has never heard of still differs, under its own path —
/// the raw settings are compared, not the reading of them.
#[test]
fn an_unknown_setting_is_compared_under_its_path() {
    let a = purge_def(3, 90);
    let mut b = purge_def(3, 90);
    b.settings.insert("runAsUser".into(), json!("svc_prod"));
    params(&mut b).insert("reporters".into(), json!([{"channel": "mail"}]));

    let d = diff(&a, &b, DiffOptions::default());
    let paths: Vec<String> = d.settings.iter().map(|f| format!("{}{}", f.kind, f.path)).collect();
    // An empty list against a list of objects is two paths — the empty one
    // here, the entry there — which is what they are in the JSON.
    assert_eq!(paths.join(","), "+params.reporters,-params.reporters[0].channel,-runAsUser");
}

/// « We could not look » is not « it matches »: a script unread on one side
/// leaves the scenario not identical, and says where it stopped.
#[test]
fn a_script_unread_on_one_side_is_never_identical() {
    let settings = r#"{"id": "ALERTE", "type": "custom_python", "active": true, "params": {}}"#;
    let a = ScenarioDefinition { settings: settings_of(settings), payload: "x = 1".into(), payload_read: true, ..Default::default() };
    let mut b = ScenarioDefinition { settings: settings_of(settings), ..Default::default() };

    let d = diff_scenarios("ALERTE", Some(&a), Some(&b), "prod", DiffOptions::default());
    assert!(!d.identical && d.script.as_ref().is_some_and(|s| s.note.contains("prod")), "diff = {d:?}");

    (b.payload, b.payload_read) = ("x = 2".into(), true);
    let d = diff_scenarios("ALERTE", Some(&a), Some(&b), "prod", DiffOptions::default());
    assert!(!d.identical && d.script.as_ref().is_some_and(|s| s.lines.len() == 2), "script = {:?}, want one line each way", d.script);
}

/// The flow comparison carries what its words cannot: the purge that reads
/// « Exécute du SQL » on both sides becomes a reason naming its step and field.
#[test]
fn the_flow_comparison_names_a_difference_its_words_cannot_see() {
    let state = |def: ScenarioDefinition| {
        let mut s = scenario_state("BALE", &read_scenario(Some(&def.settings)));
        s.scenario = Some(def);
        s
    };
    let reasons = compare(&state(purge_def(3, 90)), &state(purge_def(3, 30)), "prod", DiffOptions::default());
    assert_eq!(reasons, ["étape 2 « Purge » : params.sql diffère"]);
}

/// The user a scenario runs as differs between design and automation by
/// policy, and a setting leaves it out. Left out is still said: the verdict of
/// « identiques » names the field it did not look at. And runAsync, which
/// starts with the same letters, is not who a scenario runs as.
#[test]
fn run_as_is_waived_only_when_asked_and_then_named() {
    let mut a = purge_def(3, 90);
    let mut b = purge_def(3, 90);
    a.settings.insert("runAsUser".into(), json!("meplenier"));
    b.settings.insert("runAsUser".into(), json!("svc_prod"));
    b.settings.insert("runAsync".into(), json!(true));

    let d = diff(&a, &b, DiffOptions::default());
    assert!(!d.identical && d.settings.len() == 2 && d.waived.is_empty(), "without the setting: settings = {:?}, waived = {:?}", d.settings, d.waived);

    let waive = DiffOptions { ignore_run_as: true };
    let d = diff(&a, &b, waive);
    assert!(d.settings.len() == 1 && d.settings[0].path == "runAsync", "with the setting: settings = {:?}, want runAsync alone", d.settings);
    assert_eq!(d.waived, ["runAsUser"]);

    b.settings.remove("runAsync");
    let d = diff(&a, &b, waive);
    assert!(d.identical, "diff = {d:?}, want identical once run-as is set aside");
}

/// A script the settings carry is compared once, as a script: not a second
/// time as a settings field holding one long string.
#[test]
fn a_script_in_the_settings_is_compared_as_a_script_only() {
    let def = |script: &str| {
        let mut s = settings_of(
            r#"{"id":"R","type":"custom_python","active":true,
              "params":{"customScript":{"script":"","envSelection":{"envMode":"INHERIT"}}}}"#,
        );
        set_settings_script(&mut s, script);
        ScenarioDefinition { settings: s, payload: script.into(), payload_read: true, payload_from: SCRIPT_IN_SETTINGS.into(), ..Default::default() }
    };
    let d = diff_scenarios("R", Some(&def("a\nb")), Some(&def("a\nc")), "prod", DiffOptions::default());
    assert!(d.settings.is_empty(), "settings = {:?}, want the script left to the script comparison", d.settings);
    assert!(!d.identical && d.script.as_ref().is_some_and(|s| s.lines.len() == 3), "script = {:?}", d.script);
}
