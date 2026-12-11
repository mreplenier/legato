//! The server's variables_test.go, ported: a project's variables shown as
//! resolved, saved one scope at a time on what was read.

use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use serde_json::{Value, json};

use super::*;
use crate::config::Role;
use crate::dss::fake::{body, fake_dss};
use crate::ui::tests::{call, config_for, get, live_with};

/// `variablesDSS`: one project's variables, with a field beside the two scopes
/// that a write built from a struct would drop; the writes kept.
struct VariablesDss {
    state: Arc<Mutex<Value>>,
    puts: Arc<Mutex<Vec<Value>>>,
}

async fn variables_dss() -> (String, VariablesDss) {
    let state = Arc::new(Mutex::new(json!({"standard": {"date_arrete": "2026-06-30"}, "local": {"date_arrete": "2026-09-30"}, "futureField": "kept"})));
    let puts = Arc::new(Mutex::new(Vec::new()));
    let (st, p) = (state.clone(), puts.clone());
    let url = fake_dss(Arc::new(move |m, path, raw| {
        if path == "/public/api/admin/variables/" {
            (StatusCode::FORBIDDEN, r#"{"message":"admin only"}"#).into_response()
        } else if path.ends_with("/variables/") && *m == Method::PUT {
            let v: Value = serde_json::from_str(raw).unwrap();
            p.lock().unwrap().push(v.clone());
            *st.lock().unwrap() = v;
            body("{}")
        } else if path.ends_with("/variables/") {
            body(&st.lock().unwrap().to_string())
        } else if path.contains("/recipes/") {
            body(r#"{"recipe":{"name":"r","type":"sql_query"},"payload":"SELECT * FROM t WHERE d = '${date_arrete}' AND x = ${inconnue}"}"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    (url, VariablesDss { state, puts })
}

async fn put(s: &Server, url: &str, payload: Value) -> (StatusCode, String) {
    call(s, url, Method::PUT, "/api/variables", Some(payload)).await
}

#[tokio::test]
async fn variables_say_what_wins_and_why_the_instance_is_missing() {
    let (dss, _) = variables_dss().await;
    let (s, url) = live_with(config_for(&dss)).await;
    let (status, v) = get(&s, &url, "/api/variables?project=P").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let rows = v["rows"].as_array().cloned().unwrap_or_default();
    assert!(rows.len() == 1 && rows[0]["scope"] == "local" && rows[0]["shadows"].as_array().map_or(0, Vec::len) == 1, "rows = {rows:?}");
    assert!(v["instanceUnread"].as_str().is_some_and(|s| !s.is_empty()), "a 403 on the instance's variables must be said, not read as none: {v}");
    assert!(v["standardEditable"] == true && v["localEditable"] == true, "a design node edits both scopes: {v}");
}

#[tokio::test]
async fn a_variables_save_replaces_only_the_edited_scope() {
    let (dss, d) = variables_dss().await;
    let (s, url) = live_with(config_for(&dss)).await;
    let (_, read) = get(&s, &url, "/api/variables?project=P").await;
    let (status, text) = put(&s, &url, json!({"project": "P", "local": r#"{"date_arrete": "2026-10-31"}"#, "base": {"local": read["local"]}})).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let puts = d.puts.lock().unwrap().clone();
    assert_eq!(puts.len(), 1, "writes");
    let got = &puts[0];
    assert_eq!(got["futureField"], "kept", "a field beside the scopes was dropped by the write");
    assert_eq!(got["standard"]["date_arrete"], "2026-06-30", "the standard scope was touched");
    assert_eq!(got["local"]["date_arrete"], "2026-10-31", "the local scope was not written");
}

#[tokio::test]
async fn a_variables_save_on_a_scope_changed_since_is_refused() {
    let (dss, d) = variables_dss().await;
    let (s, url) = live_with(config_for(&dss)).await;
    let (_, read) = get(&s, &url, "/api/variables?project=P").await;
    d.state.lock().unwrap()["local"] = json!({"date_arrete": "changée ailleurs"});
    let (status, text) = put(&s, &url, json!({"project": "P", "local": r#"{"date_arrete": "x"}"#, "base": {"local": read["local"]}})).await;
    assert!(status == StatusCode::CONFLICT && d.puts.lock().unwrap().is_empty(), "status {status}: {text}, want a refusal and nothing written");
}

#[tokio::test]
async fn a_variables_save_with_broken_json_names_the_line() {
    let (dss, _) = variables_dss().await;
    let (s, url) = live_with(config_for(&dss)).await;
    let (status, text) = put(&s, &url, json!({"project": "P", "local": "{\n \"a\": ,\n}", "base": {"local": "{}"}})).await;
    assert!(status == StatusCode::BAD_REQUEST && text.contains("ligne 2"), "status {status}: {text}");
}

#[test]
fn an_automation_node_edits_its_locals_only() {
    let (std, local, reason) = editability(&Instance { name: "prod".into(), role: Role::automation(), ..Default::default() });
    assert!(!std && local && !reason.is_empty(), "std={std} local={local} reason={reason:?}");
}

#[tokio::test]
async fn a_recipe_says_what_its_variables_resolve_to() {
    let (dss, _) = variables_dss().await;
    let (s, url) = live_with(config_for(&dss)).await;
    let (_, v) = get(&s, &url, "/api/recipe?project=P&name=r").await;
    let vars = v["variables"].as_array().cloned().unwrap_or_default();
    assert!(vars.len() == 2 && vars[0]["value"] == "2026-09-30" && vars[1]["unknown"] == true, "variables = {vars:?}");
}
