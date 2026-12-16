//! scenariomap_test.go, ported: the map of what scenarios run and trigger.

use super::*;
use crate::dss::scenarios::read_scenario;

fn map_of(defs: &[&str]) -> ScenarioMap {
    let views: Vec<ScenarioView> = defs.iter().map(|d| read_scenario(Some(&serde_json::from_str(d).expect("settings")))).collect();
    map_scenarios(&views, &Options::default())
}

/// The two links a scenario declares — running another, and building what
/// another watches — are read in both directions, and the dataset between two
/// scenarios is a node of its own.
#[test]
fn the_map_reads_calls_and_dataset_triggers() {
    let m = map_of(&[
        r#"{"id":"NUIT","name":"Nuit","type":"step_based","active":true,
          "triggers":[{"type":"temporal","params":{"frequency":"Daily","hour":2,"minute":0}}],
          "params":{"steps":[
            {"type":"build_flowitem","params":{"builds":[{"itemId":"scores"}]}},
            {"type":"run_scenario","params":{"scenarioId":"EXPORT"}},
            {"type":"run_scenario","params":{"scenarioId":"DISPARU"}}]}}"#,
        r#"{"id":"EXPORT","type":"step_based","active":true,"params":{"steps":[]}}"#,
        r#"{"id":"ALERTE","type":"step_based","active":false,
          "triggers":[{"type":"ds_modified","params":{"watches":[{"itemId":"scores"},{"itemId":"src"}]}}],
          "params":{"steps":[]}}"#,
        r#"{"id":"SEUL","type":"step_based","active":true,"params":{"steps":[]}}"#,
    ]);
    let nuit = &m.deps["NUIT"];
    assert!(nuit.calls.len() == 1 && nuit.calls[0].scenario == "EXPORT", "calls = {:?}", nuit.calls);
    assert_eq!(nuit.missing, ["DISPARU"], "the scenario the step runs and the listing lacks");
    let export = &m.deps["EXPORT"];
    assert!(export.called_by.len() == 1 && export.called_by[0].scenario == "NUIT", "called_by = {:?}", export.called_by);
    let alerte = &m.deps["ALERTE"];
    assert!(
        alerte.triggered_by.len() == 1 && alerte.triggered_by[0].scenario == "NUIT" && alerte.triggered_by[0].via == "scores",
        "triggered_by = {:?}",
        alerte.triggered_by
    );
    // Declared, and switched off: ALERTE is inactive, so the link does not fire.
    assert!(alerte.triggered_by[0].off, "a trigger on an inactive scenario was drawn as firing");
    assert_eq!(alerte.sources, ["src"], "the watched dataset nobody builds");
    assert_eq!(m.alone, ["SEUL"]);
    let by_id: HashMap<&str, &MapNode> = m.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    for id in ["s:NUIT", "s:EXPORT", "s:ALERTE", "d:scores", "d:src", "x:DISPARU"] {
        assert!(by_id.contains_key(id), "node {id} missing from the map");
    }
    assert!(!by_id.contains_key("s:SEUL"), "an unlinked scenario was drawn");
    let n = by_id["s:NUIT"];
    assert!(!n.when.is_empty() && n.w > 0.0 && n.down.join(",") == "d:scores,s:ALERTE,s:EXPORT,x:DISPARU", "NUIT = {n:?}");
    assert_eq!(by_id["s:ALERTE"].up.join(","), "d:scores,d:src,s:NUIT");
    assert_eq!(m.links.len(), 5, "links");
}

/// A step in code may run any scenario and declares none: the scenario says
/// so, rather than being drawn as calling nothing.
#[test]
fn a_scenario_with_code_is_marked_partial_on_the_map() {
    let m = map_of(&[
        r#"{"id":"A","type":"step_based","active":true,"params":{"steps":[
          {"type":"custom_python","params":{"script":"x"}},
          {"type":"run_scenario","params":{"scenarioId":"B"}}]}}"#,
        r#"{"id":"B","type":"step_based","active":true,"params":{"steps":[]}}"#,
    ]);
    assert!(m.deps["A"].partial, "A holds a Python step and is not marked");
    assert!(m.nodes.iter().find(|n| n.id == "s:A").is_some_and(|n| n.partial), "node A is not marked partial");
}
