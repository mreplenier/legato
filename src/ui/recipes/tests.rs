//! The server's recipeinputs_test.go, ported: a recipe's inputs changed, never
//! into a loop, with what the change leaves in the code said from the text.

use serde_json::json;

use super::*;
use crate::model::{Edge, Node, NodeKind};

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Reading something downstream of the recipe would make the flow a loop.
#[test]
fn an_input_downstream_is_a_loop() {
    let n = |id: &str, kind| Node { id: id.into(), kind, ..Default::default() };
    let g = Graph::new(
        "P",
        vec![n("a", NodeKind::Dataset), n("r", NodeKind::Recipe), n("b", NodeKind::Dataset), n("r2", NodeKind::Recipe), n("c", NodeKind::Dataset), n("z", NodeKind::Dataset)],
        vec![Edge::new("a", "r"), Edge::new("r", "b"), Edge::new("b", "r2"), Edge::new("r2", "c")],
    );
    assert_eq!(downstream_of(&g, "r", &names(&["z", "c"])).as_deref(), Some("c"));
    assert_eq!(downstream_of(&g, "r", &names(&["z"])), None);
}

/// What an input change leaves in the code is said from the text, for a code
/// recipe only.
#[test]
fn code_notes_read_the_text() {
    let rp = |v: serde_json::Value, payload: &str| RecipeAndPayload { recipe: v.as_object().unwrap().clone(), payload: payload.into() };
    let notes = code_notes(&rp(json!({"type": "sql_query"}), r#"SELECT * FROM "DKU"."CLIENTS""#), &names(&["contrats"]), &names(&["P.clients"]));
    assert_eq!(notes.len(), 2, "notes = {notes:?}");
    let visual = code_notes(&rp(json!({"type": "join"}), ""), &names(&["contrats"]), &[]);
    assert!(visual.is_empty(), "a visual recipe has notes about code: {visual:?}");
}
