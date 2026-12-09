//! A project's flow, laid out here and sent in final coordinates; the column
//! index searches run against; and the one thing this client asks Dataiku to
//! *do* from the flow: build.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::{CACHE_TTL, Params, Server, bad, body, elapsed_ms, fail, not_allowed, now_rfc3339, ok, param, project_key, refuse, within};
use crate::config::Instance;
use crate::dss::build::{Activity, BuildMode, BuildTarget, Failure, build_target_type};
use crate::dss::projects::{DatasetSchema, ObjectTypes};
use crate::dss::{self, Client};
use crate::layout::{self, Lane};
use crate::model::{BuildState, Detail, Graph, Node, NodeKind};

pub(crate) struct CachedFlow {
    pub payload: Arc<FlowResponse>,
    pub fetched: Instant,
    pub graph: Arc<Graph>,
    /// The font calibration the payload was laid out with. The graph is
    /// independent of it, so a window with different metrics re-runs the
    /// layout on the graph already in hand rather than reading the project
    /// again.
    scale: f64,
    /// The lane names the layout was run with, written out: a rename changes
    /// the lanes' widths, so it is a second reason to lay out again.
    lanes: String,
}

pub(crate) struct CachedColumns {
    pub payload: Arc<ColumnsResponse>,
    pub fetched: Instant,
}

/// A laid-out node plus the metadata the renderer needs for its label, colour
/// and detail panel.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FlowNode {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sub_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub foreign: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub zone: String,
    /// What a recipe's chip says ("SQL", "Prepare"), the same string the
    /// layout sized the chip for — so the two cannot disagree.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub operation: String,
    /// The inspector's lines about a dataset, carried with the flow so that
    /// selecting one shows them at once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<Detail>,
    /// How up to date the object is, and when it was last written, in
    /// milliseconds since the epoch. Both are absent when the instance did not
    /// say, and the flow is then drawn without them.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_built: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub layer: usize,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// The complete payload for one project's flow.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FlowResponse {
    pub project_key: String,
    pub instance: String,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<layout::Edge>,
    pub width: f64,
    pub height: f64,
    /// The boxes to paint behind the flow, absent when the project has none or
    /// when DSS would not give them up.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<layout::ZoneBox>,
    /// What runs between zones, one entry per ordered pair: drawn in place of
    /// the individual dependencies crossing between boxes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zone_links: Vec<layout::ZoneLink>,
    /// The zones' columns grouped by colour, each with a header.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<Lane>,
    /// The objects of other zones drawn again beside the recipes that read or
    /// write them. Each names the object it stands for, which is all the page
    /// needs to draw it as that object.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proxies: Vec<layout::Proxy>,
    /// What a zone's colour is picked from when it is edited.
    pub zone_palette: Vec<&'static str>,
    /// Surfaced in the UI: they make the tool's speed legible and give an
    /// immediate sense of a flow's size.
    pub stats: FlowStats,
}

/// The flow's size and what the layout cost.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct FlowStats {
    pub node_count: usize,
    pub edge_count: usize,
    pub layer_count: usize,
    pub crossings: usize,
    pub zone_count: usize,
    #[serde(rename = "fetchMs")]
    pub fetch_ms: i64,
    #[serde(rename = "layoutMs")]
    pub layout_ms: i64,
    pub cached: bool,
    pub fetched_at: String,
}

fn lanes_signature(names: &HashMap<String, String>) -> String {
    format!("{:?}", names.iter().collect::<BTreeMap<_, _>>())
}

impl Server {
    /// The cached graph, however old, for the one question age does not spoil:
    /// what an object is called. Everything else about a flow — what is up to
    /// date, what exists — goes through `cached` and its TTL.
    pub(crate) fn graph_for_names(&self, key: &str) -> Option<Arc<Graph>> {
        self.cache.read().unwrap().flows.get(key).map(|hit| hit.graph.clone())
    }

