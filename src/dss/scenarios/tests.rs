//! scenarios_test.go, ported: what a scenario's settings say, and what the
//! scenarios cover of the flow.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::dss::fake::{body, client};
use crate::model::{Edge, Node, NodeKind};

fn settings(payload: &str) -> Obj {
    serde_json::from_str(payload).expect("settings")
}

fn view(payload: &str) -> ScenarioView {
    read_scenario(Some(&settings(payload)))
}

const NIGHTLY: &str = r#"{
  "id": "NUIT", "name": "Nuit", "type": "step_based", "active": true,
  "triggers": [
    {"type": "temporal", "active": true,
     "params": {"repeatFrequencyUnit": "DAILY", "hour": 2, "minute": 0}}
  ],
  "params": {"steps": [
    {"id": "s1", "type": "build_flowitem", "name": "Socle",
     "params": {"buildMode": "RECURSIVE_BUILD",
                "builds": [{"type": "DATASET", "itemId": "sinistres_scores"},
                           {"type": "DATASET", "itemId": "kpi_agence"}]}},
    {"id": "s2", "type": "send_report", "name": "Rapport"},
    {"id": "s3", "type": "custom_python", "name": "Post-traitement"}
  ]}
}"#;

#[test]
fn a_scenario_says_what_it_builds_and_what_it_could_not_read() {
    let v = view(NIGHTLY);
    assert!(v.id == "NUIT" && v.active, "scenario = {v:?}, want the active NUIT");
    assert_eq!(v.builds, ["kpi_agence", "sinistres_scores"], "sorted");
    assert!(v.partial, "a scenario holding a python step covers more than it can name, and has to say so");
    assert_eq!(v.steps.len(), 3);
    assert_eq!(v.steps[0].effect, StepEffect::Builds);
    // The mode is in the summary: "builds it" and "rebuilds it from scratch"
    // are different facts about the same table.
    assert!(v.steps[0].summary.contains("ce qui manque en amont"), "summary = {:?}", v.steps[0].summary);
    // Understood and idle is not the same as not understood.
    assert!(v.steps[1].effect == StepEffect::NoBuild && v.steps[1].reason.is_empty(), "step 2 = {:?}", v.steps[1]);
    assert!(v.steps[2].effect == StepEffect::Unread && !v.steps[2].reason.is_empty(), "step 3 = {:?}", v.steps[2]);
}

/// A disabled step covers nothing, and does not make the scenario partial
/// either — what is not running cannot be writing.
#[test]
fn a_disabled_step_neither_builds_nor_obscures() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"build_flowitem","enabled":false,
       "params":{"builds":[{"itemId":"clients"}]}},
      {"type":"custom_python","enabled":false}
    ]}}"#);
    assert!(v.builds.is_empty(), "builds = {:?}, want none: the step is switched off", v.builds);
    assert!(!v.partial, "a disabled python step writes nothing, so it hides nothing");
    assert!(!v.steps[0].enabled, "the step's own state must still say it is off");
}

/// A build step that names nothing this client can resolve is a gap, not a
/// build of nothing.
#[test]
fn a_build_step_that_names_nothing_is_a_gap() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"build_flowitem","params":{"buildMode":"RECURSIVE_BUILD"}}
    ]}}"#);
    assert_eq!(v.steps[0].effect, StepEffect::Unread);
    assert!(v.partial, "the scenario's coverage is partial when a build step is unreadable");
}

/// A step may build another project's object, spelled as the flow spells it.
#[test]
fn a_cross_project_build_keeps_the_flow_spelling() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"build_flowitem","params":{"builds":[
        {"type":"DATASET","projectKey":"SOURCE","itemId":"clients"}]}}
    ]}}"#);
    assert_eq!(v.builds, ["SOURCE.clients"]);
}

#[test]
fn a_chained_scenario_is_read() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"run_scenario","params":{"scenarioId":"AVAL"}}
    ]}}"#);
    assert_eq!(v.steps[0].scenarios, ["AVAL"]);
    assert_eq!(v.steps[0].effect, StepEffect::NoBuild, "what AVAL builds is AVAL's to say");
}

