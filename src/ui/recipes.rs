//! A recipe's code, its labels, its inputs, and the output-schema question a
//! save raises.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::changes::STALE_COUNT;
use super::flow::unbuildable;
use super::variables::substitutes;
use super::history::{Answer, answer, failed};
use super::{ErrorResponse, Params, Server, bad, body, fail, json, not_allowed, now_rfc3339, ok, param, project_key, read_only, refuse, within};
use crate::config::Instance;
use crate::dss::completion::{InputSchema, input_schemas};
use crate::dss::data::recipe_inputs;
use crate::dss::projects::{RecipeAndPayload, is_code_recipe};
use crate::dss::schema::{SchemaUpdate, edit_recipe_inputs};
use crate::dss::timeline::{TimelineWindow, read_timeline};
use crate::dss::variables::{VarRef, VarRow, resolved_rows};
use crate::dss::{Client, Obj, str_of};
use crate::model::Graph;

/// One recipe's code and what may be done with it.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecipeResponse {
    project: String,
    pub name: String,
    pub r#type: String,
    pub payload: String,
    /// The only field the editor needs to decide what to show; `reason`
    /// explains it. A recipe is editable when its payload is code and the
    /// instance it lives on is a design node.
    pub editable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Apart from `editable`: a visual recipe has no code to edit here but a
    /// name, a description and tags like any other, and only a read-only
    /// instance keeps them.
    pub settings_editable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub short_desc: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub saved_at: String,
    /// What DSS would change about the recipe's outputs now that its code has
    /// changed — the question its own interface asks after every save. Empty
    /// when nothing has to change, which is the ordinary case.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    schema: Vec<SchemaUpdate>,
    /// The `${…}` the code uses, each with what DSS will put in its place and
    /// where that comes from. Worked out on the text DSS holds, so they follow
    /// the saves rather than the keystrokes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    variables: Vec<VarRef>,
    /// What the editor completes: each input's table and columns.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<InputSchema>,
    /// The variables a `${` can be completed with: every one the project and
    /// the instance define, each with the value that wins.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub known: Vec<VarRow>,
}

/// The body of a save.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RecipeUpdate {
    instance: String,
    project: String,
    name: String,
    payload: String,
    /// The code the editor was working from: what the last read or save left
    /// in DSS. A save that finds something else there is on top of someone
    /// else's work, and says so instead of writing. Absent for a caller that
    /// does not track one — the check is then not made. Asking again with the
    /// code the refusal carried is how a save goes over it.
    base: Option<String>,
}

/// Why a recipe may not be edited, in one place, so the refusal the editor
/// shows and the refusal the save enforces can never disagree.
pub(crate) fn uneditable(inst: &Instance, recipe_type: &str) -> Option<String> {
    if let Some(reason) = read_only(inst) {
        return Some(reason);
    }
    (!is_code_recipe(recipe_type))
        .then(|| tr(format!("A {recipe_type} script has no code: its payload is a JSON setting, to change in DSS."), format!("Un script {recipe_type} n'a pas de code : son payload est un réglage JSON, à modifier dans DSS.")))
}

impl Server {
    /// The definitions of a recipe's inputs, from the project's listing, with
    /// another project's dataset read on its own.
    pub(crate) async fn definitions_of(&self, client: &Client, project: &str, refs: &[String]) -> anyhow::Result<HashMap<String, Obj>> {
        let listing = client.list_datasets(project).await?;
        let by_name: HashMap<&str, &Obj> = listing.iter().map(|d| (str_of(d, "name"), d)).filter(|(n, _)| !n.is_empty()).collect();
        let mut out = HashMap::new();
        for r in refs {
            if let Some(def) = by_name.get(r.as_str()) {
                out.insert(r.clone(), (*def).clone());
                continue;
            }
            if let Some((owner, name)) = r.split_once('.').filter(|(o, _)| !o.is_empty())
                && let Ok(def) = client.dataset(owner, name).await
            {
                out.insert(r.clone(), def);
            }
        }
        Ok(out)
    }
}

pub(crate) async fn handle_recipe(State(s): State<Server>, method: Method, q: Params, raw: Bytes) -> Response {
    match method {
        Method::GET => read_recipe(s, q).await,
        Method::PUT => write_recipe(s, raw).await,
        _ => not_allowed("GET, PUT"),
    }
}