    pub(crate) fn cached(&self, key: &str) -> Option<(Arc<FlowResponse>, Arc<Graph>, f64, String, Instant)> {
        let c = self.cache.read().unwrap();
        let hit = c.flows.get(key).filter(|hit| hit.fetched.elapsed() <= CACHE_TTL)?;
        Some((hit.payload.clone(), hit.graph.clone(), hit.scale, hit.lanes.clone(), hit.fetched))
    }

    /// Drops a project's cached flow, so that the next view of it is fetched
    /// rather than remembered.
    pub(crate) fn forget(&self, key: &str) {
        self.cache.write().unwrap().flows.remove(key);
    }

    /// The project's flow, from the cache when it is warm. A build needs the
    /// graph only to work out what a recipe writes, which is not worth a second
    /// fetch of something the flow view has almost always just loaded.
    pub(crate) async fn graph_for(&self, client: &Client, project: &str) -> Result<Arc<Graph>> {
        if let Some((_, graph, ..)) = self.cached(&project_key(client, project)) {
            return Ok(graph);
        }
        let mut graph = client.flow_graph(project).await?;
        // Zones and types are both decoration over a graph that is complete
        // without them: a failure on either is not one, and the caller asked
        // for the graph.
        if let Ok((zones, by_ref)) = client.flow_zones(project).await {
            graph.attach_zones(zones, &by_ref);
        }
        if let Ok(types) = client.object_types(project).await {
            types.attach_types(&mut graph);
        }
        Ok(Arc::new(graph))
    }

    fn store_flow(&self, key: &str, payload: Arc<FlowResponse>, fetched: Instant, graph: Arc<Graph>, scale: f64, lanes: String) {
        self.cache.write().unwrap().flows.insert(key.to_string(), CachedFlow { payload, fetched, graph, scale, lanes });
    }
}

/// A project's flow graph with what everything drawn from it needs on top:
/// what each object is, and which zone it is in.
pub(crate) async fn read_graph(client: &Client, instance: &str, project: &str) -> Result<(Graph, Option<ObjectTypes>)> {
    // The zones and the types are fetched alongside the graph rather than
    // after it: they are more round trips to the same instance, and paying for
    // them serially would show up directly in the number this page puts on
    // screen.
    let (graph, zones, types) = tokio::join!(client.flow_graph(project), client.flow_zones(project), client.object_types(project));
    let mut graph = graph?;
    // What each object is, which the flow graph does not carry on the
    // instances probed so far; failing costs the types, not the flow.
    let types = types.map_err(|e| crate::journal!("ui: types of {instance}/{project} unavailable: {e:#}")).ok();
    if let Some(t) = &types {
        t.attach_types(&mut graph);
    }
    // Zones are decoration: a flow without them is complete and correct, so a
    // failure here is logged and the graph is served anyway. The endpoint is
    // undocumented and has moved between DSS versions, which makes this the
    // difference between a plainer flow and no flow at all.
    match zones {
        Ok((zones, by_ref)) => graph.attach_zones(zones, &by_ref),
        Err(e) => crate::journal!("ui: zones of {instance}/{project} unavailable: {e:#}"),
    }
    Ok((graph, types))
}

/// The page's measurement of the calibration string, as the factor the layout
/// corrects its advance table by.
///
/// Bounded, and not out of vague caution: the value comes from a URL
/// parameter, and a layout computed with a factor of a thousand would give
/// cards wider than the canvas and a flow nothing can show. Out of bounds, the
/// table is kept as measured.
pub(crate) fn flow_scale(em: &str) -> f64 {
    let cal = layout::calibration_width();
    match em.trim().parse::<f64>() {
        Ok(got) if got > 0.0 && cal > 0.0 => {
            let scale = got / cal;
            if (0.5..=2.0).contains(&scale) { scale } else { 1.0 }
        }
        _ => 1.0,
    }
}

/// The build state as the frontend spells it, with Unknown left empty so that
/// it disappears from the payload rather than arriving as a word the renderer
/// would have to know to ignore.
fn state_name(s: BuildState) -> String {
    if s == BuildState::Unknown { String::new() } else { s.as_str().to_string() }
}