/// A schedule is phrased only when the fields found add up to one.
#[test]
fn a_trigger_is_named_rather_than_given_an_hour_it_does_not_have() {
    for (name, params, summary, reason) in [
        ("quotidien", r#"{"repeatFrequencyUnit":"DAILY","hour":2,"minute":0}"#, "Tous les jours à 02h00", false),
        ("toutes les 4 heures", r#"{"repeatFrequencyUnit":"HOURLY","repeatFrequency":4}"#, "Toutes les 4 heures", false),
        ("hebdomadaire", r#"{"repeatFrequencyUnit":"WEEKLY","daysOfWeek":["MONDAY","FRIDAY"],"hour":6,"minute":30}"#, "Le lundi, vendredi à 06h30", false),
        ("unité inconnue", r#"{"repeatFrequencyUnit":"FORTNIGHTLY","hour":2,"minute":0}"#, "À 02h00", true),
        ("rien de lisible", "{}", "Déclencheur temporel", true),
    ] {
        let v = view(&format!(r#"{{"id":"S","triggers":[{{"type":"temporal","params":{params}}}]}}"#));
        let t = &v.triggers[0];
        assert_eq!(t.summary, summary, "{name}");
        assert_eq!(!t.reason.is_empty(), reason, "{name}: reason = {:?}", t.reason);
    }
}

/// A trigger type this client has never seen is named, not given a schedule.
#[test]
fn an_unknown_trigger_type_is_named_not_phrased() {
    let v = view(r#"{"id":"S","triggers":[{"type":"custom_python","active":true}]}"#);
    let t = &v.triggers[0];
    assert!(!t.reason.is_empty(), "an unread period has to say so");
    assert!(!(t.summary.contains('h') && t.summary.contains('0')), "summary = {:?}, want no invented hour", t.summary);
}

/// A scenario whose body is a script declares nothing about the flow.
#[test]
fn a_script_scenario_says_it_cannot_be_read() {
    let v = view(r#"{"id":"S","name":"S","type":"custom_python","active":true}"#);
    assert!(v.partial && !v.note.is_empty(), "view = {v:?}, want it marked partial with a note");
    assert!(v.builds.is_empty(), "builds = {:?}, want none claimed", v.builds);
}

/// The outcome is nested under `result`, or at the root; one that carries it
/// nowhere comes back unmarked, because an empty outcome read as a success is
/// how a failing nightly build goes unnoticed.
#[tokio::test]
async fn a_runs_outcome_is_found_wherever_it_sits() {
    for (name, payload, want) in [
        ("sous result", r#"{"runId":"r1","result":{"outcome":"FAILED"}}"#, "FAILED"),
        ("à la racine", r#"{"runId":"r1","outcome":"success"}"#, "SUCCESS"),
        ("nulle part", r#"{"runId":"r1"}"#, ""),
    ] {
        let answer = format!("[{payload}]");
        let c = client(Arc::new(move |_, _, _| body(&answer))).await;
        let runs = c.scenario_runs("P", "S", 5).await.expect("runs");
        assert!(runs.len() == 1 && runs[0].outcome == want, "{name}: runs = {runs:?}, want outcome {want:?}");
    }
}

fn views(payloads: &[&str]) -> Vec<ScenarioView> {
    payloads.iter().map(|p| view(p)).collect()
}

/// clients is a source: a recipe writes actifs, nothing writes clients.
fn coverage_graph() -> Graph {
    let node = |id: &str, kind| Node { id: id.into(), name: id.into(), kind, ..Default::default() };
    Graph::new(
        "P",
        vec![node("clients", NodeKind::Dataset), node("compute_actifs", NodeKind::Recipe), node("actifs", NodeKind::Dataset), node("compute_kpi", NodeKind::Recipe), node("kpi", NodeKind::Dataset)],
        vec![Edge::new("clients", "compute_actifs"), Edge::new("compute_actifs", "actifs"), Edge::new("actifs", "compute_kpi"), Edge::new("compute_kpi", "kpi")],
    )
}

/// A source table nobody builds is a source table, not an orphan.
#[test]
fn an_object_no_recipe_produces_is_not_an_orphan() {
    let cov = coverage_of(Some(&coverage_graph()), &views(&[r#"{"id":"NUIT","active":true,"params":{"steps":[
           {"type":"build_flowitem","params":{"builds":[{"itemId":"actifs"}]}}]}}"#]));
    assert_eq!(cov.orphans, ["kpi"], "kpi alone — clients has no producer");
    assert_eq!(cov.by_object.get("actifs").map(Vec::as_slice), Some(&["NUIT".to_string()][..]));
}

/// A scenario that is switched off declares what it would build and builds
/// nothing.
#[test]
fn an_inactive_scenario_covers_nothing() {
    let cov = coverage_of(Some(&coverage_graph()), &views(&[r#"{"id":"ETEINT","active":false,"params":{"steps":[
           {"type":"build_flowitem","params":{"builds":[{"itemId":"actifs"},{"itemId":"kpi"}]}}]}}"#]));
    assert!(cov.by_object.is_empty(), "coverage = {:?}, want nothing covered", cov.by_object);
    assert_eq!(cov.orphans.len(), 2, "orphans = {:?}, want both built objects", cov.orphans);
}

/// The orphan list is a list of candidates, not a proof, and the reason is
/// the scenarios whose steps could not be read.
#[test]
fn orphans_carry_the_scenarios_that_might_disprove_them() {
    let cov = coverage_of(Some(&coverage_graph()), &views(&[r#"{"id":"OPAQUE","active":true,"params":{"steps":[{"type":"custom_python"}]}}"#]));
    assert_eq!(cov.unsure, ["OPAQUE"]);
    assert_eq!(cov.orphans.len(), 2, "both — but the list is a question, not an answer");
}

/// Two scenarios building the same object both appear, in id order.
#[test]
fn an_object_built_twice_names_both() {
    let cov = coverage_of(
        Some(&coverage_graph()),
        &views(&[
            r#"{"id":"B","active":true,"params":{"steps":[{"type":"build_flowitem","params":{"builds":[{"itemId":"kpi"}]}}]}}"#,
            r#"{"id":"A","active":true,"params":{"steps":[{"type":"build_flowitem","params":{"builds":[{"itemId":"kpi"}]}}]}}"#,
        ]),
    );
    assert_eq!(cov.by_object["kpi"], ["A", "B"]);
}

/// A new scenario is a copy of one that already works here, with the identity
/// and the history removed — and everything else carried over untouched.
#[test]
fn a_copied_scenario_keeps_the_shape_and_drops_the_identity() {
    let payload = r#"{
      "id": "NUIT", "name": "Nuit", "type": "step_based", "active": true,
      "versionTag": {"versionNumber": 7}, "lastRun": {"outcome": "SUCCESS"},
      "aFieldThisVersionInvented": {"deep": [1, 2]},
      "triggers": [{"type": "temporal", "params": {"hour": 2}}],
      "params": {"steps": [{"type": "build_flowitem"}]}
    }"#;
    let src = settings(payload);
    let out = clean_scenario(&src, "NUIT_BIS", "Nuit bis");
    assert!(out["id"] == "NUIT_BIS" && out["name"] == "Nuit bis", "identity = {}/{}", out["id"], out["name"]);
    for gone in ["versionTag", "lastRun"] {
        assert!(!out.contains_key(gone), "{gone} survived the copy");
    }
    assert!(out.contains_key("aFieldThisVersionInvented"), "a field this client does not know was dropped");
    assert!(out["type"] == "step_based" && out.contains_key("triggers") && out.contains_key("params"), "out = {out:?}");
    // Created switched off.
    assert_eq!(out["active"], false);
    // And the model is untouched.
    assert_eq!(src["id"], "NUIT", "the copy modified its model");
}

/// Nothing to copy is an answer, not a gap to be filled with a template.
#[tokio::test]
async fn creating_with_no_model_refuses() {
    let reached = Arc::new(AtomicBool::new(false));
    let r = reached.clone();
    let c = client(Arc::new(move |_, _, _| {
        r.store(true, Ordering::SeqCst);
        body("{}")
    }))
    .await;
    let err = c.new_scenario("P", "", "NEW", "New").await.expect_err("a refusal");
    assert!(err.to_string().contains("aucun scénario à copier"), "err = {err}");
    assert!(!reached.load(Ordering::SeqCst), "a refusal must not have reached the instance");
}

// What a real instance said: each of these corrected a guess of this client.

/// The build mode is under jobType.
#[test]
fn the_build_mode_is_read_from_job_type() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"build_flowitem","name":"Step #1","params":{
         "jobType":"RECURSIVE_FORCED_BUILD","autoUpdateSchemaBeforeEachRecipeRun":false,
         "builds":[{"itemId":"extraction","partitionsSpec":"","type":"DATASET"}]}}]}}"#);
    assert!(v.steps[0].summary.contains("tout l'amont, de force"), "summary = {:?}", v.steps[0].summary);
}

/// The change trigger is called ds_modified, and what it watches is under
/// `watches`.
#[test]
fn the_change_trigger_is_read_under_its_real_name() {
    let v = view(r#"{"id":"S","triggers":[{"type":"ds_modified","active":true,"delay":900,
      "params":{"triggerWhenAllFire":false,
                "watches":[{"itemId":"extraction","partitionsSpec":"","type":"DATASET"}]}}]}"#);
    let t = &v.triggers[0];
    assert_eq!(t.datasets, ["extraction"]);
    assert!(t.reason.is_empty(), "reason = {:?}, want none: this one was read", t.reason);
}

/// Monthly is phrased when the instance says which week ("Monthly", not
/// "MONTHLY").
#[test]
fn a_monthly_trigger_is_phrased_when_the_week_is_given() {
    let v = view(r#"{"id":"S","triggers":[{"type":"temporal","params":{
      "frequency":"Monthly","monthlyRunOn":"FIRST_WEEK","hour":6,"minute":0,
      "daysOfWeek":["MONDAY"],"timezone":"SERVER"}}]}"#);
    let t = &v.triggers[0];
    assert!(t.summary == "Tous les mois, la première semaine à 06h00" && t.reason.is_empty(), "trigger = {t:?}");
}

/// And when it does not, the day stays unread rather than invented.
#[test]
fn a_monthly_trigger_with_no_week_keeps_its_day_unread() {
    assert!(!view(r#"{"id":"S","triggers":[{"type":"temporal","params":{"frequency":"Monthly"}}]}"#).triggers[0].reason.is_empty());
}

/// No step of the four projects probed carries enabled or disabled: a switch
/// that seems to work and writes nothing is worse than none.
#[test]
fn a_step_with_no_on_off_field_is_not_toggleable() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"build_flowitem","id":"build_x","name":"Step #1","maxRetriesOnFail":0,
       "runConditionType":"RUN_IF_STATUS_MATCH","params":{"builds":[{"itemId":"x"}]}}]}}"#);
    assert!(!v.steps[0].toggleable, "the instance carries no such field");
    // And it still counts as on, because it runs.
    assert!(v.steps[0].enabled && v.builds.len() == 1, "step = {:?}, builds = {:?}", v.steps[0], v.builds);
}

