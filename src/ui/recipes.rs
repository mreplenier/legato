//! A recipe's code, its labels, its inputs, and the output-schema question a
//! save raises.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use reqwest::StatusCode;
use serde::Serialize;

use super::changes::STALE_COUNT;
use super::variables::substitutes;
use super::history::{Answer, failed};
use super::{ErrorResponse, Server, now_rfc3339, project_key, read_only, within};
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
        if let Some(reason) = super::read_only(client.instance()) {
            return Err(super::flow::Forbidden(reason).into());
        }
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

// ---- the output schema ----

// ---- inputs ----

/// The recipe's inputs once written, and what the change leaves to do by hand.
#[derive(Serialize)]
pub(crate) struct InputsResponse {
    pub inputs: Vec<String>,
    /// What the write did not do: the code of a code recipe is not rewritten,
    /// and a dataset added is not read until the code reads it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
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