/// Runs the layout and merges it with node metadata.
pub fn build_flow_response(
    graph: &Graph,
    instance: &str,
    fetch_ms: i64,
    scale: f64,
    lane_names: &HashMap<String, String>,
    frame: Vec<Lane>,
) -> FlowResponse {
    let start = Instant::now();
    let opts = layout::Options { char_scale: scale, lane_names: lane_names.clone(), lane_frame: frame, ..Default::default() };
    let res = layout::compute(graph, &opts);
    let layout_ms = elapsed_ms(start);

    let mut layers = 0;
    let empty = Node::default();
    let nodes: Vec<FlowNode> = res
        .nodes
        .iter()
        .map(|ln| {
            let meta = graph.node(&ln.id).unwrap_or(&empty);
            layers = layers.max(ln.layer + 1);
            FlowNode {
                operation: if meta.kind == NodeKind::Recipe { layout::recipe_label(meta) } else { String::new() },
                id: ln.id.clone(),
                name: if meta.name.is_empty() { ln.id.clone() } else { meta.name.clone() },
                kind: meta.kind.as_str().to_string(),
                sub_type: meta.sub_type.clone(),
                foreign: meta.foreign_project.clone(),
                zone: meta.zone.clone(),
                state: state_name(meta.state),
                details: meta.details.clone().unwrap_or_default(),
                last_built: meta.last_built,
                x: ln.x,
                y: ln.y,
                w: ln.w,
                h: ln.h,
                layer: ln.layer,
            }
        })
        .collect();
    // The layout also returns a box for the objects DSS leaves in no zone, and
    // putting that one in the "N zones" the header shows would claim a zone
    // nobody made.
    let zone_count = res.zones.iter().filter(|z| !z.id.is_empty()).count();
    FlowResponse {
        project_key: graph.project_key.clone(),
        instance: instance.to_string(),
        stats: FlowStats {
            node_count: res.nodes.len(),
            edge_count: res.edges.len(),
            layer_count: layers,
            crossings: res.crossings,
            zone_count,
            fetch_ms,
            layout_ms,
            cached: false,
            fetched_at: now_rfc3339(),
        },
        nodes,
        edges: res.edges,
        width: res.width,
        height: res.height,
        zones: res.zones,
        zone_links: res.zone_links,
        lanes: res.lanes,
        proxies: res.proxies,
        zone_palette: dss::zones::zone_palette(),
    }
}

fn client_or_bad(s: &Server, name: &str) -> std::result::Result<Client, Response> {
    s.client(name).map_err(|e| bad(format!("{e:#}")))
}