#[test]
fn a_step_that_carries_the_field_is_toggleable() {
    assert!(view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"build_flowitem","enabled":true,"params":{"builds":[{"itemId":"x"}]}}]}}"#)
    .steps[0]
        .toggleable);
}

/// A code step carries its code, with where it was found; one whose code is
/// elsewhere says so rather than showing an empty query.
#[test]
fn a_code_step_carries_its_code_or_says_where_it_stopped() {
    let v = view(r#"{"id":"S","type":"step_based","params":{"steps":[
      {"type":"exec_sql","params":{"connection":"dwh","sql":"DELETE FROM t"}},
      {"type":"custom_python","params":{"script":"run()"}},
      {"type":"exec_sql","params":{"query":"SELECT 1"}},
      {"type":"build_flowitem","params":{"builds":[{"itemId":"a"}]}}]}}"#);
    let sql = v.steps[0].code.as_ref().expect("sql code");
    assert!(sql.field == "sql" && sql.text == "DELETE FROM t" && sql.connection == "dwh" && sql.language == "sql", "sql = {sql:?}");
    let py = v.steps[1].code.as_ref().expect("python code");
    assert!(py.field == "script" && py.text == "run()" && py.language == "python", "python = {py:?}");
    let lost = v.steps[2].code.as_ref().expect("a note");
    assert!(lost.field.is_empty() && !lost.note.is_empty(), "unfound = {lost:?}, want no field and a note");
    assert!(v.steps[3].code.is_none(), "build step code = {:?}", v.steps[3].code);
    // Carrying its code does not make a step read: what it writes is still
    // undeclared.
    assert!(v.steps[0].effect == StepEffect::Unread && v.partial, "effect = {:?}, partial = {}", v.steps[0].effect, v.partial);
}