async fn read_recipe(s: Server, q: Params) -> Response {
    let project = param(&q, "project").trim();
    let name = param(&q, "name").trim();
    if project.is_empty() || name.is_empty() {
        return bad(tr("project and name parameters required", "paramètres project et name requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.recipe(&client, project, name).await {
        Ok(resp) => ok(&resp),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// A recipe as the editor opens it: its code, whether it may be edited,
    /// its labels, and what to complete with.
    pub(crate) async fn recipe(&self, client: &Client, project: &str, name: &str) -> anyhow::Result<RecipeResponse> {
        let s = self;
        within(30, async {
            let recipe = client.recipe(project, name).await?;
            let t = recipe.r#type().to_string();
            let reason = uneditable(client.instance(), &t);
            let (short_desc, tags) = recipe.labels();
            let mut resp = RecipeResponse {
                project: project.into(),
                name: name.into(),
                editable: reason.is_none(),
                reason: reason.unwrap_or_default(),
                settings_editable: client.instance().writable(),
                short_desc,
                tags,
                variables: s.recipe_variables(client, project, &t, &recipe.payload).await,
                payload: recipe.payload.clone(),
                r#type: t.clone(),
                ..Default::default()
            };
            // What to complete. Read with the editor rather than per
            // keystroke, and a failure here costs the completion, never the
            // recipe.
            let inputs = recipe_inputs(&recipe.recipe);
            if !inputs.is_empty()
                && let Ok(defs) = s.definitions_of(client, project, &inputs).await
            {
                let src = s.variable_sources(client, project, false).await.map(|e| e.src).unwrap_or_default();
                resp.inputs = input_schemas(&inputs, &defs, &src);
            }
            if substitutes(&t)
                && let Ok(e) = s.variable_sources(client, project, false).await
            {
                resp.known = resolved_rows(&e.src);
            }
            Ok(resp)
        })
        .await
    }
}

/// Saves a recipe's code.
///
/// The write is built on a fresh read rather than on whatever the editor was
/// opened with: DSS requires an object obtained from a matching read, and the
/// round trip is what keeps a save from reverting a change someone else made
/// to a different part of the same recipe in the meantime.
async fn write_recipe(s: Server, raw: Bytes) -> Response {
    let req: RecipeUpdate = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let (project, name) = (req.project.trim(), req.name.trim());
    if project.is_empty() || name.is_empty() {
        return bad(tr("project and name fields required", "champs project et name requis"));
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.save_code(&client, project, name, &req.payload, req.base.as_deref()).await {
        Ok(Saved::Done(resp)) => ok(&resp),
        Ok(Saved::Refused(reason)) => refuse(StatusCode::FORBIDDEN, reason),
        Ok(Saved::Conflict(c)) => json(StatusCode::CONFLICT, &c),
        Err(e) => fail(&e),
    }
}

/// How a save of a recipe's code ended.
pub(crate) enum Saved {
    Done(RecipeResponse),
    /// The recipe may not be edited here, and why.
    Refused(String),
    /// Someone saved other code since `base` was read.
    Conflict(RecipeConflict),
}

impl Server {
    /// Saves a recipe's description and tags on its definition as DSS
    /// returns it; nothing is written when they are what DSS holds.
    pub(crate) async fn recipe_settings(&self, client: &Client, project: &str, name: &str, short_desc: &str, tags: &[String]) -> anyhow::Result<RecipeResponse> {
        let mut current: RecipeAndPayload = client.recipe(project, name).await?;
        let tags: Vec<String> = tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).map(String::from).collect();
        let mut saved_at = String::new();
        if current.set_labels(short_desc.trim(), &tags) {
            client.save_recipe(project, name, &current).await?;
            saved_at = now_rfc3339();
        }
        let (short_desc, tags) = current.labels();
        Ok(RecipeResponse {
            project: project.into(),
            name: name.into(),
            r#type: current.r#type().into(),
            saved_at,
            settings_editable: true,
            short_desc,
            tags,
            ..Default::default()
        })
    }

    /// Saves `payload` as a recipe's code, unless DSS holds other code than
    /// `base`, the code the editor started from.
    pub(crate) async fn save_code(&self, client: &Client, project: &str, name: &str, payload: &str, base: Option<&str>) -> anyhow::Result<Saved> {
        let s = self;
        within(30, async {
            let mut current = client.recipe(project, name).await?;
            let t = current.r#type().to_string();
            // Checked here and not only in the editor: a request can arrive
            // without one.
            if let Some(reason) = uneditable(client.instance(), &t) {
                return Ok(Saved::Refused(reason));
            }
            if current.payload == payload {
                // Nothing changed. Saying so beats writing a new version of
                // the recipe into the project's history for a keystroke that
                // was undone.
                return Ok(Saved::Done(RecipeResponse {
                    project: project.into(),
                    name: name.into(),
                    variables: s.recipe_variables(client, project, &t, &current.payload).await,
                    r#type: t,
                    payload: current.payload,
                    editable: true,
                    ..Default::default()
                }));
            }
            if let Some(base) = base
                && current.payload != base
            {
                return Ok(Saved::Conflict(recipe_conflict(client, project, name, &current.payload).await));
            }
            current.payload = payload.to_string();
            client.save_recipe(project, name, &current).await?;

            // The code index is exactly what did change. Updated in place
            // rather than dropped: a search run right after a save should
            // find the query as the recipe now reads, and rebuilding the
            // whole instance's index for one recipe would cost a thousand
            // requests for one.
            if let Some(ix) = s.search.known(&client.instance().name) {
                ix.replace(&format!("{project}.{name}"), payload);
            }
            // The flow's shape does not change when a recipe's code does, so
            // the layout cache is left alone deliberately: dropping it would
            // make every save cost a full reload of the graph.
            let mut resp = RecipeResponse {
                project: project.into(),
                name: name.into(),
                variables: s.recipe_variables(client, project, &t, payload).await,
                r#type: t,
                payload: payload.to_string(),
                editable: true,
                saved_at: now_rfc3339(),
                ..Default::default()
            };
            // And then the question DSS asks itself after a save: does what
            // this recipe now writes still fit what its outputs declare? An
            // instance that will not answer leaves the save exactly as
            // successful as it was.
            match client.output_schema_updates(project, name).await {
                Ok(updates) => resp.schema = updates,
                Err(e) => crate::journal!("ui: output schema of {project}/{name} unreadable: {e:#}"),
            }
            Ok(Saved::Done(resp))
        })
        .await
    }
}

// ---- a save over someone else's ----
//
// The editor reads a recipe once and keeps it open for as long as the work
// takes. A colleague who saves the same recipe meanwhile has put code in DSS
// that the editor has never seen, and the round trip of a save does not help:
// it keeps their *settings*, but the code field is the whole of what the
// editor sends, so theirs would be gone. The editor therefore says what it
// read, and a save that finds the code in DSS different from that is refused,
// with the code it found. Asking again on top of that code is the deliberate
// overwrite.

/// The answer to a save that found the code changed.
#[derive(Serialize)]
pub(crate) struct RecipeConflict {
    pub error: String,
    conflict: bool,
    /// The code DSS holds now.
    pub payload: String,
    /// The last action on the recipe in the project's feed, when it could be
    /// read. They say who touched it last, not that this action is the change:
    /// the feed names an object, not a field.
    #[serde(skip_serializing_if = "String::is_empty")]
    by: String,
    #[serde(skip_serializing_if = "is_zero")]
    at: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

async fn recipe_conflict(client: &Client, project: &str, name: &str, code: &str) -> RecipeConflict {
    let (by, at) = last_hand(client, project, name).await;
    let mut error = tr(format!("The code of {name} changed in DSS since you opened it"), format!("Le code de {name} a changé dans DSS depuis que vous l'avez ouvert"));
    if !by.is_empty()
        && let Some(t) = chrono::DateTime::from_timestamp_millis(at)
    {
        let at = t.with_timezone(&chrono::Local).format("%H:%M");
        error.push_str(&tr(format!(" — last action by {by} at {at}"), format!(" — dernière action de {by} à {at}")));
    }
    error.push('.');
    RecipeConflict { error, conflict: true, payload: code.into(), by, at }
}

/// Who last acted on a recipe, from the project's feed. An unreadable feed or
/// a recipe the last hundred actions do not mention gives nothing, and the
/// refusal is then worded without a name.
async fn last_hand(client: &Client, project: &str, name: &str) -> (String, i64) {
    let Ok(raw) = client.timeline(project, STALE_COUNT).await else { return (String::new(), 0) };
    let changes = read_timeline(&raw, &TimelineWindow::default(), STALE_COUNT);
    for o in &changes.objects {
        if o.r#type != "RECIPE" || o.id != name || o.users.is_empty() {
            continue;
        }
        let who = &o.users[0];
        let who = changes.people.get(who).filter(|f| !f.is_empty()).unwrap_or(who);
        return (who.clone(), o.last);
    }
    (String::new(), 0)
}

// ---- labels ----

/// The body of a save of a recipe's description and tags.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RecipeSettings {
    instance: String,
    project: String,
    name: String,
    short_desc: String,
    tags: Vec<String>,
}

/// Saves a recipe's description and tags on a fresh read, with the code DSS
/// holds and not the editor's: the buffer is saved by its own gesture, and a
/// settings save that carried it would commit keystrokes nobody asked to send.
pub(crate) async fn handle_recipe_settings(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: RecipeSettings = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let (project, name) = (req.project.trim(), req.name.trim());
    if project.is_empty() || name.is_empty() {
        return bad(tr("project and name fields required", "champs project et name requis"));
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    if let Some(reason) = read_only(client.instance()) {
        return refuse(StatusCode::FORBIDDEN, reason);
    }
    match within(30, s.recipe_settings(&client, project, name, &req.short_desc, &req.tags)).await {
        Ok(resp) => ok(&resp),
        Err(e) => fail(&e),
    }
}

// ---- the output schema ----

/// The answer to the schema question: which outputs to update, and whether a
/// table that cannot be altered in place may be dropped.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SchemaRequest {
    instance: String,
    project: String,
    name: String,
    objects: Vec<String>,
    drop_and_recreate: bool,
}

/// What was done, object by object.
#[derive(Serialize)]
struct SchemaResponse {
    updated: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending: Vec<SchemaUpdate>,
}

/// The yes and the no of the question a save raises.
///
/// GET re-asks it — the editor needs that after reopening a recipe someone
/// left with the question unanswered. POST applies it, to the outputs that
/// were named and to no others: an update drops and recreates a managed table
/// when the connection cannot alter it in place, and that is not something to
/// do to an object nobody pointed at.
pub(crate) async fn handle_recipe_schema(State(s): State<Server>, method: Method, q: Params, raw: Bytes) -> Response {
    match method {
        Method::GET => {
            let (project, name) = (param(&q, "project").trim(), param(&q, "name").trim());
            let client = match s.client(param(&q, "instance")) {
                Ok(c) => c,
                Err(e) => return bad(format!("{e:#}")),
            };
            if project.is_empty() || name.is_empty() {
                return bad(tr("project and name parameters required", "paramètres project et name requis"));
            }
            match within(30, client.output_schema_updates(project, name)).await {
                Ok(pending) => ok(&SchemaResponse { updated: vec![], pending }),
                Err(e) => fail(&e),
            }
        }
        Method::POST => {
            let req: SchemaRequest = match body(&raw) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let (project, name) = (req.project.trim(), req.name.trim());
            if project.is_empty() || name.is_empty() {
                return bad(tr("project and name fields required", "champs project et name requis"));
            }
            let client = match s.client(&req.instance) {
                Ok(c) => c,
                Err(e) => return bad(format!("{e:#}")),
            };
            // A schema update writes to the project, so it is refused on a
            // read-only instance for the same reason a save is.
            if let Some(reason) = unbuildable(client.instance()) {
                return refuse(StatusCode::FORBIDDEN, reason);
            }
            let applied = within(60, async {
                // Re-asked rather than taken from the request: the schema DSS
                // wants is its answer, not the browser's, and the recipe may
                // have been saved again since the question was put on screen.
                let updates = client.output_schema_updates(project, name).await?;
                let wanted: HashSet<&str> = req.objects.iter().map(String::as_str).collect();
                let mut resp = SchemaResponse { updated: vec![], pending: vec![] };
                for u in updates {
                    if !wanted.is_empty() && !wanted.contains(u.object.as_str()) {
                        resp.pending.push(u);
                        continue;
                    }
                    client.apply_output_schema(project, name, &u, req.drop_and_recreate).await?;
                    resp.updated.push(u.object);
                }
                if !resp.updated.is_empty() {
                    crate::journal!("ui: schema updated on {}/{project}: {}", client.instance().name, resp.updated.join(", "));
                }
                Ok(resp)
            })
            .await;
            match applied {
                Ok(resp) => ok(&resp),
                Err(e) => fail(&e),
            }
        }
        _ => not_allowed("GET, POST"),
    }
}

// ---- inputs ----

/// Changes what a recipe reads.
#[derive(Deserialize, Default)]
#[serde(default)]
struct InputsRequest {
    instance: String,
    project: String,
    name: String,
    add: Vec<String>,
    remove: Vec<String>,
}

/// The recipe's inputs once written, and what the change leaves to do by hand.
#[derive(Serialize)]
pub(crate) struct InputsResponse {
    pub inputs: Vec<String>,
    /// What the write did not do: the code of a code recipe is not rewritten,
    /// and a dataset added is not read until the code reads it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

pub(crate) async fn handle_recipe_inputs(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: InputsRequest = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let (project, name) = (req.project.trim(), req.name.trim());
    if project.is_empty() || name.is_empty() || req.add.len() + req.remove.len() == 0 {
        return bad(tr("project, name and add or remove fields required", "champs project, name et add ou remove requis"));
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.change_inputs(&client, project, name, &req.add, &req.remove).await)
}

impl Server {
    /// Adds and removes a recipe's inputs. The write is the recipe as just
    /// read, with only its inputs block changed.
    pub(crate) async fn change_inputs(&self, client: &Client, project: &str, name: &str, add: &[String], remove: &[String]) -> Answer<InputsResponse> {
        let refused = |status, error| Err((status, ErrorResponse { error, hint: String::new() }));
        if let Some(reason) = read_only(client.instance()) {
            return refused(StatusCode::FORBIDDEN, reason);
        }
        let work = async {
            // An input read downstream of the recipe would make the flow a
            // loop. Checked on the graph, which this window has almost
            // always just loaded.
            if let Ok(graph) = self.graph_for(client, project).await
                && let Some(lp) = downstream_of(&graph, name, add)
            {
                return Ok(refused(StatusCode::UNPROCESSABLE_ENTITY, tr(format!("{lp} is downstream of {name}: reading it would make a loop in the flow."), format!("{lp} est en aval de {name} : le lire ferait une boucle dans le flow."))));
            }
            let mut current = client.recipe(project, name).await?;
            let changed = match edit_recipe_inputs(&mut current.recipe, add, remove) {
                Ok(c) => c,
                Err(e) => return Ok(refused(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}"))),
            };
            let mut resp = InputsResponse { inputs: recipe_inputs(&current.recipe), notes: vec![] };
            if !changed {
                return Ok(Ok(resp));
            }
            client.save_recipe(project, name, &current).await?;
            // The flow's shape changed: an edge more or less.
            self.forget(&project_key(client, project));
            resp.notes = code_notes(&current, add, remove);
            Ok(Ok(resp))
        };
        within(30, work).await.unwrap_or_else(|e| Err(failed(e)))
    }
}

/// The first of `refs` that the recipe reaches, `None` when none.
fn downstream_of(g: &Graph, recipe: &str, refs: &[String]) -> Option<String> {
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &g.edges {
        next.entry(e.from.as_str()).or_default().push(e.to.as_str());
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack = vec![recipe];
    while let Some(n) = stack.pop() {
        for &m in next.get(n).into_iter().flatten() {
            if seen.insert(m) {
                stack.push(m);
            }
        }
    }
    refs.iter().find(|r| seen.contains(r.as_str())).cloned()
}

/// What an input change leaves in the code. Only for a code recipe, and only
/// as a reading of the text: the dataset's name appearing in the code or not,
/// which is what a person would search for — never a claim about what the
/// code does with it.
fn code_notes(rp: &RecipeAndPayload, add: &[String], remove: &[String]) -> Vec<String> {
    if !is_code_recipe(rp.r#type()) {
        return vec![];
    }
    let code = rp.payload.to_lowercase();
    let bare = |r: &str| r.rsplit('.').next().unwrap_or(r).to_lowercase();
    let mut notes = vec![];
    for a in add {
        if !code.contains(&bare(a)) {
            notes.push(tr(format!("{a} is an input, but its name does not appear in the code: it is still to be read there."), format!("{a} est une entrée, mais son nom n'apparaît pas dans le code : il reste à l'y lire.")));
        }
    }
    for r in remove {
        if code.contains(&bare(r)) {
            notes.push(tr(format!("{r} is no longer an input, but its name still appears in the code."), format!("{r} n'est plus une entrée, mais son nom apparaît toujours dans le code.")));
        }
    }
    notes
}

#[cfg(test)]
mod tests;