pub(crate) async fn handle_flow(State(s): State<Server>, q: Params) -> Response {
    let project = param(&q, "project").trim().to_string();
    if project.is_empty() {
        return bad("missing project parameter");
    }
    let client = match client_or_bad(&s, param(&q, "instance")) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let scale = flow_scale(param(&q, "em"));
    match s.flow(&client, &project, scale, param(&q, "refresh") == "1").await {
        Ok(resp) => ok(&*resp),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// A project's flow, laid out for names of width `scale`: from the cache
    /// unless `refresh` says the project may have changed. What a fresh read
    /// brings along — the column index, the inspector's details, the history —
    /// is started here, so that every caller gets it.
    pub(crate) async fn flow(&self, client: &Client, project: &str, scale: f64, refresh: bool) -> Result<Arc<FlowResponse>> {
        let s = self;
        let instance = client.instance().name.clone();

        // The layout depends on the width of the names, so on the font the
        // window really has. The cache key does not: what costs is reading
        // the project, and that depends on no font. A window with other
        // metrics lays out again on the graph already in hand.
        let lane_names = s.lane_names(&instance, project);
        let lanes_sig = lanes_signature(&lane_names);
        let key = format!("{instance}/{project}");
        if !refresh && let Some((payload, graph, hit_scale, hit_lanes, fetched)) = s.cached(&key) {
            if hit_scale == scale && hit_lanes == lanes_sig {
                let mut resp = (*payload).clone();
                resp.stats.cached = true;
                return Ok(Arc::new(resp));
            }
            let mut resp = build_flow_response(&graph, &instance, 0, scale, &lane_names, vec![]);
            resp.stats.cached = true;
            let resp = Arc::new(resp);
            s.store_flow(&key, resp.clone(), fetched, graph, scale, lanes_sig);
            return Ok(resp);
        }

        // R, a finished build, a save: each is someone saying the project may
        // have changed, possibly in DSS's own interface where this client saw
        // no write. So the dataset listing is read again too rather than
        // shared.
        let start = Instant::now();
        let read = within(60, read_graph(client, &instance, project));
        let (graph, types) = if refresh { dss::fresh(read).await } else { read.await }?;
        let fetch_ms = elapsed_ms(start);
        let graph = Arc::new(graph);
        let resp = Arc::new(build_flow_response(&graph, &instance, fetch_ms, scale, &lane_names, vec![]));
        s.store_flow(&key, resp.clone(), Instant::now(), graph.clone(), scale, lanes_sig);
        // The listing the types came from carries every schema: the column
        // index is kept now, so the request for it right after is a cache hit
        // rather than a second reading of the same listing.
        if let Some(schemas) = types.and_then(|t| t.schemas) {
            s.store_columns(&key, project, &instance, schemas, fetch_ms);
        }
        // The inspector's reading starts now, while the flow is still being
        // drawn, so that it is done — or well on its way — by the first click.
        s.start_details(&key, client, project, graph.clone(), true);
        // And the history of every object, for the same first click on its
        // tab. Kept across fetches: it is checked against the newest commit,
        // not aged.
        s.fill_history(&key, client, project, graph);
        Ok(resp)
    }
}

/// The objects to lay out on their own. A POST rather than a query: a lineage
/// on a real project runs to hundreds of objects, and their names do not fit
/// in a URL.
#[derive(Deserialize, Default)]
#[serde(default)]
struct SubflowRequest {
    instance: String,
    project: String,
    only: Vec<String>,
    /// The page's measurement of the calibration string, so that an isolated
    /// subflow gets cards sized like the flow it was cut out of.
    em: String,
}

/// Part of a project's flow, laid out on its own.
///
/// The layout of a subset is a different picture, not a filter over the same
/// one, so it is computed on the spot and not kept — and the flow it was cut
/// out of stays cached exactly as it was, which is what makes going back
/// instant.
pub(crate) async fn handle_subflow(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: SubflowRequest = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let project = req.project.trim();
    if project.is_empty() || req.only.is_empty() {
        return bad(tr("project and only fields required", "champs project et only requis"));
    }
    let client = match client_or_bad(&s, &req.instance) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let keep: HashSet<String> = req.only.into_iter().collect();
    match s.subflow(&client, project, &keep, flow_scale(&req.em)).await {
        Ok(resp) => ok(&resp),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// The objects of `keep`, laid out as a flow of their own.
    pub(crate) async fn subflow(&self, client: &Client, project: &str, keep: &HashSet<String>, scale: f64) -> Result<FlowResponse> {
        let graph = within(60, self.graph_for(client, project)).await?;
        let names = self.lane_names(&client.instance().name, project);
        // The subset is laid out under the project's own lanes: what a path or
        // a zone is part of does not change because the rest was put away.
        // Read off the flow's cached layout when it is warm, and laid out
        // otherwise.
        let frame = match self.cached(&project_key(client, project)) {
            Some((payload, ..)) => payload.lanes.clone(),
            None => {
                let opts = layout::Options { char_scale: scale, lane_names: names.clone(), ..Default::default() };
                layout::compute(&graph, &opts).lanes
            }
        };
        Ok(build_flow_response(&graph.subset(keep), &client.instance().name, 0, scale, &names, frame))
    }
}

// ---- columns ----

/// A project's dataset schemas, which is what a column search runs against.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ColumnsResponse {
    pub project_key: String,
    pub instance: String,
    pub datasets: Vec<DatasetSchema>,
    /// What the UI reports back after a load; computed here so the frontend
    /// does not walk the whole index to say how big it is.
    pub dataset_count: usize,
    pub column_count: usize,
    #[serde(rename = "fetchMs")]
    pub fetch_ms: i64,
    pub cached: bool,
}

impl Server {
    /// Keeps a project's column index, however it was read.
    pub(crate) fn store_columns(&self, key: &str, project: &str, instance: &str, schemas: Vec<DatasetSchema>, fetch_ms: i64) -> Arc<ColumnsResponse> {
        let column_count = schemas.iter().map(|d| d.columns.len()).sum();
        let resp = Arc::new(ColumnsResponse {
            project_key: project.to_string(),
            instance: instance.to_string(),
            dataset_count: schemas.len(),
            datasets: schemas,
            column_count,
            fetch_ms,
            cached: false,
        });
        self.cache.write().unwrap().columns.insert(key.to_string(), CachedColumns { payload: resp.clone(), fetched: Instant::now() });
        resp
    }

    pub(crate) fn cached_columns(&self, key: &str) -> Option<Arc<ColumnsResponse>> {
        let c = self.cache.read().unwrap();
        c.columns.get(key).filter(|hit| hit.fetched.elapsed() <= CACHE_TTL).map(|hit| hit.payload.clone())
    }

    pub(crate) fn forget_columns(&self, key: &str) {
        self.cache.write().unwrap().columns.remove(key);
    }

    /// Drops everything remembered about a project's shape: a creation or a
    /// deletion changes both the graph and the column index, and neither can
    /// be patched from here.
    pub(crate) fn invalidate(&self, key: &str) {
        self.forget(key);
        self.forget_columns(key);
    }
}

/// The project's column index.
///
/// The flow reads the dataset listing that carries every schema, and keeps the
/// index as it goes, so this is usually a cache hit. It stays a separate
/// response because the index is as heavy as the flow and the flow is what has
/// to draw first; the page asks for it right after. Reading it here is for
/// what the flow did not cover: another project's dataset in the instance
/// view, a listing that failed, an index past its TTL.
pub(crate) async fn handle_columns(State(s): State<Server>, q: Params) -> Response {
    let project = param(&q, "project").trim();
    if project.is_empty() {
        return bad("missing project parameter");
    }
    let client = match client_or_bad(&s, param(&q, "instance")) {
        Ok(c) => c,
        Err(r) => return r,
    };
    match s.columns(&client, project, param(&q, "refresh") == "1").await {
        Ok(resp) => ok(&*resp),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// A project's column index: the one kept since the flow was read, or a
    /// fresh reading.
    pub(crate) async fn columns(&self, client: &Client, project: &str, refresh: bool) -> Result<Arc<ColumnsResponse>> {
        let key = project_key(client, project);
        if !refresh && let Some(hit) = self.cached_columns(&key) {
            let mut resp = (*hit).clone();
            resp.cached = true;
            return Ok(Arc::new(resp));
        }
        let start = Instant::now();
        // A reload asked for by name reads the project again, down to the
        // dataset listing the client would otherwise share.
        let read = within(60, client.schemas(project));
        let schemas = if refresh { dss::fresh(read).await } else { read.await }?;
        Ok(self.store_columns(&key, project, &client.instance().name, schemas, elapsed_ms(start)))
    }
}

// ---- building ----
//
// A build is started and then watched: the request returns a job id and
// nothing else, because a build of anything real outlasts an HTTP request. The
// frontend asks about the job afterwards, and the flow's cache is dropped when
// the job finishes, since the states it holds have just stopped being true.

/// One object, and how far upstream to go. What that resolves to is worked out
/// here rather than sent, so that the list of things a request can build is
/// the flow the server itself fetched.
#[derive(Deserialize, Default)]
#[serde(default)]
struct BuildRequest {
    instance: String,
    project: String,
    object: String,
    mode: String,
    /// How a build of several things at once is asked for — which is what
    /// relaunching one is, since a job started from a recipe already has as
    /// many targets as the recipe writes. One request and one job, rather than
    /// one job per object: a retry that came back as three separate builds
    /// would not be the same build.
    objects: Vec<String>,
}

/// The job that was started and what it was pointed at.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BuildResponse {
    pub job_id: String,
    pub mode: String,
    pub targets: Vec<String>,
    /// The outputs whose schema was brought up to date before the job started,
    /// and what could not be: the build went ahead either way, and a failure
    /// that follows has to be explainable.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schema_updated: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schema_notes: Vec<String>,
}

/// Where a build has got to, and what it is made of. A build with
/// dependencies runs one activity per recipe it has to go through, so
/// "running" said about the whole job answers nothing.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobResponse {
    pub job_id: String,
    pub state: String,
    pub done: bool,
    pub failed: bool,
    pub finished: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<Activity>,
    /// What the instance did not say about this build. Passed through and
    /// shown: an empty list of steps and a build that has not started look the
    /// same.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// Why a build may not be started, in one place, so that the button the
/// inspector shows and the refusal the handler enforces can never disagree.
///
/// Design nodes only. An automation node is where a bundle has been deployed
/// and where a scenario decides what runs and when; a person clicking a card in
/// a flow viewer is not that, and the mistake would be expensive rather than
/// merely wrong.
pub(crate) fn unbuildable(inst: &Instance) -> Option<String> {
    (!inst.writable()).then(|| {
        tr(
            format!("The instance {} is read-only (role {}): builds run there through scenarios.", inst.name, inst.role.as_str()),
            format!("L'instance {} est en lecture seule (rôle {}) : les builds s'y déclenchent par scénario.", inst.name, inst.role.as_str()),
        )
    })
}

/// What "build this" means for the object asked about.
///
/// A dataset is built. A recipe is not: what a recipe does is write its
/// outputs, so those are what get built — which is also what DSS does when you
/// ask it the same question in its own interface. An object that cannot be
/// built at all is refused by name, because "nothing happened" is the worst
/// possible answer to a button that was supposed to start work.
pub(crate) fn build_targets(g: &Graph, project: &str, r: &str) -> Result<Vec<BuildTarget>> {
    let node = g.node(r).ok_or_else(|| anyhow!("{}", tr(format!("object {r:?} missing from the flow"), format!("objet {r:?} absent du flow"))))?;
    let mut refs: Vec<&Node> = vec![node];
    if node.kind == NodeKind::Recipe {
        let successors = g.successors();
        refs = g.index(r).map(|i| successors[i].iter().map(|&j| &g.nodes[j]).collect()).unwrap_or_default();
        if refs.is_empty() {
            return Err(anyhow!("{}", tr(format!("script {} writes nothing in this flow", node.name), format!("le script {} n'écrit rien dans ce flow", node.name))));
        }
    }
    let mut targets = Vec::new();
    for n in refs {
        let Some(kind) = build_target_type(n.kind) else { continue };
        // A foreign object belongs to its own project, and a build has to be
        // asked for there. A local one is asked for by its bare name: some
        // instances key their own objects `PROJECT.name` in the flow graph,
        // and what DSS wants in a job request is the name inside the project
        // it is already being told about.
        let owner = if n.foreign_project.is_empty() { project } else { n.foreign_project.as_str() };
        let name = n.id.strip_prefix(&format!("{owner}.")).unwrap_or(&n.id);
        targets.push(BuildTarget { project_key: owner.to_string(), id: name.to_string(), r#type: kind.to_string(), partition: String::new() });
    }
    if targets.is_empty() {
        return Err(anyhow!("{}", tr(format!("{} is not an object DSS can build", node.name), format!("{} n'est pas un objet que DSS sait construire", node.name))));
    }
    Ok(targets)
}

/// The recipes whose output schema a build of `r` depends on: the recipe
/// itself, or the local recipes that write the dataset.
fn producers_of(g: &Graph, project: &str, r: &str) -> Vec<String> {
    let Some(node) = g.node(r) else { return vec![] };
    let nodes: Vec<&Node> = if node.kind == NodeKind::Recipe {
        vec![node]
    } else {
        let preds = g.predecessors();
        g.index(r).map(|i| preds[i].iter().map(|&j| &g.nodes[j]).collect()).unwrap_or_default()
    };
    nodes
        .into_iter()
        .filter(|n| n.kind == NodeKind::Recipe && n.foreign_project.is_empty())
        .map(|n| n.id.strip_prefix(&format!("{project}.")).unwrap_or(&n.id).to_string())
        .collect()
}

/// Does before a build what DSS's own interface asks about after a save: a
/// recipe that writes columns its output does not declare makes the build
/// fail, or succeed against a stale schema. It never drops a table — an update
/// that needs that is reported and left, since it would destroy data nobody
/// was asked about.
async fn refresh_output_schemas(client: &Client, project: &str, recipes: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut updated, mut notes) = (vec![], vec![]);
    for recipe in recipes {
        let updates = match client.output_schema_updates(project, recipe).await {
            Ok(u) => u,
            Err(e) => {
                notes.push(tr(format!("schema of {recipe} not checked: {e:#}"), format!("schéma de {recipe} non vérifié : {e:#}")));
                continue;
            }
        };
        for u in updates {
            match client.apply_output_schema(project, recipe, &u, false).await {
                Ok(()) => updated.push(u.object),
                Err(e) => notes.push(tr(format!("schema of {} not updated: {e:#}", u.object), format!("schéma de {} non mis à jour : {e:#}", u.object))),
            }
        }
    }
    (updated, notes)
}

/// Keeps the order it was given and drops repeats, so that asking for the same
/// object twice does not send DSS a job that builds it twice.
pub(crate) fn unique_non_empty(refs: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    refs.iter().map(|r| r.trim()).filter(|r| !r.is_empty() && seen.insert(r.to_string())).map(String::from).collect()
}

pub(crate) async fn handle_build(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: BuildRequest = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let project = req.project.trim().to_string();
    let object = req.object.trim();
    let mut refs = req.objects.clone();
    if !object.is_empty() {
        refs.insert(0, object.to_string());
    }
    let refs = unique_non_empty(&refs);
    if project.is_empty() || refs.is_empty() {
        return bad(tr("project and object fields required", "champs project et object requis"));
    }
    let mode = match BuildMode::parse(&req.mode) {
        Ok(m) => m,
        Err(e) => return bad(format!("{e:#}")),
    };
    let client = match client_or_bad(&s, &req.instance) {
        Ok(c) => c,
        Err(r) => return r,
    };
    match s.build(&client, &project, &refs, mode).await {
        Ok(resp) => ok(&resp),
        Err(e) if e.is::<Refusal>() || e.is::<Forbidden>() => {
            let status = if e.is::<Forbidden>() { StatusCode::FORBIDDEN } else { StatusCode::BAD_REQUEST };
            refuse(status, format!("{e:#}"))
        }
        Err(e) => fail(&e),
    }
}

impl Server {
    /// Starts a build of `refs` in `mode`, the output schemas brought up to
    /// date first. Refused, as a `Refusal` or a `Forbidden`, when the flow
    /// cannot build what was named or the instance is not one to build on.
    pub(crate) async fn build(&self, client: &Client, project: &str, refs: &[String], mode: BuildMode) -> Result<BuildResponse> {
        // Checked here and not only in the inspector: a request can arrive
        // without one, and this one spends money.
        if let Some(reason) = unbuildable(client.instance()) {
            return Err(Forbidden(reason).into());
        }
        let (job_id, targets, schema_updated, schema_notes) = within(60, async {
            let graph = self.graph_for(client, project).await?;
            let mut targets: Vec<BuildTarget> = vec![];
            let mut producers = vec![];
            let mut seen = HashSet::new();
            for r in refs {
                producers.extend(producers_of(&graph, project, r));
                let found = build_targets(&graph, project, r).map_err(Refusal)?;
                for t in found {
                    if seen.insert(format!("{}/{}", t.project_key, t.id)) {
                        targets.push(t);
                    }
                }
            }
            let (updated, notes) = refresh_output_schemas(client, project, &unique_non_empty(&producers)).await;
            if !updated.is_empty() {
                crate::journal!("ui: schema updated before build on {}/{project}: {}", client.instance().name, updated.join(", "));
            }
            let job_id = client.start_build(project, &targets, mode).await?;
            Ok((job_id, targets, updated, notes))
        })
        .await?;
        let names: Vec<String> = targets.into_iter().map(|t| t.id).collect();
        crate::journal!("ui: build {} sur {}/{project}: {} (job {job_id})", mode.as_str(), client.instance().name, names.join(", "));
        Ok(BuildResponse { job_id, mode: mode.as_str().to_string(), targets: names, schema_updated, schema_notes })
    }
}

/// An instance that is not one to build on, said as it is.
#[derive(Debug)]
pub(crate) struct Forbidden(pub String);

impl std::fmt::Display for Forbidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Forbidden {}

/// A request that names something the flow cannot build: the caller's
/// mistake, answered 400 rather than as DSS failing.
#[derive(Debug)]
pub(crate) struct Refusal(pub anyhow::Error);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for Refusal {}

pub(crate) async fn handle_job(State(s): State<Server>, q: Params) -> Response {
    let project = param(&q, "project").trim();
    let job_id = param(&q, "job").trim();
    if project.is_empty() || job_id.is_empty() {
        return bad(tr("project and job parameters required", "paramètres project et job requis"));
    }
    let client = match client_or_bad(&s, param(&q, "instance")) {
        Ok(c) => c,
        Err(r) => return r,
    };
    match s.job(&client, project, job_id).await {
        Ok(resp) => ok(&resp),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// Where a build stands, its steps named as the flow on screen names them.
    pub(crate) async fn job(&self, client: &Client, project: &str, job_id: &str) -> Result<JobResponse> {
        let mut job = within(30, client.job(project, job_id)).await?;
        let key = project_key(client, project);
        // Each step put on the flow this window is showing.
        //
        // Read past the cache's age on purpose: what is asked of it here is
        // what objects are *called*, and names do not go stale in a minute
        // the way build states do. With the TTL enforced, a build longer than
        // sixty seconds stopped being placed on the flow halfway through.
        if let Some(g) = self.graph_for_names(&key) {
            let placed = align_targets(&g, project, &mut job.activities);
            if placed == 0 && !job.activities.is_empty() && job.note.is_empty() {
                let n = job.activities.len();
                job.note = tr(
                    format!("None of the {n} steps of this build carries the name of an object of this flow: it cannot be laid on it."),
                    format!("Aucune des {n} étapes de ce build ne porte le nom d'un objet de ce flow : il ne peut pas être posé dessus."),
                );
            }
        }
        if job.done {
            // Whatever the flow's cache says about what is up to date, it was
            // true before this job ran.
            self.forget(&key);
        }
        // Read once, on the poll that finds the job failed — the window stops
        // asking after that — and after the steps were put on the flow, so
        // the failed step is named the way the flow names it.
        let failure = within(30, async { Ok(client.explain_failure(project, &job).await) }).await.ok().flatten();
        Ok(JobResponse {
            job_id: job.id,
            state: job.state,
            done: job.done,
            failed: job.failed,
            finished: job.finished,
            total: job.total,
            activities: job.activities,
            note: job.note,
            failure,
        })
    }
}

/// Renames what each step of a build says it writes to the name that object
/// has in the flow on screen.
///
/// The two do not have to agree, and on a real instance they do not: the job
/// payload says SPIDER.int_r_core_t_personnes while the flow keys the same
/// dataset bare, or the other way round. Every step then lands on no card.
/// Matched against the flow itself rather than by a rule about prefixes: the
/// flow is the only thing that can say what an object is called here. A step
/// that matches nothing is left exactly as DSS spelled it — it may well be an
/// object this flow does not contain.
pub(crate) fn align_targets(g: &Graph, project: &str, acts: &mut [Activity]) -> usize {
    let mut placed = 0;
    for a in acts.iter_mut().filter(|a| !a.target.is_empty()) {
        let bare = a.target.strip_prefix(&format!("{project}.")).unwrap_or(&a.target).to_string();
        let candidates = [a.target.clone(), bare, format!("{project}.{}", a.target)];
        if let Some(c) = candidates.into_iter().find(|c| g.node(c).is_some()) {
            a.target = c;
            placed += 1;
        }
    }
    placed
}