/// The payload endpoint may answer with the text or with {"script": text};
/// anything else is said rather than guessed.
#[test]
fn a_payload_is_read_in_either_shape_and_otherwise_says_why() {
    for (raw, text, from) in [
        (r#""x = 1""#, "x = 1", SCRIPT_ENDPOINT_TEXT),
        (r#"{"script": "x = 1", "extension": "py"}"#, "x = 1", SCRIPT_ENDPOINT_OBJECT),
        (r#"{"code": "x = 1"}"#, "", ""),
        ("[1]", "", ""),
    ] {
        let (t, f, note) = read_payload(&serde_json::from_str(raw).unwrap());
        assert!(t == text && f == from, "{raw}: text {t:?} from {f:?}, want {text:?} from {from:?}");
        assert_eq!(f.is_empty(), !note.is_empty(), "{raw}: note {note:?}, want one exactly when nothing was read");
    }
}

/// A script is replaced in the settings only where one was read there.
#[test]
fn set_settings_script_writes_only_where_it_read() {
    let mut with = settings(r#"{"params":{"customScript":{"script":"a","envSelection":{}}}}"#);
    assert!(set_settings_script(&mut with, "b"), "refused a script that was there");
    assert_eq!(settings_script(&with), Some("b"));
    let mut without = settings(r#"{"params":{"reporters":[]}}"#);
    assert!(!set_settings_script(&mut without, "b"), "wrote a script into settings that had none");
    assert!(without["params"].get("customScript").is_none(), "created customScript");
}
