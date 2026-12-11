//! completion_test.go, ported: what a recipe's inputs offer the editor to
//! complete — their tables and columns, or why not.

use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::dss::variables::VarSources;

#[test]
fn input_schemas_offer_tables_and_columns() {
    let def = |v: serde_json::Value| v.as_object().unwrap().clone();
    let defs = HashMap::from([
        (
            "clients".to_string(),
            def(json!({"type": "Snowflake", "params": {"connection": "snow", "catalog": "AN", "schema": "DKU", "table": "CLIENTS"},
                "schema": {"columns": [{"name": "client_id", "type": "bigint"}]}})),
        ),
        ("vide".to_string(), def(json!({"type": "Filesystem", "params": {"connection": "fs"}}))),
    ]);
    let inputs: Vec<String> = ["clients", "vide", "perdu"].iter().map(|s| s.to_string()).collect();
    let got = input_schemas(&inputs, &defs, &VarSources::default());
    assert_eq!(got.len(), 3);
    let c = &got[0];
    assert!(c.table == r#""AN"."DKU"."CLIENTS""# && c.columns.len() == 1 && c.columns[0].r#type == "bigint", "clients = {c:?}");
    assert!(got[1].table.is_empty() && !got[1].note.is_empty() && !got[2].note.is_empty(), "vide = {:?}, perdu = {:?}", got[1], got[2]);
}
