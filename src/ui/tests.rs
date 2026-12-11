//! The server against a fake DSS, over real sockets.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::config::{Config, Instance, Role};
use crate::dss::build::Activity;
use crate::dss::fake::{Fake, FakeQ, body, fake_dss, fake_dss_q};
use crate::dss::timeline::{CHANGE_CHANGED, CHANGE_DELETED, Changes, ObjectChange};
use crate::model::{Graph, Node as GNode, NodeKind};

/// A chain alternating datasets and recipes, which is the shape DSS produces.
fn synthetic_flow(n: usize) -> String {
    let name = |i: usize| format!("obj{i:04}");
    let mut nodes = serde_json::Map::new();
    for i in 0..n {
        let mut nd = json!({
            "ref": name(i),
            "type": if i % 2 == 0 { "COMPUTABLE_DATASET" } else { "RUNNABLE_RECIPE" },
            "predecessors": if i > 0 { vec![name(i - 1)] } else { vec![] },
            "successors": if i + 1 < n { vec![name(i + 1)] } else { vec![] },
        });
        if i % 2 == 1 {
            nd["recipeType"] = json!("python");
        }
        nodes.insert(name(i), nd);
    }
    json!({"nodes": nodes}).to_string()
}

/// The usual fake: a flow of `n` objects, no zones, two projects. `hits`
/// counts graph reads only.
fn flow_of(n: usize, hits: Arc<AtomicUsize>) -> Fake {
    Arc::new(move |_, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            hits.fetch_add(1, Ordering::SeqCst);
            body(&synthetic_flow(n))
        } else if path.ends_with("/projects/") {
            body(r#"[{"projectKey":"SALES","name":"Sales"},{"projectKey":"RISK","name":"Risk"}]"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

pub(crate) fn config_for(url: &str) -> Config {
    Config {
        default_instance: "dev".into(),
        instances: vec![Instance { name: "dev".into(), url: url.into(), role: Role::design(), api_key: "test-key".into(), ..Default::default() }],
        ..Default::default()
    }
}

/// The server under test, listening, and its address.
pub(crate) async fn live(dss_url: &str) -> (Server, String) {
    live_with(config_for(dss_url)).await
}

/// The same, on an automation node.
pub(crate) async fn live_read_only(dss_url: &str) -> (Server, String) {
    let mut cfg = config_for(dss_url);
    cfg.instances[0].role = Role::automation();
    live_with(cfg).await
}

pub(crate) async fn live_with(cfg: Config) -> (Server, String) {
    let s = Server::new(cfg, None).unwrap();
    let ln = listen(0).await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    let srv = s.clone();
    tokio::spawn(async move { srv.serve(ln, std::future::pending()).await.unwrap() });
    (s, url)
}

pub(crate) async fn call(s: &Server, url: &str, method: Method, path: &str, payload: Option<Value>) -> (StatusCode, String) {
    let mut req = reqwest::Client::new().request(method, format!("{url}{path}")).header("X-Legato-Token", s.token());
    if let Some(p) = payload {
        req = req.json(&p);
    }
    let resp = req.send().await.unwrap();
    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap();
    (status, resp.text().await.unwrap())
}

pub(crate) async fn get(s: &Server, url: &str, path: &str) -> (StatusCode, Value) {
    let (status, text) = call(s, url, Method::GET, path, None).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

// A local server is reachable from any page the user has open, so an
// unauthenticated call must be refused outright.
#[tokio::test]
async fn the_api_requires_the_session_token_and_our_origin() {
    let dss = fake_dss(flow_of(4, Default::default())).await;
    let (s, url) = live(&dss).await;
    let c = reqwest::Client::new();
    let none = c.get(format!("{url}/api/instances")).send().await.unwrap();
    assert_eq!(none.status(), 403);
    let wrong = c.get(format!("{url}/api/instances")).header("X-Legato-Token", "nope").send().await.unwrap();
    assert_eq!(wrong.status(), 403);
    let foreign = c
        .get(format!("{url}/api/instances"))
        .header("X-Legato-Token", s.token())
        .header("Origin", "https://evil.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);
    let mine = c.get(format!("{url}/api/instances")).header("X-Legato-Token", s.token()).header("Origin", url.clone()).send().await.unwrap();
    assert_eq!(mine.status(), 200);
}

#[tokio::test]
async fn the_page_carries_its_token_and_announces_every_module() {
    let (s, url) = live("http://unused").await;
    let page = reqwest::get(format!("{url}/")).await.unwrap().text().await.unwrap();
    assert!(page.contains(&format!("window.LEGATO_TOKEN = \"{}\"", s.token())));
    assert!(!page.contains("{{"), "a template action was left in the page");
    assert!(page.contains("window.LEGATO_HOLD = false"));
    assert!(page.contains(r#"window.LEGATO_INSTANCES = {"instances":[{"name":"dev""#));
    for m in ["app.js", "flow.js", "api.js"] {
        assert!(page.contains(&format!(r#"<link rel="modulepreload" href="/static/{m}">"#)), "{m} not announced");
    }
    let js = reqwest::get(format!("{url}/static/app.js")).await.unwrap();
    assert_eq!(js.headers()["content-type"], "text/javascript; charset=utf-8");
    assert!(js.text().await.unwrap().contains("import"));
    assert_eq!(reqwest::get(format!("{url}/static/nope.js")).await.unwrap().status(), 404);
}

#[tokio::test]
async fn the_flow_arrives_laid_out_and_is_cached_until_a_refresh() {
    let hits = Arc::new(AtomicUsize::new(0));
    let dss = fake_dss(flow_of(12, hits.clone())).await;
    let (s, url) = live(&dss).await;

    let (status, resp) = get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(status, 200, "{resp}");
    assert_eq!(resp["projectKey"], "SALES");
    let nodes = resp["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 12);
    assert_eq!(resp["stats"]["nodeCount"], 12);
    assert_eq!(resp["stats"]["edgeCount"], 11);
    // A chain gives one layer per node.
    assert_eq!(resp["stats"]["layerCount"], 12);
    for n in nodes {
        assert!(n["kind"] == "dataset" || n["kind"] == "recipe", "{n}");
        assert!(n["w"].as_f64().unwrap() > 0.0 && !n["name"].as_str().unwrap().is_empty());
    }
    let after_first = hits.load(Ordering::SeqCst);

    let (_, cached) = get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(hits.load(Ordering::SeqCst), after_first, "the second call should be served from cache");
    assert_eq!(cached["stats"]["cached"], true, "a cached response says so");

    get(&s, &url, "/api/flow?project=SALES&refresh=1").await;
    assert!(hits.load(Ordering::SeqCst) > after_first, "refresh=1 reads DSS again");

    let (status, _) = get(&s, &url, "/api/flow").await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn a_refusal_from_dss_arrives_with_what_to_do() {
    let forbidden = fake_dss(Arc::new(|_, _, _| (StatusCode::FORBIDDEN, r#"{"message":"not authorized"}"#).into_response())).await;
    let (s, url) = live(&forbidden).await;
    let (status, resp) = get(&s, &url, "/api/flow?project=SECRET").await;
    assert_eq!(status, 403);
    assert!(resp["hint"].as_str().unwrap().contains("READ_CONF"));

    let missing = fake_dss(Arc::new(|_, _, _| (StatusCode::NOT_FOUND, r#"{"message":"no such project"}"#).into_response())).await;
    let (s, url) = live(&missing).await;
    let (status, resp) = get(&s, &url, "/api/flow?project=nope").await;
    assert_eq!(status, 404);
    assert!(!resp["hint"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn the_listing_says_who_the_key_is() {
    let dss = fake_dss(Arc::new(|_, path, _| {
        if path.ends_with("/auth/info") {
            body(r#"{"authIdentifier":"u01385"}"#)
        } else if path.ends_with("/projects/") {
            body(r#"[{"projectKey":"A","ownerLogin":"u01385","ownerDisplayName":"Ada Lovelace"},{"projectKey":"B","ownerLogin":"x"}]"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    let (status, resp) = get(&s, &url, "/api/projects").await;
    assert_eq!(status, 200, "{resp}");
    assert_eq!(resp["projects"].as_array().unwrap().len(), 2);
    assert_eq!(resp["me"], json!({"login": "u01385", "name": "Ada Lovelace"}));
}

#[tokio::test]
async fn a_build_of_several_objects_starts_one_job() {
    let started = Arc::new(AtomicUsize::new(0));
    let sent = Arc::new(std::sync::Mutex::new(Value::Null));
    let (st, se) = (started.clone(), sent.clone());
    let dss = fake_dss(Arc::new(move |method, path, raw| {
        if path.ends_with("/jobs/") && method == Method::POST {
            st.fetch_add(1, Ordering::SeqCst);
            *se.lock().unwrap() = serde_json::from_str(raw).unwrap();
            body(r#"{"id":"Build_1"}"#)
        } else if path.ends_with("/flow/graph/") {
            body(
                r#"{"nodes":{
                  "src":{"ref":"src","type":"COMPUTABLE_DATASET","successors":["clean"],"predecessors":[]},
                  "clean":{"ref":"clean","type":"RUNNABLE_RECIPE","recipeType":"sql_query","successors":["out"],"predecessors":["src"]},
                  "out":{"ref":"out","type":"COMPUTABLE_DATASET","successors":[],"predecessors":["clean"]}}}"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    // "out" twice over: once by name, once as what the recipe writes. One
    // job, and one target in it.
    let req = json!({"project": "SALES", "objects": ["src", "clean", "out"], "mode": "RECURSIVE_FORCED_BUILD"});
    let (status, resp) = call(&s, &url, Method::POST, "/api/build", Some(req)).await;
    assert_eq!(status, 200, "{resp}");
    assert_eq!(started.load(Ordering::SeqCst), 1);
    let sent = sent.lock().unwrap().clone();
    assert_eq!(sent["outputs"].as_array().unwrap().len(), 2, "{sent}");
    assert_eq!(sent["type"], "RECURSIVE_FORCED_BUILD");
    let resp: Value = serde_json::from_str(&resp).unwrap();
    assert_eq!(resp["jobId"], "Build_1");
    assert_eq!(resp["targets"], json!(["src", "out"]));
}

#[tokio::test]
async fn nothing_is_built_on_an_automation_node() {
    let mut cfg = config_for("http://unused");
    cfg.instances[0].role = Role::automation();
    let s = Server::new(cfg, None).unwrap();
    let ln = listen(0).await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    let srv = s.clone();
    tokio::spawn(async move { srv.serve(ln, std::future::pending()).await.unwrap() });
    let (status, resp) = call(&s, &url, Method::POST, "/api/build", Some(json!({"project": "P", "object": "x", "mode": "RECURSIVE_BUILD"}))).await;
    assert_eq!(status, 403);
    assert!(resp.contains("lecture seule"), "{resp}");
}

// A build's steps and the flow do not have to spell an object the same way,
// and on a real instance they do not: the job says SPIDER.clients where the
// flow says clients.
#[test]
fn a_builds_steps_take_the_flows_own_names() {
    let g = Graph::new(
        "SPIDER",
        vec![
            GNode { id: "clients".into(), name: "clients".into(), kind: NodeKind::Dataset, ..Default::default() },
            GNode { id: "AUTRE.tarifs".into(), name: "tarifs".into(), kind: NodeKind::Dataset, foreign_project: "AUTRE".into(), ..Default::default() },
        ],
        vec![],
    );
    let act = |id: &str, target: &str| Activity { id: id.into(), target: target.into(), ..Default::default() };
    let mut acts = vec![act("a1", "SPIDER.clients"), act("a2", "AUTRE.tarifs"), act("a3", "ailleurs"), act("a4", "")];
    assert_eq!(flow::align_targets(&g, "SPIDER", &mut acts), 2);
    let targets: Vec<&str> = acts.iter().map(|a| a.target.as_str()).collect();
    // Left as DSS spelled it: it may be an object this flow simply does not
    // hold, and renaming it to something absent would only hide that.
    assert_eq!(targets, ["clients", "AUTRE.tarifs", "ailleurs", ""]);
}

#[test]
fn a_change_lights_the_card_of_its_own_kind_only() {
    let g = Graph::new(
        "P",
        vec![
            GNode { id: "x".into(), kind: NodeKind::Dataset, ..Default::default() },
            GNode { id: "compute_x".into(), kind: NodeKind::Recipe, ..Default::default() },
            GNode { id: "gone".into(), kind: NodeKind::Dataset, ..Default::default() },
        ],
        vec![],
    );
    let change = |t: &str, id: &str, kind: &str| ObjectChange { r#type: t.into(), id: id.into(), kind: kind.into(), ..Default::default() };
    let mut c = Changes {
        objects: vec![
            change("DATASET", "x", CHANGE_CHANGED),
            change("RECIPE", "x", CHANGE_CHANGED),
            change("SCENARIO", "compute_x", CHANGE_CHANGED),
            change("DATASET", "gone", CHANGE_DELETED),
        ],
        ..Default::default()
    };
    changes::place_on_flow(&mut c, Some(&g));
    let refs: Vec<&str> = c.objects.iter().map(|o| o.r#ref.as_str()).collect();
    assert_eq!(refs, ["x", "", "", ""]);
}

#[test]
fn an_out_of_bounds_calibration_keeps_the_table_as_measured() {
    let cal = crate::layout::calibration_width();
    assert_eq!(flow::flow_scale(""), 1.0);
    assert_eq!(flow::flow_scale("-3"), 1.0);
    assert_eq!(flow::flow_scale(&(cal * 1000.0).to_string()), 1.0);
    assert!((flow::flow_scale(&(cal * 1.1).to_string()) - 1.1).abs() < 1e-9);
}

#[tokio::test]
async fn preferences_survive_a_new_server_and_name_the_lanes() {
    let dir = std::env::temp_dir().join(format!("legato-prefs-{}", rand::random::<u64>()));
    let path = dir.join("ui.json");
    let (first, url) = live("http://unused").await;
    first.keep_prefs_in(path.clone());
    for p in [
        json!({"key": "legato.slot", "value": "720"}),
        json!({"key": "legato.recent.dev", "value": "[\"RISQUE\"]"}),
        json!({"key": "legato.slot", "value": null}),
        json!({"key": "lane:dev/RISQUE/#EECC00", "value": "Rolling history"}),
        json!({"key": "lane:dev/OTHER/#eecc00", "value": "Not this one"}),
        json!({"key": "lane:dev/RISQUE/#00aa00", "value": ""}),
    ] {
        let (status, _) = call(&first, &url, Method::PUT, "/api/prefs", Some(p)).await;
        assert_eq!(status, 200);
    }
    let (status, _) = call(&first, &url, Method::PUT, "/api/prefs", Some(json!({"value": "x"}))).await;
    assert_eq!(status, 400);

    let second = Server::new(config_for("http://unused"), None).unwrap();
    second.keep_prefs_in(path);
    let got = second.prefs.snapshot();
    assert!(!got.contains_key("legato.slot"), "a forgotten key came back: {got:?}");
    assert_eq!(got["legato.recent.dev"], r#"["RISQUE"]"#);
    let lanes = second.lane_names("dev", "RISQUE");
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes["#eecc00"], "Rolling history");
    let _ = std::fs::remove_dir_all(dir);
}

/// Opens the page's socket and returns it with the handshake's status line.
async fn hold_session(url: &str, token: &str, origin: &str) -> (tokio::net::TcpStream, u16) {
    let host = url.trim_start_matches("http://");
    let mut conn = tokio::net::TcpStream::connect(host).await.unwrap();
    let req = format!(
        "GET /api/session?token={token} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\n\r\n"
    );
    conn.write_all(req.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if conn.read(&mut byte).await.unwrap() == 0 {
            break;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    let status: u16 = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    if status == 101 {
        // The accept value for this key is the one RFC 6455 gives as its example.
        assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
    }
    (conn, status)
}

async fn fired_within(sig: &Signal, d: Duration) -> bool {
    tokio::time::timeout(d, sig.wait()).await.is_ok()
}

// A browser tab says nothing when it closes; the socket is what tells the
// server its page is gone.
#[tokio::test]
async fn the_last_page_leaving_ends_the_session() {
    let (s, url) = live("http://unused").await;
    let left = s.abandoned(Duration::from_secs(5), Duration::from_millis(100));
    let (conn, status) = hold_session(&url, s.token(), &url).await;
    assert_eq!(status, 101);
    assert!(!fired_within(&left, Duration::from_millis(300)).await, "the session ended while a page still held it");
    drop(conn);
    assert!(fired_within(&left, Duration::from_secs(2)).await, "the session outlived its last page");
}

// A reload closes the old socket before the new page opens its own.
#[tokio::test]
async fn a_reload_keeps_the_session() {
    let (s, url) = live("http://unused").await;
    let left = s.abandoned(Duration::from_secs(5), Duration::from_millis(300));
    let (first, _) = hold_session(&url, s.token(), &url).await;
    drop(first);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (_second, _) = hold_session(&url, s.token(), &url).await;
    assert!(!fired_within(&left, Duration::from_millis(600)).await, "a page coming back within the grace ended the session");
}

// A browser that never shows the page must not leave the process behind.
#[tokio::test]
async fn a_session_no_page_reaches_ends() {
    let (s, _) = live("http://unused").await;
    let left = s.abandoned(Duration::from_millis(100), Duration::from_secs(3600));
    assert!(fired_within(&left, Duration::from_secs(2)).await);
}

#[tokio::test]
async fn the_session_refuses_strangers_and_is_held_only_when_asked() {
    let (s, url) = live("http://unused").await;
    // Only a server started for a browser tab asks its page to hold it: a
    // window ends the process itself, and `legato serve` runs until stopped.
    let (_, status) = hold_session(&url, s.token(), &url).await;
    assert_eq!(status, 404);
    s.abandoned(Duration::from_secs(3600), Duration::from_secs(3600));
    let page = reqwest::get(format!("{url}/")).await.unwrap().text().await.unwrap();
    assert!(page.contains("window.LEGATO_HOLD = true"));
    assert_eq!(hold_session(&url, &"0".repeat(64), &url).await.1, 403);
    // A WebSocket is not subject to CORS, so any page on the web could open
    // one: the origin is checked here or nowhere.
    assert_eq!(hold_session(&url, s.token(), "https://evil.example.com").await.1, 403);
}

#[tokio::test]
async fn the_flow_leaves_its_details_and_column_index_behind() {
    let dss = fake_dss(Arc::new(|_, path, _| {
        if path.ends_with("/flow/graph/") {
            body(
                r#"{"nodes":{
                  "a":{"ref":"a","type":"COMPUTABLE_DATASET","successors":["r"],"predecessors":[]},
                  "r":{"ref":"r","type":"RUNNABLE_RECIPE","successors":["b"],"predecessors":["a"]},
                  "b":{"ref":"b","type":"COMPUTABLE_DATASET","successors":[],"predecessors":["r"]}}}"#,
            )
        } else if path.ends_with("/datasets/") {
            body(r#"[{"name":"a","type":"PostgreSQL","schema":{"columns":[{"name":"id","type":"int"}]}},{"name":"b","type":"PostgreSQL","schema":{"columns":[{"name":"id","type":"int"},{"name":"v","type":"string"}]}}]"#)
        } else if path.ends_with("/recipes/") {
            body(r#"[{"name":"r","type":"sql_query"}]"#)
        } else if path.ends_with("/flow/zones/") {
            body("[]")
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    let (status, flow) = get(&s, &url, "/api/flow?project=P").await;
    assert_eq!(status, 200, "{flow}");
    let (_, cols) = get(&s, &url, "/api/columns?project=P").await;
    assert_eq!(cols["cached"], true, "the flow's listing should have filled the index: {cols}");
    assert_eq!(cols["columnCount"], 3);

    let (_, loading) = get(&s, &url, "/api/flow/loading?project=P").await;
    assert_eq!(loading["tasks"][0]["id"], "details");
    let (status, details) = get(&s, &url, "/api/flow/details?project=P").await;
    assert_eq!(status, 200, "{details}");
    assert_eq!(details["project"], "P");
    // Metrics that cannot be read are said, dataset by dataset.
    assert!(details["nodes"]["a"]["metrics"].is_object(), "{details}");
    let (_, loading) = get(&s, &url, "/api/flow/loading?project=P").await;
    assert_eq!(loading["tasks"][0]["running"], false);
    assert_eq!(loading["tasks"][0]["total"], 3);
}

/// Two recipes — one code, one visual — with their writes counted.
fn recipe_dss(writes: Arc<AtomicUsize>) -> Fake {
    let payloads = Arc::new(std::sync::Mutex::new(std::collections::HashMap::from([
        ("clean".to_string(), "print('hello')\n".to_string()),
        ("joined".to_string(), r#"{"joins":[]}"#.to_string()),
    ])));
    Arc::new(move |method, path, raw| {
        let name = path.rsplit('/').next().unwrap_or("").to_string();
        let mut payloads = payloads.lock().unwrap();
        if !payloads.contains_key(&name) {
            return (StatusCode::NOT_FOUND, r#"{"message":"no such script"}"#).into_response();
        }
        if method == Method::PUT {
            writes.fetch_add(1, Ordering::SeqCst);
            let v: Value = serde_json::from_str(raw).unwrap();
            payloads.insert(name, v["payload"].as_str().unwrap().to_string());
            return body("{}");
        }
        let t = if name == "clean" { "python" } else { "join" };
        body(&json!({"recipe": {"name": name, "type": t}, "payload": payloads[&name]}).to_string())
    })
}

#[tokio::test]
async fn a_code_recipe_opens_editable_and_a_visual_one_says_why_not() {
    let dss = fake_dss(recipe_dss(Default::default())).await;
    let (s, url) = live(&dss).await;
    let (status, code) = get(&s, &url, "/api/recipe?project=SALES&name=clean").await;
    assert_eq!(status, 200, "{code}");
    assert_eq!(code["type"], "python");
    assert_eq!(code["payload"], "print('hello')\n");
    assert_eq!(code["editable"], true, "{code}");
    // A visual recipe's payload is a settings blob. Handing it to a text
    // editor is a way to corrupt a recipe with a stray comma.
    let (_, visual) = get(&s, &url, "/api/recipe?project=SALES&name=joined").await;
    assert_eq!(visual["editable"], false);
    assert!(visual["reason"].as_str().unwrap().contains("join"));
    let (status, _) = call(&s, &url, Method::POST, "/api/recipe", Some(json!({}))).await;
    assert_eq!(status, 405);
}

#[tokio::test]
async fn a_save_writes_the_code_back_once_and_only_when_it_changed() {
    let writes = Arc::new(AtomicUsize::new(0));
    let dss = fake_dss(recipe_dss(writes.clone())).await;
    let (s, url) = live(&dss).await;
    // Auto-save fires on a pause, not on a change, so it is asked to save
    // text that is already in DSS.
    let same = json!({"project": "SALES", "name": "clean", "payload": "print('hello')\n"});
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(same)).await.0, 200);
    assert_eq!(writes.load(Ordering::SeqCst), 0);

    let new = json!({"project": "SALES", "name": "clean", "payload": "print('bonjour')\n", "base": "print('hello')\n"});
    let (status, resp) = call(&s, &url, Method::PUT, "/api/recipe", Some(new)).await;
    assert_eq!(status, 200, "{resp}");
    assert!(resp.contains("savedAt"));
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    let (_, again) = get(&s, &url, "/api/recipe?project=SALES&name=clean").await;
    assert_eq!(again["payload"], "print('bonjour')\n");

    // On top of a save the editor has not seen: refused, with the code found.
    let stale = json!({"project": "SALES", "name": "clean", "payload": "x", "base": "print('hello')\n"});
    let (status, resp) = call(&s, &url, Method::PUT, "/api/recipe", Some(stale)).await;
    assert_eq!(status, 409);
    let resp: Value = serde_json::from_str(&resp).unwrap();
    assert_eq!(resp["conflict"], true);
    assert_eq!(resp["payload"], "print('bonjour')\n");
    assert_eq!(writes.load(Ordering::SeqCst), 1);

    let visual = json!({"project": "SALES", "name": "joined", "payload": "not json at all"});
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(visual)).await.0, 403);
    assert_eq!(writes.load(Ordering::SeqCst), 1);
}

/// A colleague saved the recipe after the editor read it. The editor's save
/// says what it read; DSS holds something else, so nothing is written until
/// the save is asked again on the code it found.
#[tokio::test]
async fn a_save_over_a_colleagues_code_is_refused_until_forced() {
    let writes = Arc::new(AtomicUsize::new(0));
    let code = Arc::new(std::sync::Mutex::new("select 1\n".to_string()));
    let (w, c) = (writes.clone(), code.clone());
    let dss = fake_dss(Arc::new(move |method, path, raw| {
        if path.ends_with("/timeline") {
            return body(r#"{"items":[{"time":3000,"user":"bob","action":"EDIT","objectType":"RECIPE","objectId":"clean"}]}"#);
        }
        let mut code = c.lock().unwrap();
        if method == Method::PUT {
            w.fetch_add(1, Ordering::SeqCst);
            let v: Value = serde_json::from_str(raw).unwrap();
            *code = v["payload"].as_str().unwrap().to_string();
            return body("{}");
        }
        body(&json!({"recipe": {"name": "clean", "type": "python"}, "payload": *code}).to_string())
    }))
    .await;
    let (s, url) = live(&dss).await;
    let save = |base: &str| json!({"project": "P", "name": "clean", "payload": "select 3\n", "base": base});
    let writes = || writes.load(Ordering::SeqCst);

    // What the editor read, before the colleague saved.
    *code.lock().unwrap() = "select 2 -- bob\n".into();
    let (status, resp) = call(&s, &url, Method::PUT, "/api/recipe", Some(save("select 1\n"))).await;
    assert_eq!(status, 409, "{resp}");
    let c: Value = serde_json::from_str(&resp).unwrap();
    assert_eq!(c["conflict"], true);
    assert_eq!(c["by"], "bob");
    assert!(c["error"].as_str().unwrap().contains("bob"), "{c}");
    assert_eq!(c["payload"], "select 2 -- bob\n");
    assert_eq!(writes(), 0, "a refused save wrote");

    // Nothing was read as the editor's base: the old behaviour, no check.
    let blind = json!({"project": "P", "name": "clean", "payload": "select 4\n"});
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(blind)).await.0, 200);
    assert_eq!(writes(), 1);

    // Asked again on the code the refusal carried: that is the overwrite. A
    // third save that landed since is not covered by it.
    *code.lock().unwrap() = "select 5\n".into();
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(save("select 4\n"))).await.0, 409);
    assert_eq!(writes(), 1);
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(save("select 5\n"))).await.0, 200);
    assert_eq!(writes(), 2);
    assert_eq!(*code.lock().unwrap(), "select 3\n");

    // The editor's base is what DSS holds: no conflict.
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(save("select 3\n"))).await.0, 200);
    assert_eq!(writes(), 2, "same text as DSS holds is nothing to write");
    *code.lock().unwrap() = "select 9\n".into();
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(save("select 9\n"))).await.0, 200);
    assert_eq!(writes(), 3, "base equal to DSS");
}

#[tokio::test]
async fn nothing_is_saved_on_an_automation_node() {
    let writes = Arc::new(AtomicUsize::new(0));
    let dss = fake_dss(recipe_dss(writes.clone())).await;
    let mut cfg = config_for(&dss);
    cfg.instances[0].role = Role::automation();
    let s = Server::new(cfg, None).unwrap();
    let ln = listen(0).await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    let srv = s.clone();
    tokio::spawn(async move { srv.serve(ln, std::future::pending()).await.unwrap() });
    let req = json!({"project": "SALES", "name": "clean", "payload": "print('nope')\n"});
    assert_eq!(call(&s, &url, Method::PUT, "/api/recipe", Some(req)).await.0, 403);
    assert_eq!(writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn only_sql_is_formatted_and_linted() {
    let (s, url) = live("http://unused").await;
    let (status, resp) = call(&s, &url, Method::POST, "/api/recipe/format", Some(json!({"type": "python", "code": "x=1"}))).await;
    assert_eq!(status, 422, "{resp}");
    let (status, resp) = call(&s, &url, Method::POST, "/api/recipe/format", Some(json!({"type": "sql_query", "code": "select a from t"}))).await;
    assert_eq!(status, 200);
    let resp: Value = serde_json::from_str(&resp).unwrap();
    assert!(resp["code"].as_str().unwrap().contains("FROM") || resp["code"].as_str().unwrap().contains("from"));
    let (_, resp) = call(&s, &url, Method::POST, "/api/sql/lint", Some(json!({"type": "python", "code": "x"}))).await;
    assert_eq!(resp.trim(), r#"{"notes":[]}"#);
}

/// A chain of three objects in two zones, and two finished builds over it.
fn timing_dss() -> Fake {
    Arc::new(|_, path, _| {
        if path.ends_with("/flow/zones/") {
            body(
                r#"[{"id":"amont","name":"Amont","items":[{"objectId":"a","objectType":"DATASET"}]},
                    {"id":"aval","name":"Aval","items":[{"objectId":"b","objectType":"DATASET"},{"objectId":"r","objectType":"RECIPE"}]}]"#,
            )
        } else if path.ends_with("/flow/graph/") {
            body(
                r#"{"nodes":{
                 "a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["r"]},
                 "r":{"ref":"r","type":"RUNNABLE_RECIPE","recipeType":"sql_query","predecessors":["a"],"successors":["b"]},
                 "b":{"ref":"b","type":"COMPUTABLE_DATASET","predecessors":["r"],"successors":[]}}}"#,
            )
        } else if path.ends_with("/jobs/") {
            body(
                r#"[{"id":"j2","stableState":"DONE","startTime":2000,"endTime":2900},
                    {"id":"j1","stableState":"DONE","startTime":1000,"endTime":1900}]"#,
            )
        } else if path.contains("/jobs/j2/") {
            body(
                r#"{"activities":{"x":{"targetDataset":"a","state":"DONE","startTime":2000,"endTime":2100},
                                  "y":{"targetDataset":"b","state":"DONE","startTime":2100,"endTime":2900}}}"#,
            )
        } else if path.contains("/jobs/j1/") {
            body(
                r#"{"activities":{"x":{"targetDataset":"a","state":"DONE","startTime":1000,"endTime":1300},
                                  "y":{"targetDataset":"b","state":"DONE","startTime":1300,"endTime":1900}}}"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

// The durations, the total, the slowest — and the chain the build waits on,
// which is the one thing here that needs the flow as well as the history.
#[tokio::test]
async fn timing_adds_up_the_history_and_finds_the_chain() {
    let (s, url) = live(&fake_dss(timing_dss()).await).await;
    let (status, resp) = get(&s, &url, "/api/timing?project=SALES").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["jobs"], 2);
    // b last took 800, a took 100: 900 in all, and b is the slowest.
    assert_eq!((resp["total"].as_i64(), resp["slowest"].as_i64()), (Some(900), Some(800)));
    assert_eq!((resp["objects"][0]["ref"].as_str(), resp["objects"][0]["meanMs"].as_i64()), (Some("b"), Some(700)));
    assert_eq!(resp["critical"], json!(["a", "r", "b"]));
    assert_eq!(resp["totalText"], "900 ms");
    assert!(resp["criticalText"].as_str().is_some_and(|t| !t.is_empty()));

    // Rolled up per zone: heaviest first, with each one's share and how much
    // of the wait is inside it. The chain runs through both.
    let zones = resp["zones"].as_array().unwrap();
    assert_eq!(zones.len(), 2, "{zones:?}");
    let aval = &zones[0];
    assert_eq!((aval["id"].as_str(), aval["total"].as_i64()), (Some("aval"), Some(800)));
    assert!((aval["share"].as_f64().unwrap() - 800.0 / 900.0).abs() < 1e-9);
    assert_eq!((aval["critical"].as_i64(), zones[1]["critical"].as_i64()), (Some(800), Some(100)));
    assert_eq!((aval["text"].as_str(), aval["criticalText"].as_str()), (Some("800 ms"), Some("800 ms")));
}

// A project DSS holds no finished build for is not a failure: there is simply
// nothing to measure, and the answer says so by being empty.
#[tokio::test]
async fn timing_of_a_project_never_built() {
    let (s, url) = live(&fake_dss(Arc::new(|_, _, _| body("[]"))).await).await;
    let (status, resp) = get(&s, &url, "/api/timing?project=SALES").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!((resp["jobs"].as_i64(), resp["total"].as_i64()), (Some(0), Some(0)));
    assert!(resp["objects"].as_array().is_none_or(Vec::is_empty));
}

/// Three PostgreSQL datasets — obj0000, obj0002, obj0004 of the synthetic flow
/// — with every write recorded. Its connection listing is refused, as it is to
/// some accounts on a real instance.
fn storage_dss(writes: Arc<std::sync::Mutex<Vec<Value>>>) -> Fake {
    let names = ["obj0000", "obj0002", "obj0004"];
    let defs = Arc::new(std::sync::Mutex::new(
        names
            .iter()
            .map(|n| {
                // A field this client knows nothing of, which a write must carry back.
                let def = json!({"name": n, "type": "PostgreSQL", "managed": false, "customFields": {"owner": "équipe"},
                                 "params": {"connection": "pg_dev", "schema": "sandbox", "table": n}});
                (n.to_string(), def)
            })
            .collect::<std::collections::HashMap<_, _>>(),
    ));
    Arc::new(move |method, path, raw| {
        let mut defs = defs.lock().unwrap();
        if path.starts_with("/public/api/connections/") {
            (StatusCode::FORBIDDEN, r#"{"message":"forbidden"}"#).into_response()
        } else if path.ends_with("/flow/graph/") {
            body(&synthetic_flow(6))
        } else if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/datasets/") {
            body(&Value::Array(names.iter().map(|n| defs[*n].clone()).collect()).to_string())
        } else if path.contains("/datasets/") {
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
            if method == Method::PUT {
                let v: Value = serde_json::from_str(raw).unwrap();
                writes.lock().unwrap().push(v.clone());
                defs.insert(name, v);
                return body("{}");
            }
            body(&defs.get(&name).cloned().unwrap_or(Value::Null).to_string())
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

// The plan is a read: it names what changes, says what it could not check,
// and writes nothing.
#[tokio::test]
async fn a_storage_plan_writes_nothing() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(storage_dss(writes.clone())).await).await;
    let edits = percent_encoding::utf8_percent_encode(r#"[{"key":"connection","value":"pg_rec"}]"#, percent_encoding::NON_ALPHANUMERIC);
    let (status, resp) = get(&s, &url, &format!("/api/storage/plan?project=SALES&objects=obj0000,obj0001,obj0002&edits={edits}")).await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert!(writes.lock().unwrap().is_empty());
    assert_eq!(resp["changing"].as_array().map(Vec::len), Some(2), "{resp}");
    assert_eq!((resp["others"].as_i64(), resp["editable"].as_bool()), (Some(1), Some(true)));
    // The instance refused its connection list, and pg_rec is used nowhere
    // here: the plan goes ahead and says what it could not check.
    assert_eq!(resp["instanceConnections"], false);
    let notes = resp["notes"].as_array().unwrap();
    assert!(notes.len() == 1 && notes[0].as_str().unwrap().contains("non vérifié"), "{notes:?}");
}

// The write changes the named fields on a fresh read and carries everything
// else back, and a dataset changed since the plan is refused on its own.
#[tokio::test]
async fn a_storage_write_keeps_the_rest_and_refuses_what_moved() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(storage_dss(writes.clone())).await).await;
    let req = json!({"project": "SALES", "writes": [
        {"name": "obj0000", "fields": [{"key": "schema", "from": "sandbox", "to": "shared"}]},
        {"name": "obj0002", "fields": [{"key": "schema", "from": "autre", "to": "shared"}]}]});
    let (status, text) = call(&s, &url, Method::POST, "/api/storage", Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let resp: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(resp["done"], 1);
    assert!(resp["results"][0]["error"].is_null());
    assert!(resp["results"][1]["error"].as_str().unwrap().contains("modifié depuis le plan"), "{resp}");
    let writes = writes.lock().unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!((writes[0]["params"]["schema"].as_str(), writes[0]["params"]["table"].as_str()), (Some("shared"), Some("obj0000")));
    assert_eq!(writes[0]["customFields"]["owner"], "équipe");
}

// What is written is one of this project's datasets, whatever the body names,
// and nothing is written on an automation node.
#[tokio::test]
async fn a_storage_write_refuses_what_is_not_a_dataset() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let dss = fake_dss(storage_dss(writes.clone())).await;
    let (s, url) = live(&dss).await;
    let req = json!({"project": "SALES", "writes": [{"name": "obj0001", "fields": [{"key": "schema", "from": "a", "to": "b"}]}]});
    let (status, _) = call(&s, &url, Method::POST, "/api/storage", Some(req)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (ro, ro_url) = live_read_only(&dss).await;
    let req = json!({"project": "SALES", "writes": [{"name": "obj0000", "fields": [{"key": "schema", "from": "sandbox", "to": "b"}]}]});
    let (status, _) = call(&ro, &ro_url, Method::POST, "/api/storage", Some(req)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(writes.lock().unwrap().is_empty());
}

/// Answers a deletion and a zone move, recording every write it was asked.
fn removing_dss(calls: Arc<std::sync::Mutex<Vec<String>>>, graph_hits: Arc<AtomicUsize>) -> Fake {
    Arc::new(move |method, path, raw| {
        if method != Method::GET {
            calls.lock().unwrap().push(format!("{method} {path}"));
        }
        if method == Method::DELETE || path.ends_with("/items") {
            body("{}")
        } else if path.ends_with("/flow/zones/") && method == Method::POST {
            // A real instance refuses a zone without a colour, in these words.
            let v: Value = serde_json::from_str(raw).unwrap_or_default();
            if v["color"].as_str().unwrap_or("").is_empty() {
                return (StatusCode::BAD_REQUEST, r#"{"message":"Required field 'color' is missing."}"#).into_response();
            }
            body(r#"{"id":"z-neuve","name":"Neuve"}"#)
        } else if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            graph_hits.fetch_add(1, Ordering::SeqCst);
            body(&synthetic_flow(6))
        } else if path.ends_with("/datasets/") {
            body(r#"[{"name":"obj0000","type":"Snowflake","managed":true,"params":{"connection":"snow","schema":"DKU","table":"OBJ0000"}}]"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

// The plan is a read. Nothing about it may reach DSS as a write, because it is
// shown before anyone has agreed to anything.
#[tokio::test]
async fn a_removal_plan_writes_nothing() {
    let calls = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(removing_dss(calls.clone(), Default::default())).await).await;
    let (status, resp) = get(&s, &url, "/api/delete/plan?project=SALES&objects=obj0002").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(resp["editable"], true);
    // obj0002 is written by obj0001, which has no other output: the recipe
    // comes along, and the synthetic chain means obj0003 breaks.
    assert_eq!(resp["plan"]["objects"].as_array().map(Vec::len), Some(2), "{resp}");
    assert_eq!(resp["plan"]["breaks"].as_array().map(Vec::len), Some(1), "{resp}");
}

#[tokio::test]
async fn a_deletion_drops_the_cached_flow() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (s, url) = live(&fake_dss(removing_dss(Default::default(), hits.clone())).await).await;
    get(&s, &url, "/api/flow?project=SALES").await;
    get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let req = json!({"project": "SALES", "dropData": true, "objects": [{"ref": "obj0002", "name": "obj0002", "kind": "dataset", "managed": true}]});
    let (status, text) = call(&s, &url, Method::POST, "/api/delete", Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["deleted"], json!(["obj0002"]));
    get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

// The kind an object is decides what DSS is told it is, and it is read from
// the flow rather than taken from the request.
#[tokio::test]
async fn a_zone_move_names_the_objects_kind_itself() {
    let calls = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(removing_dss(calls.clone(), Default::default())).await).await;
    let req = json!({"project": "SALES", "zone": "z-a", "objects": ["obj0000", "obj0001"]});
    let (status, text) = call(&s, &url, Method::POST, "/api/zone/move", Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["moved"], json!(["obj0000", "obj0001"]));
    for c in calls.lock().unwrap().iter() {
        assert!(c.contains("/flow/zones/z-a/items"), "appel inattendu: {c}");
    }
}

#[tokio::test]
async fn a_zone_move_creates_the_zone_when_asked() {
    let (s, url) = live(&fake_dss(removing_dss(Default::default(), Default::default())).await).await;
    let req = json!({"project": "SALES", "newZone": "Neuve", "objects": ["obj0000"]});
    let (status, text) = call(&s, &url, Method::POST, "/api/zone/move", Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let resp: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((resp["zone"].as_str(), resp["name"].as_str()), (Some("z-neuve"), Some("Neuve")));

    let req = json!({"project": "SALES", "zone": "z-a", "objects": ["inconnu"]});
    let (status, _) = call(&s, &url, Method::POST, "/api/zone/move", Some(req)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn deleting_and_moving_are_refused_on_a_read_only_instance() {
    let calls = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live_read_only(&fake_dss(removing_dss(calls.clone(), Default::default())).await).await;
    for (path, req) in [
        ("/api/delete", json!({"project": "SALES", "objects": [{"name": "obj0000", "kind": "dataset"}]})),
        ("/api/zone/move", json!({"project": "SALES", "zone": "z-a", "objects": ["obj0000"]})),
    ] {
        assert_eq!(call(&s, &url, Method::POST, path, Some(req)).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    assert!(calls.lock().unwrap().is_empty());
}

// The plan of a zone move writes nothing: it is worked out from where each
// object is now.
#[tokio::test]
async fn a_zone_plan_moves_nothing() {
    let calls = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(removing_dss(calls.clone(), Default::default())).await).await;
    let (status, plan) = get(&s, &url, "/api/zone/plan?project=SALES&newZone=Neuve&objects=obj0000,obj0001").await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!((plan["create"].as_bool(), plan["moving"].as_array().map(Vec::len)), (Some(true), Some(2)), "{plan}");
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(get(&s, &url, "/api/zone/plan?project=SALES&objects=obj0000").await.0, StatusCode::BAD_REQUEST);
}

/// Zones that answer with their own id and record what was written to them.
fn zones_dss(writes: Arc<std::sync::Mutex<Vec<(String, Value)>>>) -> Fake {
    Arc::new(move |method, path, raw| {
        let id = path.rsplit('/').next().unwrap_or("").to_string();
        match *method {
            Method::GET => body(&json!({"id": id, "name": "Contrats", "color": "#9b7fe8", "position": {"x": 1}}).to_string()),
            Method::PUT => {
                writes.lock().unwrap().push((id, serde_json::from_str(raw).unwrap()));
                body("{}")
            }
            _ => {
                writes.lock().unwrap().push((id, Value::Null));
                body("{}")
            }
        }
    })
}

// A zone is saved as it was read, with the name replaced; the default zone is
// not deleted.
#[tokio::test]
async fn a_zone_is_saved_as_it_was_read() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(zones_dss(writes.clone())).await).await;
    let (status, text) = call(&s, &url, Method::PUT, "/api/zone", Some(json!({"project": "P", "zone": "z1", "name": "Polices"}))).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let saved = writes.lock().unwrap()[0].1.clone();
    assert_eq!((saved["name"].as_str(), saved["color"].as_str()), (Some("Polices"), Some("#9b7fe8")));
    assert!(saved["position"].is_object());
    let (status, _) = call(&s, &url, Method::DELETE, "/api/zone", Some(json!({"project": "P", "zone": "default"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// Several zones: a colour is applied to each as it was read, a name to none,
// and a deletion goes through each, in order.
#[tokio::test]
async fn several_zones_are_edited_one_by_one() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live(&fake_dss(zones_dss(writes.clone())).await).await;
    let (status, _) = call(&s, &url, Method::PUT, "/api/zone", Some(json!({"project": "P", "zones": ["a", "b"], "color": "#2ab1ac"}))).await;
    assert_eq!(status, StatusCode::OK);
    let puts: Vec<String> = writes.lock().unwrap().drain(..).map(|(id, v)| format!("{id}={}", v["color"].as_str().unwrap())).collect();
    assert_eq!(puts, ["a=#2ab1ac", "b=#2ab1ac"]);
    let (status, _) = call(&s, &url, Method::PUT, "/api/zone", Some(json!({"project": "P", "zones": ["a", "b"], "name": "X"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&s, &url, Method::DELETE, "/api/zone", Some(json!({"project": "P", "zones": ["a", "b"]}))).await;
    assert_eq!(status, StatusCode::OK);
    let dels: Vec<String> = writes.lock().unwrap().iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(dels, ["a", "b"]);
}

/// A server whose "dev" and "prod" answer as given.
async fn two_instances(dev: Fake, prod: Fake) -> (Server, String) {
    let (dev, prod) = (fake_dss(dev).await, fake_dss(prod).await);
    let mut cfg = config_for(&dev);
    cfg.instances.push(Instance { name: "prod".into(), url: prod, role: Role::automation(), api_key: "test-key".into(), ..Default::default() });
    live_with(cfg).await
}

/// One instance holding `flow` and `datasets`, every recipe the same query.
fn diff_dss(flow: &'static str, datasets: &'static str) -> Fake {
    Arc::new(move |_, path, _| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(flow)
        } else if path.ends_with("/datasets/") {
            body(datasets)
        } else if path.contains("/recipes/") {
            body(r#"{"recipe":{"name":"r","type":"sql_query"},"payload":"SELECT 1\nFROM a"}"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

const TWO_NODE_FLOW: &str = r#"{"nodes":{
 "a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":[],"successors":["r"]},
 "r":{"ref":"r","type":"RUNNABLE_RECIPE","recipeType":"sql_query","predecessors":["a"],"successors":["b"]},
 "b":{"ref":"b","type":"COMPUTABLE_DATASET","predecessors":["r"],"successors":[]}}}"#;

// The same project minus its last step: the ordinary shape of "not deployed
// yet".
const ONE_NODE_FLOW: &str = r#"{"nodes":{
 "a":{"ref":"a","type":"COMPUTABLE_DATASET","predecessors":[],"successors":[]},
 "z":{"ref":"z","type":"COMPUTABLE_DATASET","predecessors":[],"successors":[]}}}"#;

#[tokio::test]
async fn a_diff_compares_two_instances() {
    let (s, url) = two_instances(
        diff_dss(TWO_NODE_FLOW, r#"[{"name":"a","type":"Snowflake","params":{"connection":"snow","table":"A"}}]"#),
        diff_dss(ONE_NODE_FLOW, r#"[{"name":"a","type":"Snowflake","params":{"connection":"snow_rec","table":"A"}}]"#),
    )
    .await;
    let (status, resp) = get(&s, &url, "/api/diff?project=P&instance=dev&against=prod").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!((resp["here"].as_str(), resp["there"].as_str()), (Some("dev"), Some("prod")));
    let got: std::collections::HashMap<&str, &str> =
        resp["objects"].as_array().unwrap().iter().map(|o| (o["ref"].as_str().unwrap(), o["status"].as_str().unwrap())).collect();
    // a is on both and re-pointed; r and b only exist on design; z was left
    // behind on prod.
    assert_eq!((got["a"], got["r"], got["b"], got["z"]), ("changed", "only_here", "only_here", "only_there"));
    assert_eq!(resp["counts"], json!({"same": 0, "onlyHere": 2, "onlyThere": 1, "changed": 1}));

    assert_eq!(get(&s, &url, "/api/diff?project=P&instance=dev&against=dev").await.0, StatusCode::BAD_REQUEST);
    // The code pass is its own endpoint, asked for one recipe.
    let (status, resp) = get(&s, &url, "/api/diff/recipe?project=P&instance=dev&against=prod&name=r").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["identical"], true, "{resp}");
}

// A project that is not on the other instance is an answer, not a failure of
// the tool, and the answer names the instance.
#[tokio::test]
async fn a_diff_says_when_the_project_is_not_there() {
    let absent: Fake = Arc::new(|_, _, _| (StatusCode::NOT_FOUND, r#"{"message":"no such project"}"#).into_response());
    let (s, url) = two_instances(diff_dss(TWO_NODE_FLOW, "[]"), absent).await;
    let (status, resp) = get(&s, &url, "/api/diff?project=P&instance=dev&against=prod").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{resp}");
    assert!(resp["error"].as_str().unwrap().contains("prod"), "{resp}");
}

/// One scenario, NUIT, as given; an empty body is a scenario that does not
/// exist there.
fn scenario_dss(def: String) -> Fake {
    Arc::new(move |_, path, _| {
        if def.is_empty() || !path.ends_with("/scenarios/NUIT/") {
            return (StatusCode::NOT_FOUND, r#"{"message":"not found"}"#).into_response();
        }
        body(&def)
    })
}

#[tokio::test]
async fn a_scenario_diff_compares_one_scenario() {
    let on = r#"{"id":"NUIT","name":"Nuit","type":"step_based","active":true,"params":{"steps":[
      {"id":"s1","type":"exec_sql","name":"Purge","params":{"sql":"DELETE 90"}}]}}"#;
    let off = on.replacen(r#""active":true"#, r#""active":false"#, 1).replacen("DELETE 90", "DELETE 30", 1);
    let (s, url) = two_instances(scenario_dss(on.into()), scenario_dss(off)).await;
    let (status, resp) = get(&s, &url, "/api/diff/scenario?project=P&instance=dev&against=prod&id=NUIT").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!((resp["identical"].as_bool(), resp["hereActive"].as_bool(), resp["thereActive"].as_bool()), (Some(false), Some(true), Some(false)));
    assert_eq!(resp["steps"].as_array().map(Vec::len), Some(1));
    assert_eq!(resp["steps"][0]["kind"], "~");
    assert_eq!(resp["summary"], "dev → prod · actif ici, désactivé là-bas, 1 étape modifiée");
}

#[tokio::test]
async fn a_scenario_diff_says_when_the_scenario_is_not_there() {
    let (s, url) = two_instances(scenario_dss(r#"{"id":"NUIT","type":"step_based","params":{}}"#.into()), scenario_dss(String::new())).await;
    let (status, resp) = get(&s, &url, "/api/diff/scenario?project=P&instance=dev&against=prod&id=NUIT").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(resp["error"].as_str().unwrap().contains("introuvable sur prod"), "{resp}");
}

const CREATION_DATASETS: &str = r#"[
 {"name":"clients","projectKey":"SALES","type":"Snowflake","managed":false,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"CLIENTS","mode":"table"},
  "schema":{"columns":[{"name":"client_id","type":"bigint"}]}},
 {"name":"kpi","projectKey":"SALES","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"KPI","mode":"table"},
  "schema":{"columns":[{"name":"client_id","type":"bigint"},{"name":"ca","type":"double"}]}}
]"#;

/// Answers a creation the way a DSS instance would, recording every write and
/// counting the graph reads. `dataset` is what reading one dataset answers.
fn creating_dss(writes: Arc<std::sync::Mutex<Vec<String>>>, graph_hits: Arc<AtomicUsize>, dataset: &'static str) -> Fake {
    Arc::new(move |method, path, _| {
        if method != Method::GET {
            writes.lock().unwrap().push(format!("{method} {path}"));
        }
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            graph_hits.fetch_add(1, Ordering::SeqCst);
            body(&synthetic_flow(4))
        } else if method == Method::POST && path.ends_with("/recipes/") {
            body(r#"{"name":"compute_clients_prepared"}"#)
        } else if method == Method::POST && path.ends_with("/datasets/") || method == Method::PUT {
            body("{}")
        } else if path.contains("/recipes/") {
            body(r#"{"recipe":{"name":"compute_clients_prepared","type":"sql_query"},"payload":""}"#)
        } else if path.ends_with("/datasets/") {
            body(CREATION_DATASETS)
        } else {
            body(dataset)
        }
    })
}

const PREPARED: &str = r#"{"name":"clients_prepared","type":"Snowflake","managed":true,
  "params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"CLIENTS_PREPARED"}}"#;

// The draft answers every question the panel would otherwise have to ask: the
// name, the address, the code, and what to suggest behind the connection field.
#[tokio::test]
async fn a_draft_answers_the_whole_panel() {
    let (s, url) = live(&fake_dss(creating_dss(Default::default(), Default::default(), PREPARED)).await).await;
    let (status, resp) = get(&s, &url, "/api/create/draft?project=SALES&kind=recipe&inputs=clients").await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["editable"], true);
    assert_eq!((resp["draft"]["name"].as_str(), resp["draft"]["recipeType"].as_str()), (Some("clients_prepared"), Some("sql_query")));
    assert!(resp["draft"]["payload"].as_str().unwrap().contains(r#""AN"."DKU"."CLIENTS""#), "{resp}");
    assert_eq!(resp["connections"][0], "snow");
}

// A creation is two writes, and the flow cached from before them describes a
// project that no longer exists.
#[tokio::test]
async fn a_creation_drops_the_cached_flow() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (s, url) = live(&fake_dss(creating_dss(Default::default(), hits.clone(), PREPARED)).await).await;
    get(&s, &url, "/api/flow?project=SALES").await;
    get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let req = json!({"project": "SALES", "kind": "recipe", "name": "clients_prepared", "inputs": ["clients"], "recipeType": "sql_query",
                     "payload": "SELECT 1", "storage": [{"key": "connection", "value": "snow"}, {"key": "table", "value": "CLIENTS_PREPARED"}]});
    let (status, text) = call(&s, &url, Method::POST, "/api/create", Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let resp: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((resp["name"].as_str(), resp["recipe"].as_str()), (Some("clients_prepared"), Some("compute_clients_prepared")));
    get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    let req = json!({"project": "SALES", "kind": "recipe", "name": "orphelin", "inputs": []});
    assert_eq!(call(&s, &url, Method::POST, "/api/create", Some(req)).await.0, StatusCode::BAD_REQUEST);
}

// An automation node runs bundles; it is not where a project is designed.
#[tokio::test]
async fn nothing_is_created_on_a_read_only_instance() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let (s, url) = live_read_only(&fake_dss(creating_dss(writes.clone(), Default::default(), PREPARED)).await).await;
    let req = json!({"project": "SALES", "kind": "dataset", "name": "clients_bis",
                     "storage": [{"key": "connection", "value": "snow"}, {"key": "table", "value": "CLIENTS_BIS"}]});
    assert_eq!(call(&s, &url, Method::POST, "/api/create", Some(req)).await.0, StatusCode::FORBIDDEN);
    assert!(writes.lock().unwrap().is_empty());
}

// Writing into a dataset that already exists: nothing about the output is
// created or written — the panel sends back the address it read off the
// dataset, and a save of that would be a re-pointing nobody asked for.
#[tokio::test]
async fn a_creation_can_write_into_an_existing_output() {
    let writes = Arc::new(std::sync::Mutex::new(vec![]));
    let kpi = r#"{"name":"kpi","type":"Snowflake","managed":true,"params":{"connection":"snow","catalog":"AN","schema":"DKU","table":"KPI"}}"#;
    let (s, url) = live(&fake_dss(creating_dss(writes.clone(), Default::default(), kpi)).await).await;
    let req = json!({"project": "SALES", "kind": "recipe", "name": "kpi", "reuseOutput": true, "inputs": ["clients"], "recipeType": "sql_query",
                     "payload": "SELECT 1", "storage": [{"key": "connection", "value": "ailleurs"}, {"key": "table", "value": "AUTRE"}]});
    let (status, text) = call(&s, &url, Method::POST, "/api/create", Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let resp: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(resp["reused"], true);
    assert_eq!(resp["name"], "kpi");
    for c in writes.lock().unwrap().iter() {
        assert!(!c.ends_with("/datasets/") && !c.contains("PUT /public/api/projects/SALES/datasets/"), "le dataset existant a été touché: {c}");
    }
}

/// A dataset on a table that already exists, declaring `declared`; the
/// database knows the table when `readable`. The dataset written is kept.
fn declaring_dss(readable: bool, declared: &'static str, saved: Arc<std::sync::Mutex<Option<Value>>>) -> Fake {
    Arc::new(move |method, path, raw| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(&synthetic_flow(4))
        } else if path == "/public/api/sql/queries/" && method == Method::POST {
            if !readable {
                return (StatusCode::BAD_REQUEST, r#"{"message":"Object does not exist or not authorized."}"#).into_response();
            }
            body(r#"{"queryId":"q","schema":[{"name":"pays_id","type":"bigint"},{"name":"libelle","type":"string"}]}"#)
        } else if path == "/public/api/sql/queries/q/stream" {
            body("pays_id\tlibelle\n1\tFrance\n")
        } else if path == "/public/api/sql/queries/q/finish-streaming" || method == Method::POST && path.ends_with("/datasets/") {
            body("{}")
        } else if method == Method::PUT && path.contains("/datasets/") {
            *saved.lock().unwrap() = serde_json::from_str(raw).ok();
            body("{}")
        } else if path.ends_with("/datasets/") {
            body(CREATION_DATASETS)
        } else if path.contains("/datasets/") {
            body(&format!(
                r#"{{"name":"ref_pays","type":"Snowflake","managed":false,
                    "params":{{"connection":"snow","catalog":"AN","schema":"DKU","table":"REF_PAYS","mode":"table"}},
                    "schema":{{"columns":{declared},"userModified":false}}}}"#
            ))
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

fn import_request() -> Value {
    json!({"project": "SALES", "kind": "dataset", "name": "ref_pays", "type": "Snowflake",
           "storage": [{"key": "connection", "value": "snow"}, {"key": "catalog", "value": "AN"}, {"key": "schema", "value": "DKU"}, {"key": "table", "value": "REF_PAYS"}]})
}

// A table imported with no recipe upstream has no schema to find anywhere in
// the project: the table itself is asked, and the dataset is born declaring
// it. A table that cannot be read is a dataset created without a schema, and
// the answer says so rather than failing a creation that worked.
#[tokio::test]
async fn creating_a_dataset_declares_the_columns_of_its_table() {
    let saved = Arc::new(std::sync::Mutex::new(None));
    let (s, url) = live(&fake_dss(declaring_dss(true, "[]", saved.clone())).await).await;
    let (status, text) = call(&s, &url, Method::POST, "/api/create", Some(import_request())).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let resp: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(resp["columns"], 2, "{resp}");
    assert!(resp["schemaNote"].is_null());
    let saved = saved.lock().unwrap().clone().unwrap();
    assert_eq!(saved["schema"]["columns"][0]["name"], "pays_id");

    let saved = Arc::new(std::sync::Mutex::new(None));
    let (s, url) = live(&fake_dss(declaring_dss(false, "[]", saved.clone())).await).await;
    let (status, text) = call(&s, &url, Method::POST, "/api/create", Some(import_request())).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let resp: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(resp["name"], "ref_pays");
    assert!(resp["columns"].is_null());
    assert!(resp["schemaNote"].as_str().unwrap().contains("Object does not exist"), "{resp}");
    assert!(saved.lock().unwrap().is_none(), "un schéma a été écrit sans avoir été lu");
}

// A dataset created without a schema can be given one later, from the panel;
// a table that cannot be read is said, with nothing written.
#[tokio::test]
async fn a_dataset_without_schema_can_read_it_from_its_table_later() {
    let req = || Some(json!({"project": "SALES", "name": "ref_pays"}));
    let saved = Arc::new(std::sync::Mutex::new(None));
    let (s, url) = live(&fake_dss(declaring_dss(true, "[]", saved.clone())).await).await;
    let (status, text) = call(&s, &url, Method::POST, "/api/dataset/schema", req()).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(saved.lock().unwrap().as_ref().unwrap()["schema"]["columns"].as_array().map(Vec::len), Some(2));

    let saved = Arc::new(std::sync::Mutex::new(None));
    let (s, url) = live(&fake_dss(declaring_dss(false, "[]", saved.clone())).await).await;
    let (status, text) = call(&s, &url, Method::POST, "/api/dataset/schema", req()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(text.contains("Object does not exist"), "{text}");
    assert!(saved.lock().unwrap().is_none());
}

// A table that changed under its dataset: the panel is first told what would
// change, with nothing written, then writes it with the token it was given.
#[tokio::test]
async fn a_declared_schema_is_replaced_only_after_its_comparison() {
    let saved = Arc::new(std::sync::Mutex::new(None));
    let declared = r#"[{"name":"pays_id","type":"bigint","comment":"clé"},{"name":"ancien","type":"string"}]"#;
    let (s, url) = live(&fake_dss(declaring_dss(true, declared, saved.clone())).await).await;
    let ask = |extra: Value| {
        let mut req = json!({"project": "SALES", "name": "ref_pays"});
        req.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        Some(req)
    };
    let (status, text) = call(&s, &url, Method::POST, "/api/dataset/schema", ask(json!({"preview": true}))).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let preview: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((preview["identical"].as_bool(), preview["columns"].as_array().map(Vec::len)), (Some(false), Some(3)), "{preview}");
    let token = preview["token"].as_str().unwrap().to_string();
    assert!(!token.is_empty() && saved.lock().unwrap().is_none());

    let (status, _) = call(&s, &url, Method::POST, "/api/dataset/schema", ask(json!({"token": "périmé"}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(saved.lock().unwrap().is_none());

    let (status, text) = call(&s, &url, Method::POST, "/api/dataset/schema", ask(json!({"token": token}))).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let cols = saved.lock().unwrap().as_ref().unwrap()["schema"]["columns"].clone();
    assert_eq!((cols.as_array().map(Vec::len), cols[0]["comment"].as_str(), cols[1]["name"].as_str()), (Some(2), Some("clé"), Some("libelle")));
}

/// A fresh directory under the system's temporary one.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("legato-{name}-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// Each format has its folder: a Markdown export does not remove the page an
// HTML export wrote beside it, and the page carries its faces and pictures.
#[tokio::test]
async fn an_export_writes_the_flow_into_the_projects_folder() {
    let (s, url) = live(&fake_dss(flow_of(9, Default::default())).await).await;
    let (status, _) = call(&s, &url, Method::POST, "/api/doc/export", Some(json!({"project": "SALES", "format": "html"}))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "nowhere to write");
    let dir = temp_dir("export");
    s.export_to(dir.clone());
    let mut mains = vec![];
    for f in ["html", "markdown"] {
        let (status, text) = call(&s, &url, Method::POST, "/api/doc/export", Some(json!({"project": "SALES", "format": f}))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let resp: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(resp["dir"].as_str().unwrap(), dir.join("SALES").join(f).to_str().unwrap());
        assert_eq!(resp["canOpen"], false, "a server given no way to open files says it can");
        mains.push(resp["main"].as_str().unwrap().to_string());
    }
    assert!(mains[0].ends_with("/SALES.html"), "{}", mains[0]);
    for m in &mains {
        assert!(std::path::Path::new(m).exists(), "{m} is gone after the other exports");
    }
    let page = std::fs::read_to_string(&mains[0]).unwrap();
    assert!(page.contains("obj0004") && page.contains("@font-face") && page.contains("<svg"));
    for f in ["pdf", "svg"] {
        let (status, _) = call(&s, &url, Method::POST, "/api/doc/export", Some(json!({"project": "SALES", "format": f}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{f}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

static OPENED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);

fn record_open(path: &str) -> anyhow::Result<()> {
    OPENED.lock().unwrap().push(path.to_string());
    Ok(())
}

// The open endpoint hands a path to the desktop, so it takes only the paths an
// export wrote.
#[tokio::test]
async fn only_exported_files_are_opened() {
    let (s, url) = live(&fake_dss(flow_of(3, Default::default())).await).await;
    let dir = temp_dir("open");
    s.export_to(dir.clone());
    s.open_with(record_open);
    let (status, _) = call(&s, &url, Method::POST, "/api/doc/open", Some(json!({"path": "/etc/passwd"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, text) = call(&s, &url, Method::POST, "/api/doc/export", Some(json!({"project": "SALES", "format": "html"}))).await;
    let main = serde_json::from_str::<Value>(&text).unwrap()["main"].as_str().unwrap().to_string();
    let (status, text) = call(&s, &url, Method::POST, "/api/doc/open", Some(json!({"path": main}))).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(*OPENED.lock().unwrap(), [main]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A repository whose newest commit is `head` and whose diff touched
/// `touched`, counting the log reads of each path.
#[derive(Default)]
struct Repo {
    head: String,
    touched: String,
    path_reads: std::collections::HashMap<String, usize>,
}

fn repo_dss(repo: Arc<std::sync::Mutex<Repo>>) -> FakeQ {
    Arc::new(move |_, path, q, _| {
        let mut r = repo.lock().unwrap();
        if path.ends_with("/git/actions/log") {
            if let Some(p) = q.get("path") {
                *r.path_reads.entry(p.clone()).or_default() += 1;
            }
            body(&json!({"entries": [{"commit": r.head, "author": "me", "message": "Saved recipe: P.x", "timestamp": "2026-10-01T07:00:00.000Z"}]}).to_string())
        } else if path.ends_with("/git/actions/diff") {
            body(&json!({"entries": [{"changeType": "MODIFY", "oldPath": r.touched, "newPath": r.touched, "fileChange": {"patch": []}}]}).to_string())
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

fn reads(repo: &std::sync::Mutex<Repo>, name: &str) -> usize {
    repo.lock().unwrap().path_reads.get(&format!("recipes/{name}.json")).copied().unwrap_or(0)
}

fn move_head(repo: &std::sync::Mutex<Repo>, head: &str, touched: &str) {
    let mut r = repo.lock().unwrap();
    (r.head, r.touched) = (head.into(), touched.into());
}

async fn open_history(s: &Server, url: &str, name: &str) {
    let (status, resp) = get(s, url, &format!("/api/history?project=P&kind=recipe&type=python&name={name}")).await;
    assert_eq!(status, StatusCode::OK, "history {name}: {resp}");
}

// The cache is kept by commit: the same newest commit answers from memory, a
// newer one reads again only the objects whose files the commits in between
// touched.
#[tokio::test]
async fn a_history_is_read_again_only_when_its_files_changed() {
    let repo = Arc::new(std::sync::Mutex::new(Repo { head: "c1".into(), ..Default::default() }));
    let (s, url) = live(&fake_dss_q(repo_dss(repo.clone())).await).await;
    open_history(&s, &url, "a").await;
    open_history(&s, &url, "a").await;
    assert_eq!(reads(&repo, "a"), 1, "same commit");
    move_head(&repo, "c2", "recipes/b.py");
    open_history(&s, &url, "a").await;
    assert_eq!(reads(&repo, "a"), 1, "a commit that touched b only");
    move_head(&repo, "c3", "recipes/a.py");
    open_history(&s, &url, "a").await;
    assert_eq!(reads(&repo, "a"), 2, "a commit that touched a's code");
}

// What a session read is kept on disk by commit: the next session, at the
// same newest commit, reads none of it again, and one where the project moved
// reads again only what the commits in between touched. A cache kept for
// another instance behind the same name is not used.
#[tokio::test]
async fn a_history_outlives_the_session() {
    let repo = Arc::new(std::sync::Mutex::new(Repo { head: "c1".into(), ..Default::default() }));
    let first = fake_dss_q(repo_dss(repo.clone())).await;
    let dir = temp_dir("history");
    let session = |dss: String| {
        let dir = dir.clone();
        async move {
            let (s, url) = live(&dss).await;
            s.keep_histories_in(dir);
            for name in ["a", "b"] {
                open_history(&s, &url, name).await;
            }
            // What the tab read on demand is kept when the background reading
            // ends; there is no flow here, so the test says so itself.
            s.save_history("dev/P", &dss);
        }
    };
    session(first.clone()).await;
    session(first.clone()).await;
    assert_eq!((reads(&repo, "a"), reads(&repo, "b")), (1, 1), "same commit, next session");
    move_head(&repo, "c2", "recipes/b.py");
    session(first.clone()).await;
    assert_eq!((reads(&repo, "a"), reads(&repo, "b")), (1, 2), "a commit that touched b");
    // The same name, pointed at another DSS: nothing kept is vouched for.
    session(fake_dss_q(repo_dss(repo.clone())).await).await;
    assert_eq!(reads(&repo, "a"), 2, "another instance read a from the cache of the first");
    std::fs::remove_dir_all(dir).unwrap();
}

// An earlier version of a recipe's code is the code on DSS with the patch
// since that save undone — and is refused when the project has changes not
// yet committed, or when the code on DSS is not the newest commit's.
#[tokio::test]
async fn a_recipe_code_is_restored_from_the_patch_since_its_save() {
    let state = Arc::new(std::sync::Mutex::new((false, "print('b')\nprint(2)\n".to_string())));
    let st = state.clone();
    let dss: FakeQ = Arc::new(move |_, path, q, _| {
        let (uncommitted, payload) = st.lock().unwrap().clone();
        if path.ends_with("/git/status") {
            body(&json!({"hasUncommittedChanges": uncommitted}).to_string())
        } else if path.ends_with("/git/actions/log") {
            body(r#"{"entries":[{"commit":"new","author":"me","message":"Saved recipe: P.clean","timestamp":"2026-10-01T07:00:00.000Z"}]}"#)
        } else if path.ends_with("/git/actions/diff") {
            if q.get("commitFrom").map(String::as_str) != Some("old") || q.get("commitTo").map(String::as_str) != Some("new") {
                return (StatusCode::NOT_FOUND, r#"{"message":"commit inconnu"}"#).into_response();
            }
            body(
                r#"{"entries":[
                  {"changeType":"MODIFY","oldPath":"recipes/clean.py","newPath":"recipes/clean.py",
                   "fileChange":{"patch":["@@ -1,2 +1,2 @@","-print('a')","+print('b')"," print(2)"]}},
                  {"changeType":"MODIFY","oldPath":"recipes/clean.json","newPath":"recipes/clean.json",
                   "fileChange":{"patch":["@@ -1,1 +1,1 @@","-x","+y"]}}]}"#,
            )
        } else if path.contains("/recipes/clean") {
            body(&json!({"recipe": {"name": "clean", "type": "python"}, "payload": payload}).to_string())
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    });
    let (s, url) = live(&fake_dss_q(dss).await).await;
    let restore = |version: &'static str| {
        let (s, path) = (&s, format!("{url}/api/history/restore?project=P&name=clean&type=python&version={version}"));
        async move { get(s, "", &path).await }
    };

    let (status, got) = restore("old").await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["code"], "print('a')\nprint(2)\n");
    assert!(got["unchanged"].is_null() && got["settingsChanged"] == true, "{got}");
    let (status, got) = restore("new").await;
    assert_eq!((status, got["unchanged"].as_bool(), got["code"].as_str()), (StatusCode::OK, Some(true), Some("print('b')\nprint(2)\n")));

    state.lock().unwrap().1 = "print('c')\nprint(2)\n".into();
    let (status, got) = restore("old").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(got["error"].as_str().unwrap().contains("ne peut pas être reconstruite"), "{got}");
    *state.lock().unwrap() = (true, "print('b')\nprint(2)\n".into());
    let (status, got) = restore("old").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(got["error"].as_str().unwrap().contains("pas encore commitées"), "{got}");
}

/// The settings tests write the configuration file and read keys from the
/// environment, both of which belong to the whole process: they take turns.
static SETTINGS_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A server with a trousseau, writing its configuration into a directory of
/// its own; `dev` answers from `dss_url`. Hold the guard for the whole test.
async fn settings_server(dss_url: &str) -> (tokio::sync::MutexGuard<'static, ()>, Server, String, std::sync::Arc<crate::secret::Store>, std::path::PathBuf) {
    let turn = SETTINGS_TURN.lock().await;
    let dir = temp_dir("settings");
    // SAFETY: every test that reads these variables or the configuration file
    // holds SETTINGS_TURN, so nothing reads them while they change.
    unsafe {
        std::env::set_var("LEGATO_CONFIG_DIR", &dir);
        // The environment would otherwise mask whether a key reached the
        // trousseau, which is what these tests are about.
        std::env::remove_var("LEGATO_DEV_API_KEY");
        std::env::remove_var("LEGATO_GITLAB_TOKEN");
    }
    let cfg = Config {
        default_instance: "dev".into(),
        instances: vec![
            Instance { name: "dev".into(), url: dss_url.into(), role: Role::design(), ..Default::default() },
            Instance { name: "prod".into(), url: "https://dss-prod.invalid".into(), role: Role::automation(), ..Default::default() },
        ],
        gitlab: crate::config::GitLab { url: "https://gitlab.invalid".into(), group: "dataiku".into(), ..Default::default() },
        ..Default::default()
    };
    let s = Server::new(cfg, Some(crate::secret::Store::open(&dir).unwrap())).unwrap();
    let store = s.store.clone().unwrap();
    let ln = listen(0).await.unwrap();
    let url = format!("http://{}", ln.local_addr().unwrap());
    let srv = s.clone();
    tokio::spawn(async move { srv.serve(ln, std::future::pending()).await.unwrap() });
    (turn, s, url, store, dir)
}

async fn save_settings(s: &Server, url: &str, body: Value) -> (StatusCode, Value) {
    let (status, text) = call(s, url, Method::POST, "/api/settings", Some(body)).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn dev_only(extra: Value) -> Value {
    let mut b = json!({"instances": [{"name": "dev", "url": "https://dss-dev.invalid", "role": "design"}], "defaultInstance": "dev"});
    b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    b
}

fn dev_with(fields: Value) -> Value {
    let mut inst = json!({"name": "dev", "url": "https://dss-dev.invalid", "role": "design"});
    inst.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    json!({"instances": [inst], "defaultInstance": "dev"})
}

// The most important property of these settings: a key that went in never
// comes back out, and goes to the trousseau rather than the shareable file.
#[tokio::test]
async fn a_saved_key_goes_to_the_trousseau_and_never_comes_back() {
    let (_turn, s, url, store, dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    const KEY: &str = "dkuapi-DO-NOT-LEAK-ME-9182";
    let mut body = dev_with(json!({"apiKey": KEY}));
    body["gitlab"] = json!({"url": "https://gitlab.invalid", "group": "g", "token": "glpat-secret-token"});
    assert_eq!(save_settings(&s, &url, body).await.0, StatusCode::OK);
    let (_, text) = call(&s, &url, Method::GET, "/api/settings", None).await;
    assert!(!text.contains(KEY) && !text.contains("glpat-secret-token"), "a secret was echoed back");
    let got: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((got["instances"][0]["key"]["configured"].as_bool(), got["gitlab"]["token"]["configured"].as_bool()), (Some(true), Some(true)));
    assert_eq!(store.get("instance:dev:apiKey").as_deref(), Some(KEY));
    assert!(!std::fs::read_to_string(dir.join("config.json")).unwrap().contains(KEY), "the key was written into config.json");
    assert!(crate::secret::path(&dir).exists());
}

// An untouched key in plaintext in config.json is moved to the trousseau by
// the next save: what the panel's amber flag is for.
#[tokio::test]
async fn a_plaintext_key_is_migrated_out_of_the_config_file() {
    let (_turn, s, url, store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    s.cfg.lock().unwrap().cfg.instances[0].api_key = "dkuapi-LEGACY-PLAINTEXT-42".into();
    let (_, before) = get(&s, &url, "/api/settings").await;
    assert_eq!(before["instances"][0]["key"]["inFile"], true);
    let (status, after) = save_settings(&s, &url, dev_only(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(store.get("instance:dev:apiKey").as_deref(), Some("dkuapi-LEGACY-PLAINTEXT-42"));
    assert_eq!((after["instances"][0]["key"]["inFile"].as_bool(), after["instances"][0]["key"]["configured"].as_bool()), (Some(false), Some(true)));
}

// An absent key leaves it alone, an emptied one deletes it, and a removed
// instance does not leave its key behind.
#[tokio::test]
async fn a_key_field_is_kept_deleted_or_dropped_with_its_instance() {
    let (_turn, s, url, store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    store.set("instance:dev:apiKey", "dkuapi-KEEP-ME");
    store.set("instance:prod:apiKey", "dkuapi-prod");
    let (_, got) = save_settings(&s, &url, dev_with(json!({"url": "https://dss-dev-renamed.invalid"}))).await;
    assert_eq!(store.get("instance:dev:apiKey").as_deref(), Some("dkuapi-KEEP-ME"));
    assert_eq!(got["instances"][0]["url"], "https://dss-dev-renamed.invalid");
    assert!(store.get("instance:prod:apiKey").is_none(), "a removed instance kept its credential");

    let (_, got) = save_settings(&s, &url, dev_with(json!({"apiKey": ""}))).await;
    assert!(store.get("instance:dev:apiKey").is_none(), "an emptied field should delete the stored key");
    assert_eq!(got["instances"][0]["key"]["configured"], false);
}

// The environment wins, and the panel says so: a field that silently has no
// effect is a trap.
#[tokio::test]
async fn an_environment_override_is_reported_as_such() {
    let (_turn, s, url, store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    store.set("instance:dev:apiKey", "dkuapi-from-store");
    // SAFETY: SETTINGS_TURN is held.
    unsafe { std::env::set_var("LEGATO_DEV_API_KEY", "dkuapi-from-env") };
    let (_, got) = get(&s, &url, "/api/settings").await;
    unsafe { std::env::remove_var("LEGATO_DEV_API_KEY") };
    let key = &got["instances"][0]["key"];
    assert_eq!((key["fromEnv"].as_bool(), key["envVar"].as_str()), (Some(true), Some("LEGATO_DEV_API_KEY")));
    assert!(key["source"].as_str().unwrap().contains("LEGATO_DEV_API_KEY"));
}

// A refused form leaves the trousseau and the file as they were: the two move
// together or not at all.
#[tokio::test]
async fn invalid_settings_are_refused_without_touching_the_store() {
    let (_turn, s, url, store, dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    store.set("instance:dev:apiKey", "dkuapi-original");
    let body = json!({"instances": [{"name": "dev", "url": "not-a-url", "role": "design", "apiKey": "dkuapi-should-not-land"}]});
    assert_eq!(save_settings(&s, &url, body).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(store.get("instance:dev:apiKey").as_deref(), Some("dkuapi-original"));
    assert!(!dir.join("config.json").exists(), "a refused save wrote a config file");
    // A field this side does not know is refused, not dropped.
    assert_eq!(save_settings(&s, &url, dev_with(json!({"extra": 1}))).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_settings_save_drops_the_cached_flow() {
    let hits = Arc::new(AtomicUsize::new(0));
    let dss = fake_dss(flow_of(8, hits.clone())).await;
    let (_turn, s, url, store, _dir) = settings_server(&dss).await;
    store.set("instance:dev:apiKey", "test-key");
    get(&s, &url, "/api/flow?project=SALES").await;
    get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let (status, _) = save_settings(&s, &url, json!({"instances": [{"name": "dev", "url": dss, "role": "design"}], "defaultInstance": "dev"})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits.load(Ordering::SeqCst), 2, "a settings change must drop the cache");
}

#[tokio::test]
async fn the_storage_line_is_truthful() {
    let (_turn, s, url, _store, dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    let (_, got) = get(&s, &url, "/api/settings").await;
    let st = &got["storage"];
    assert_eq!((st["encrypted"].as_bool(), st["scheme"].as_str()), (Some(crate::secret::encrypted()), Some(crate::secret::scheme())));
    assert!(st["secretsPath"].as_str().unwrap().starts_with(dir.to_str().unwrap()));
    assert!(!st["detail"].as_str().unwrap().is_empty());

    // Without a trousseau there is nowhere to put a key, and the panel says so.
    let (bare, bare_url) = live(&fake_dss(flow_of(4, Default::default())).await).await;
    let (_, got) = get(&bare, &bare_url, "/api/settings").await;
    assert!(got["storage"]["detail"].as_str().unwrap().contains("indisponible"));
}

// The probe uses what is in the form, not what is saved.
#[tokio::test]
async fn a_connection_test_uses_the_submitted_values() {
    let dss = fake_dss(flow_of(4, Default::default())).await;
    let (_turn, s, url, _store, _dir) = settings_server(&dss).await;
    let probe = |body: Value| call(&s, &url, Method::POST, "/api/settings/test", Some(body));
    let (status, text) = probe(json!({"name": "scratch", "url": dss, "role": "design", "apiKey": "typed-key"})).await;
    assert_eq!(status, StatusCode::OK);
    let res: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((res["ok"].as_bool(), res["projects"].as_i64()), (Some(true), Some(2)), "{res}");

    let (_, text) = probe(json!({"name": "nokey", "url": "https://dss.invalid", "role": "design"})).await;
    let res: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["hint"].as_str().unwrap().contains("LEGATO_NOKEY_API_KEY"), "{res}");
}

// A preference survives a save that does not mention it, and an unknown value
// is refused; the start theme is stamped on the page.
#[tokio::test]
async fn preferences_are_saved_kept_when_absent_and_refused_when_unknown() {
    let (_turn, s, url, _store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    let (_, got) = save_settings(&s, &url, dev_only(json!({"ignoreRunAs": true, "theme": "dark", "sqlKeywords": "upper", "sqlNames": "upper"}))).await;
    assert_eq!((got["ignoreRunAs"].as_bool(), got["theme"].as_str()), (Some(true), Some("dark")));
    assert!(s.diff_options().ignore_run_as);
    let (_, got) = save_settings(&s, &url, dev_only(json!({}))).await;
    assert_eq!((got["ignoreRunAs"].as_bool(), got["theme"].as_str(), got["sqlKeywords"].as_str()), (Some(true), Some("dark"), Some("upper")));
    let (_, page) = call(&s, &url, Method::GET, "/", None).await;
    assert!(page.contains(r#"data-start-theme="dark""#), "the page does not carry the start theme");
    for bad in [json!({"theme": "purple"}), json!({"sqlKeywords": "Upper"}), json!({"sqlNames": "title"})] {
        assert_eq!(save_settings(&s, &url, dev_only(bad.clone())).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }

    // The formatter writes the words in the case saved.
    let (_, text) = call(&s, &url, Method::POST, "/api/recipe/format", Some(json!({"type": "sql_query", "code": "select a from t  \n"}))).await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], "SELECT a FROM t\n");
}

#[tokio::test]
async fn declared_instance_variables_are_saved_kept_and_refused_when_malformed() {
    let (_turn, s, url, _store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    let decl = "snowflake_env = DEV\n";
    let (_, got) = save_settings(&s, &url, dev_with(json!({"variables": decl}))).await;
    assert_eq!(got["instances"][0]["variables"], decl);
    let (_, got) = save_settings(&s, &url, dev_with(json!({}))).await;
    assert_eq!(got["instances"][0]["variables"], decl, "an untouched field must keep the declaration");
    assert_eq!(save_settings(&s, &url, dev_with(json!({"variables": "snowflake_env"}))).await.0, StatusCode::BAD_REQUEST);
}

// What is switched off is kept, handed back as switches, refused when it names
// nothing, left alone by a save that does not mention it, and in force for the
// next reading and the next formatting.
#[tokio::test]
async fn switched_off_sql_rules_and_steps_are_kept_and_followed() {
    let (_turn, s, url, _store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    let lint_of = |code: &'static str| {
        let (s, url) = (&s, url.clone());
        async move {
            let (_, text) = call(s, &url, Method::POST, "/api/sql/lint", Some(json!({"type": "sql_query", "context": "recipe", "code": code}))).await;
            let res: Value = serde_json::from_str(&text).unwrap();
            res["notes"].as_array().unwrap().iter().map(|n| n["rule"].as_str().unwrap().to_string()).collect::<Vec<_>>().join(" ")
        }
    };
    let off = |got: &Value| {
        let mut out = vec![];
        for list in ["sqlLint", "sqlFormat"] {
            out.extend(got[list].as_array().unwrap().iter().filter(|r| r["on"] == false).map(|r| r["id"].as_str().unwrap().to_string()));
        }
        out.join(" ")
    };
    let code = "SELECT *\nFROM t\n\tWHERE a = NULL\n";
    assert_eq!(lint_of(code).await, "select-star whitespace null-comparison");
    let (_, got) = save_settings(&s, &url, dev_only(json!({"sqlLintOff": ["select-star", "select-star"], "sqlFormatOff": ["tabs"]}))).await;
    assert_eq!(off(&got), "select-star tabs");
    assert_eq!(got["sqlLint"].as_array().unwrap().len(), crate::dss::sqlrules::LINT_RULES.len());
    // The tab is kept by the formatter, so it is no longer a remark either.
    assert_eq!(lint_of(code).await, "null-comparison");
    let (_, text) = call(&s, &url, Method::POST, "/api/recipe/format", Some(json!({"type": "sql_query", "code": "select a\n\tfrom t  \n"}))).await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], "select a\n\tfrom t\n");

    let (_, got) = save_settings(&s, &url, dev_only(json!({}))).await;
    assert_eq!(off(&got), "select-star tabs", "a save that does not mention them changed the switches");
    let (_, got) = save_settings(&s, &url, dev_only(json!({"sqlLintOff": [], "sqlFormatOff": []}))).await;
    assert_eq!(off(&got), "");
    for bad in [json!({"sqlLintOff": ["select-start"]}), json!({"sqlFormatOff": ["select-start"]})] {
        assert_eq!(save_settings(&s, &url, dev_only(bad)).await.0, StatusCode::BAD_REQUEST);
    }
}

// Without a project the tour is its first step, choosing one; a project never
// read is refused rather than read behind the page's back.
#[tokio::test]
async fn the_tour_opens_on_choosing_a_project_and_needs_its_flow() {
    let (s, url) = live("http://127.0.0.1:1").await;
    let (status, got) = get(&s, &url, "/api/tour").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((got["steps"].as_array().map(Vec::len), got["steps"][0]["id"].as_str(), got["steps"][0]["await"].as_str()), (Some(1), Some("open"), Some("flow")));
    let (status, got) = get(&s, &url, "/api/tour?project=NOPE").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(got["error"].as_str().unwrap().contains("pas encore lu"));
}

// server_test.go's cases the tests above did not cover.

#[tokio::test]
async fn instances_report_key_availability() {
    let mut cfg = config_for("https://dev.example.com");
    // A name no environment carries a key for.
    cfg.instances.push(Instance { name: "prod-nokey-test".into(), url: "https://prod.example.com".into(), role: Role::automation(), ..Default::default() });
    let (s, url) = live_with(cfg).await;
    let (status, v) = get(&s, &url, "/api/instances").await;
    assert_eq!(status, 200, "{v}");
    let inst = v["instances"].as_array().cloned().unwrap_or_default();
    assert_eq!(inst.len(), 2, "{v}");
    let (dev, prod) = (&inst[0], &inst[1]);
    assert_eq!(dev["hasKey"], true, "dev has a key and should report it");
    assert_eq!(dev["writable"], true, "a design instance should be writable");
    assert_eq!(prod["hasKey"], false, "prod has no key and should not claim one");
    assert_eq!(prod["writable"], false, "an automation instance must not be reported as writable");
}

/// `zonedDSS`: three objects in two zones, and a third zone holding nothing
/// of this flow.
fn zoned_dss() -> Fake {
    Arc::new(|_, path, _| {
        if path.ends_with("/flow/zones/") {
            body(
                r##"[
                  {"id":"zin","name":"Ingestion","color":"#4c8dff",
                   "items":[{"objectId":"src","objectType":"DATASET"},{"objectId":"clean","objectType":"RECIPE"}]},
                  {"id":"zout","name":"Diffusion","color":"#46c0a0","items":[{"objectId":"out","objectType":"DATASET"}]},
                  {"id":"zempty","name":"Vide","items":[{"objectId":"absent","objectType":"DATASET"}]}
                ]"##,
            )
        } else if path.ends_with("/flow/graph/") {
            body(
                r#"{"nodes":{
                  "src":{"ref":"src","type":"COMPUTABLE_DATASET","successors":["clean"],"predecessors":[]},
                  "clean":{"ref":"clean","type":"RUNNABLE_RECIPE","recipeType":"python","successors":["out"],"predecessors":["src"]},
                  "out":{"ref":"out","type":"COMPUTABLE_DATASET","successors":[],"predecessors":["clean"]}}}"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

#[tokio::test]
async fn the_flow_carries_zone_bands_and_per_node_zones() {
    let (s, url) = live(&fake_dss(zoned_dss()).await).await;
    let (status, v) = get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(status, 200, "{v}");
    let zones = v["zones"].as_array().cloned().unwrap_or_default();
    assert_eq!(zones.len(), 2, "the 2 zones that have nodes here: {zones:?}");
    assert!(zones[0]["name"] == "Ingestion" && zones[0]["color"] == "#4c8dff", "first band = {}", zones[0]);
    assert_eq!(v["stats"]["zoneCount"], 2);
    let zone_of = |id: &str| v["nodes"].as_array().and_then(|n| n.iter().find(|n| n["id"] == id)).map(|n| n["zone"].clone());
    assert_eq!(zone_of("src"), Some(json!("zin")));
    assert_eq!(zone_of("out"), Some(json!("zout")));
}

/// Zones are decoration over a graph that stands without them, so an instance
/// that will not serve them must still serve the flow.
#[tokio::test]
async fn unavailable_zones_do_not_fail_the_flow() {
    let dss = fake_dss(Arc::new(|_, path, _| {
        if path.ends_with("/flow/graph/") {
            body(&synthetic_flow(4))
        } else {
            (StatusCode::NOT_FOUND, r#"{"message":"no such endpoint"}"#).into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    let (status, v) = get(&s, &url, "/api/flow?project=SALES").await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["nodes"].as_array().map_or(0, Vec::len), 4);
    assert!(v["zones"].as_array().is_none_or(Vec::is_empty), "no bands when zones are unavailable: {}", v["zones"]);
}

/// `schemaDSS`: two datasets, one with no schema at all; listings counted.
fn schema_dss(hits: Arc<AtomicUsize>) -> Fake {
    Arc::new(move |_, path, _| {
        if path.ends_with("/datasets/") {
            hits.fetch_add(1, Ordering::SeqCst);
            body(
                r#"[{"name":"clients","type":"PostgreSQL","schema":{"columns":[{"name":"client_id","type":"bigint"},{"name":"segment","type":"string"}]}},
                    {"name":"brut","type":"Filesystem"}]"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

#[tokio::test]
async fn the_columns_index_every_dataset_schema() {
    let (s, url) = live(&fake_dss(schema_dss(Default::default())).await).await;
    let (status, v) = get(&s, &url, "/api/columns?project=SALES").await;
    assert_eq!(status, 200, "{v}");
    assert!(v["datasetCount"] == 2 && v["columnCount"] == 2, "counts: {v}");
    // Alphabetical, so a reader is not handed DSS's own ordering; a dataset
    // DSS knows nothing about stays in the index with no columns.
    let ds = v["datasets"].as_array().cloned().unwrap_or_default();
    assert!(ds[0]["name"] == "brut" && ds[0]["columns"].as_array().is_none_or(Vec::is_empty), "brut: {}", ds[0]);
    assert_eq!(ds[1]["columns"][0]["name"], "client_id");
}

/// The index is heavier than the flow and most visits never need it, so it is
/// worth caching and worth proving it is cached.
#[tokio::test]
async fn the_columns_are_cached() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (s, url) = live(&fake_dss(schema_dss(hits.clone())).await).await;
    for i in 0..3 {
        assert_eq!(get(&s, &url, "/api/columns?project=SALES").await.0, 200, "call {i}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1, "DSS hits");
    assert_eq!(get(&s, &url, "/api/columns?project=SALES&refresh=1").await.0, 200);
    assert_eq!(hits.load(Ordering::SeqCst), 2, "after refresh");
    assert_eq!(get(&s, &url, "/api/columns").await.0, 400, "the columns require a project");
}

/// An instance that prefixes its objects with their project: the build is
/// asked with bare names, and the job's steps land on the flow's names even
/// after the cached flow has aged out — a build outlasts a minute.
#[tokio::test]
async fn build_and_job_on_an_instance_that_prefixes_its_objects() {
    let asked = Arc::new(std::sync::Mutex::new(String::new()));
    let a = asked.clone();
    let dss = fake_dss(Arc::new(move |method, path, raw| {
        if path.ends_with("/flow/zones/") {
            body("[]")
        } else if path.ends_with("/flow/graph/") {
            body(
                r#"{"nodes":{
                  "SALES.src":{"ref":"SALES.src","type":"COMPUTABLE_DATASET","successors":["SALES.r"]},
                  "SALES.r":{"ref":"SALES.r","type":"RUNNABLE_RECIPE","recipeType":"sql_query","predecessors":["SALES.src"],"successors":["SALES.out"]},
                  "SALES.out":{"ref":"SALES.out","type":"COMPUTABLE_DATASET","predecessors":["SALES.r"]}}}"#,
            )
        } else if path.ends_with("/jobs/") && method == Method::POST {
            *a.lock().unwrap() = raw.to_string();
            body(r#"{"id":"job1"}"#)
        } else if path.contains("/jobs/job1") {
            // The steps come back prefixed, which is how such an instance spells them.
            body(r#"{"baseStatus":{"state":"RUNNING"},"globalState":{"activities":{"a1":{"state":"RUNNING","def":{"targets":[{"projectKey":"SALES","id":"SALES.out"}]}}}}}"#)
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    assert_eq!(get(&s, &url, "/api/flow?project=SALES").await.0, 200);
    let (status, resp) = call(&s, &url, Method::POST, "/api/build", Some(json!({"project": "SALES", "object": "SALES.out", "mode": "RECURSIVE_BUILD"}))).await;
    assert_eq!(status, 200, "{resp}");
    // Bare, because DSS is already being told which project this is.
    let asked = asked.lock().unwrap().clone();
    assert!(asked.contains(r#""id":"out""#), "build asked = {asked}");
    for f in s.cache.write().unwrap().flows.values_mut() {
        f.fetched -= CACHE_TTL * 2;
    }
    let (status, job) = get(&s, &url, "/api/job?project=SALES&job=job1").await;
    assert_eq!(status, 200, "{job}");
    let acts = job["activities"].as_array().cloned().unwrap_or_default();
    assert!(acts.len() == 1 && acts[0]["target"] == "SALES.out", "steps = {acts:?}");
}

#[tokio::test]
async fn a_build_brings_the_producer_schema_up_to_date_first() {
    let order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let o = order.clone();
    let dss = fake_dss(Arc::new(move |method, path, _| {
        if path.ends_with("/recipes/clean/schema-update") {
            body(r#"{"computables":[{"datasetName":"out","type":"DATASET","newSchema":{"columns":[{"name":"score","type":"double"}]}}]}"#)
        } else if path.ends_with("/datasets/out") {
            body(r#"{"schema":{"columns":[]}}"#)
        } else if path.ends_with("/actions/updateOutputSchema") {
            o.lock().unwrap().push("schema");
            body("{}")
        } else if path.ends_with("/jobs/") && method == Method::POST {
            o.lock().unwrap().push("job");
            body(r#"{"id":"Build_1"}"#)
        } else if path.ends_with("/flow/graph/") {
            body(
                r#"{"nodes":{
                  "src":{"ref":"src","type":"COMPUTABLE_DATASET","successors":["clean"],"predecessors":[]},
                  "clean":{"ref":"clean","type":"RUNNABLE_RECIPE","recipeType":"sql_query","successors":["out"],"predecessors":["src"]},
                  "out":{"ref":"out","type":"COMPUTABLE_DATASET","successors":[],"predecessors":["clean"]}}}"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    let (status, resp) = call(&s, &url, Method::POST, "/api/build", Some(json!({"project": "SALES", "object": "out", "mode": "NON_RECURSIVE_FORCED_BUILD"}))).await;
    assert_eq!(status, 200, "{resp}");
    assert_eq!(*order.lock().unwrap(), ["schema", "job"], "the schema updated before the job starts");
    assert!(resp.contains(r#""schemaUpdated":["out"]"#), "the response does not say what was updated: {resp}");
}

/// A rename goes to DSS's own action and drops the cached graph, which names
/// the recipe; an instance that is not a design node never sees the request.
#[tokio::test]
async fn a_recipe_rename_reaches_dss_only_from_a_design_node() {
    let got = Arc::new(std::sync::Mutex::new((0, Value::Null)));
    let g = got.clone();
    let dss = fake_dss(Arc::new(move |_, path, raw| {
        if path.ends_with("/actions/renameRecipe") {
            let mut g = g.lock().unwrap();
            g.0 += 1;
            g.1 = serde_json::from_str(raw).unwrap();
        } else if path.ends_with("/flow/graph/") {
            return body(&synthetic_flow(4));
        }
        body("{}")
    }))
    .await;
    let (s, url) = live(&dss).await;
    get(&s, &url, "/api/flow?project=SALES").await;
    assert!(!s.cache.read().unwrap().flows.is_empty(), "the flow was not cached");
    let rename = json!({"project": "SALES", "name": "compute_a", "newName": "prepare_a"});
    let (status, resp) = call(&s, &url, Method::POST, "/api/recipe/rename", Some(rename.clone())).await;
    assert_eq!(status, 200, "{resp}");
    let (calls, body_sent) = got.lock().unwrap().clone();
    assert!(calls == 1 && body_sent["oldName"] == "compute_a" && body_sent["newName"] == "prepare_a", "DSS got {body_sent}");
    assert!(s.cache.read().unwrap().flows.is_empty(), "the cached graph still names the old recipe");

    let (s, url) = live_read_only(&dss).await;
    let (status, _) = call(&s, &url, Method::POST, "/api/recipe/rename", Some(rename)).await;
    assert!(status == 403 && got.lock().unwrap().0 == 1, "automation node: status {status}, DSS called");
}

/// A settings save writes the description and tags into the definition DSS
/// returned, with DSS's own code: never the editor's buffer, never a struct.
#[tokio::test]
async fn recipe_settings_save_on_the_definition_as_read() {
    let stored = Arc::new(std::sync::Mutex::new(r#"{"recipe":{"type":"sql_query","name":"r","shortDesc":"","tags":[],"extra":{"k":1}},"payload":"SELECT 1"}"#.to_string()));
    let put = Arc::new(std::sync::Mutex::new(None::<Value>));
    let (st, p) = (stored.clone(), put.clone());
    let dss = fake_dss(Arc::new(move |method, _, raw| {
        if method == Method::PUT {
            *p.lock().unwrap() = Some(serde_json::from_str(raw).unwrap());
            return body("{}");
        }
        body(&st.lock().unwrap())
    }))
    .await;
    let (s, url) = live(&dss).await;
    let (status, resp) = call(&s, &url, Method::POST, "/api/recipe/settings", Some(json!({"project": "P", "name": "r", "shortDesc": " Les tarifs ", "tags": ["prod", " ", ""]}))).await;
    assert_eq!(status, 200, "{resp}");
    let sent = put.lock().unwrap().clone().expect("nothing written");
    let recipe = &sent["recipe"];
    assert!(recipe["shortDesc"] == "Les tarifs" && !recipe["extra"].is_null() && sent["payload"] == "SELECT 1", "DSS got {sent}");
    assert_eq!(recipe["tags"], json!(["prod"]));

    // The same labels again: nothing is written.
    *put.lock().unwrap() = None;
    *stored.lock().unwrap() = r#"{"recipe":{"type":"sql_query","shortDesc":"Les tarifs","tags":["prod"]},"payload":""}"#.into();
    call(&s, &url, Method::POST, "/api/recipe/settings", Some(json!({"project": "P", "name": "r", "shortDesc": "Les tarifs", "tags": ["prod"]}))).await;
    assert!(put.lock().unwrap().is_none(), "an unchanged save was written");
}

// settings_test.go's cases the settings tests above did not cover.

#[tokio::test]
async fn the_settings_endpoints_require_the_token() {
    let (_turn, _s, url, _store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    for path in ["/api/settings", "/api/settings/test"] {
        let status = reqwest::Client::new().post(format!("{url}{path}")).json(&json!({})).send().await.unwrap().status();
        assert_eq!(status, 403, "{path} without a token");
    }
}

#[tokio::test]
async fn lint_reads_the_text_it_is_sent() {
    let (s, url) = live("http://unused").await;
    let lint = |req: Value| {
        let (s, url) = (s.clone(), url.clone());
        async move {
            let (_, text) = call(&s, &url, Method::POST, "/api/sql/lint", Some(req)).await;
            let v: Value = serde_json::from_str(&text).unwrap();
            v["notes"].as_array().cloned().expect("notes, empty rather than absent")
        }
    };
    let sql = "SELECT * FROM t JOIN u";
    assert_eq!(lint(json!({"type": "sql_query", "code": sql})).await.len(), 2, "recipe");
    let console = lint(json!({"context": "console", "code": sql})).await;
    assert!(console.len() == 1 && console[0]["rule"] == "join-without-on", "console: {console:?}");
    assert!(lint(json!({"type": "python", "code": sql})).await.is_empty(), "python");
    // The columns are judged against the inputs the editor was opened with.
    let cols = lint(json!({"type": "sql_query", "code": "SELECT b FROM t\n", "inputs": [{"dataset": "t", "columns": [{"name": "A"}]}]})).await;
    assert!(cols.len() == 1 && cols[0]["rule"] == "unknown-column", "colonne: {cols:?}");
}

#[tokio::test]
async fn the_sql_names_case_drives_the_completion() {
    let (_turn, s, url, _store, _dir) = settings_server(&fake_dss(flow_of(4, Default::default())).await).await;
    let (status, got) = save_settings(&s, &url, dev_only(json!({"sqlNames": "upper"}))).await;
    assert!(status == StatusCode::OK && got["sqlNames"] == "upper", "{got}");
    let ask = json!({"type": "sql_query", "text": "SELECT  FROM clients", "caret": 7, "ask": "columns",
                     "inputs": [{"dataset": "clients", "columns": [{"name": "client_id"}]}]});
    let (_, text) = call(&s, &url, Method::POST, "/api/recipe/scope", Some(ask)).await;
    let got: Value = serde_json::from_str(&text).unwrap();
    let rel = got["relations"].as_array().cloned().unwrap_or_default();
    assert!(rel.len() == 1 && rel[0]["columns"][0]["name"] == "CLIENT_ID", "got {got}");
}

// changes_test.go and scope_test.go's cases the tests above did not cover.

#[tokio::test]
async fn changes_hide_who_is_asked_and_say_who_i_am() {
    let now = chrono::Utc::now().timestamp_millis();
    let auth_ok = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let ok = auth_ok.clone();
    let dss = fake_dss(Arc::new(move |_, path, _| {
        if path.ends_with("/auth/info") {
            if !ok.load(Ordering::SeqCst) {
                return StatusCode::NOT_FOUND.into_response();
            }
            body(r#"{"authIdentifier":"me"}"#)
        } else if path.ends_with("/timeline") {
            body(&format!(
                r#"{{"items":[{{"time":{now},"user":"me","action":"EDIT","objectType":"RECIPE","objectId":"a"}},
                              {{"time":{now},"user":"bob","action":"EDIT","objectType":"RECIPE","objectId":"b"}}]}}"#
            ))
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    let (_, v) = get(&s, &url, "/api/changes?project=P&days=1&hide=me").await;
    let objects = v["objects"].as_array().cloned().unwrap_or_default();
    assert!(v["me"] == "me" && objects.len() == 1 && objects[0]["id"] == "b" && v["contributors"].as_array().map_or(0, Vec::len) == 2, "resp = {v}");

    auth_ok.store(false, Ordering::SeqCst);
    let (s, url) = live(&dss).await;
    let (_, v) = get(&s, &url, "/api/changes?project=P&days=1").await;
    assert!(v["meUnread"].as_str().is_some_and(|m| !m.is_empty()) && v["objects"].as_array().map_or(0, Vec::len) == 2, "without an identity, that is said: {v}");
}

/// The flow is stale when others did something after the point it was read
/// at, on the feed's own clock; what the person's key did is not.
#[tokio::test]
async fn the_flow_is_stale_when_others_acted_after_the_reading_point() {
    let dss = fake_dss(Arc::new(|_, path, _| {
        if path.ends_with("/auth/info") {
            body(r#"{"authIdentifier":"me"}"#)
        } else if path.ends_with("/timeline") {
            body(
                r#"{"items":[
                  {"time":3000,"user":"bob","action":"EDIT","objectType":"RECIPE","objectId":"b"},
                  {"time":2500,"user":"me","action":"EDIT","objectType":"RECIPE","objectId":"mine"},
                  {"time":2000,"user":"bob","action":"EDIT","objectType":"DATASET","objectId":"before"}]}"#,
            )
        } else {
            StatusCode::NOT_FOUND.into_response()
        }
    }))
    .await;
    let (s, url) = live(&dss).await;
    let ask = |since: &'static str| {
        let (s, url) = (s.clone(), url.clone());
        async move {
            let (status, v) = get(&s, &url, &format!("/api/flow/stale?project=P&since={since}")).await;
            assert_eq!(status, 200, "{v}");
            v
        }
    };
    let n = |v: &Value| v["objects"].as_array().map_or(0, Vec::len);
    let got = ask("0").await;
    assert!(got["newest"] == 3000 && n(&got) == 0, "without a point: {got}");
    let got = ask("2000").await;
    assert!(n(&got) == 1 && got["objects"][0]["id"] == "b" && got.get("more").is_none(), "since 2000: {got}");
    let got = ask("3000").await;
    assert_eq!(n(&got), 0, "since the newest, nothing: {got}");
}

#[tokio::test]
async fn the_scope_follows_the_text_as_typed() {
    let (s, url) = live("http://unused").await;
    let text = "WITH base AS (SELECT client_id AS id FROM clients)\nSELECT  FROM base";
    let ask = json!({"type": "sql_query", "text": text, "caret": text.find("  FROM base").unwrap() + 1, "ask": "columns",
                     "inputs": [{"dataset": "clients", "columns": [{"name": "client_id", "type": "bigint"}]}]});
    let (status, body) = call(&s, &url, Method::POST, "/api/recipe/scope", Some(ask)).await;
    assert_eq!(status, 200, "{body}");
    let got: Value = serde_json::from_str(&body).unwrap();
    let rel = got["relations"].as_array().cloned().unwrap_or_default();
    assert!(rel.len() == 1 && rel[0]["label"] == "CTE base" && rel[0]["columns"][0]["name"] == "id", "got {got}");
    // And not without the session token.
    let status = reqwest::Client::new().post(format!("{url}/api/recipe/scope")).json(&json!({})).send().await.unwrap().status();
    assert_ne!(status, 200, "answered without the session token");
}
