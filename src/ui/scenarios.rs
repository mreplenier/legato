//! The scenario endpoints.
//!
//! Two shapes, because two questions are asked. The listing reads every
//! scenario of a project and returns what each of them builds, which is what
//! the flow is painted from — and the reading is parallel because it is one
//! request per scenario and the answer is useless in pieces. Opening one
//! returns its settings verbatim alongside that reading: the interpretation is
//! for the eye, the settings are what gets written back.
//!
//! Writing is a re-read, a named change, and a save. The frontend never sends
//! a settings blob it has been holding: the one place it does is the raw
//! editor, where the blob *is* the user's edit.

use crate::i18n::tr;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::flow::flow_scale;
use super::history::{Answer, answer, failed};
use super::{ErrorResponse, Params, Server, bad, fail, not_allowed, ok, param, within};
use crate::config::Instance;
use crate::dss::Client;
use crate::dss::codesearch::Unread;
use crate::dss::scenariomap::{ScenarioMap, map_scenarios};
use crate::dss::scenarios::{
    Coverage, SCRIPT_IN_SETTINGS, ScenarioRun, ScenarioView, coverage_of, read_scenario, read_step_code, set_settings_script,
};
use crate::dss::{Obj, str_of};
use crate::layout;

/// Every scenario of a project, read.
#[derive(Serialize)]
pub(crate) struct ScenarioListResponse {
    pub project: String,
    pub instance: String,
    pub scenarios: Vec<ScenarioView>,
    /// The scenarios whose settings could not be read. They are the reason a
    /// coverage map is not a proof: an object nothing appears to build may be
    /// built by one of these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<Unread>,
    /// What the scenarios build crossed with what the flow says is built at
    /// all. Computed here because it needs the graph, which the browser has
    /// only as coordinates.
    pub coverage: Coverage,
    /// What sets off what between the scenarios, laid out here like the flow
    /// is: the panel draws coordinates.
    pub map: ScenarioMap,
}

pub(crate) async fn handle_scenarios(State(s): State<Server>, q: Params) -> Response {
    let project = param(&q, "project").trim();
    if project.is_empty() {
        return bad(tr("project parameter required", "paramètre project requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.scenarios(&client, project, flow_scale(param(&q, "em"))).await {
        Ok(resp) => ok(&resp),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// Every scenario of `project`, what each builds, and what sets off what,
    /// the map's names measured at `char_scale`.
    pub(crate) async fn scenarios(&self, client: &Client, project: &str, char_scale: f64) -> anyhow::Result<ScenarioListResponse> {
        within(60, async {
            let list = client.list_scenarios(project).await?;
            // One request per scenario, run together: they are independent
            // reads and the client's own concurrency limit is what keeps them
            // from becoming a burst. A scenario that cannot be read costs that
            // scenario, and is named.
            let defs = futures::future::join_all(list.iter().map(|sc| client.scenario_def(project, &sc.id))).await;
            let (mut scenarios, mut lost) = (vec![], vec![]);
            for (sc, def) in list.iter().zip(defs) {
                match def {
                    Ok(def) => scenarios.push(read_scenario(Some(&def.settings))),
                    Err(e) => lost.push(Unread { r#ref: sc.id.clone(), reason: tr(format!("unreadable definition: {e:#}"), format!("définition illisible : {e:#}")) }),
                }
            }
            // The graph, for the half of the coverage the scenarios cannot
            // supply: what is built at all. Its absence costs the orphans,
            // not the listing.
            let graph = match self.graph_for(client, project).await {
                Ok(g) => Some(g),
                Err(e) => {
                    crate::journal!("ui: flow of {project} unavailable, coverage without orphans: {e:#}");
                    None
                }
            };
            let coverage = coverage_of(graph.as_deref(), &scenarios);
            let map = map_scenarios(&scenarios, &layout::Options { char_scale, ..Default::default() });
            Ok(ScenarioListResponse { project: project.into(), instance: client.instance().name.clone(), scenarios, lost, coverage, map })
        })
        .await
    }

    /// One scenario as the inspector shows it: its reading, its settings,
    /// its script, and its last ten runs.
    pub(crate) async fn scenario(&self, client: &Client, project: &str, id: &str) -> anyhow::Result<ScenarioResponse> {
        // The history is read alongside the definition rather than after it:
        // it does not depend on it, and the panel waited for both.
        let (def, runs) = tokio::join!(within(30, client.scenario_def(project, id)), within(30, client.scenario_runs(project, id, 10)));
        let def = def?;
        let reason = uneditable(client.instance());
        let mut resp = ScenarioResponse {
            project: project.into(),
            id: id.into(),
            view: Some(read_scenario(Some(&def.settings))),
            settings: Some(def.settings),
            payload: def.payload,
            payload_read: def.payload_read,
            payload_note: def.payload_note,
            editable: reason.is_none(),
            reason: reason.unwrap_or_default().into(),
            ..Default::default()
        };
        // The history is decoration over a definition that is already
        // complete: failing to read it costs the runs, not the scenario.
        match runs {
            Ok(runs) => resp.runs = runs,
            Err(e) => resp.runs_note = tr(format!("unreadable history: {e:#}"), format!("historique illisible : {e:#}")),
        }
        Ok(resp)
    }

    /// Starts a run of the scenario.
    pub(crate) async fn run_scenario(&self, client: &Client, project: &str, id: &str) -> Answer<ScenarioRunResponse> {
        // Running a scenario makes an instance do work nobody asked it for at
        // that moment, so the same rule as a build: an automation node is
        // where deployed things run on their own schedule.
        if !client.instance().writable() {
            return Err((StatusCode::FORBIDDEN, ErrorResponse { error: tr("This instance is read-only: its scenarios trigger on their own there.", "Cette instance est en lecture seule : ses scénarios s'y déclenchent seuls.").into(), hint: String::new() }));
        }
        let run_id = within(30, client.run_scenario(project, id)).await.map_err(failed)?;
        let note = if run_id.is_empty() {
            tr("Scenario started, but the instance did not name the run: its progress reads in the history.", "Scénario lancé, mais l'instance n'a pas nommé l'exécution : son avancement se lit dans l'historique.").into()
        } else {
            String::new()
        };
        crate::journal!("ui: scenario {project}/{id} started on {} (run {run_id:?})", client.instance().name);
        Ok(ScenarioRunResponse { project: project.into(), id: id.into(), run_id, note })
    }
}

/// One scenario open: what it does, and what it is.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScenarioResponse {
    pub project: String,
    pub id: String,
    pub view: Option<ScenarioView>,
    /// The definition exactly as DSS returned it: what the raw editor shows
    /// and what a save is built from, sent whole for the same reason it is
    /// stored whole.
    pub settings: Option<Obj>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payload: String,
    pub payload_read: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub payload_note: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<ScenarioRun>,
    /// Why there is no history, rather than an empty list to be read as "it
    /// has never run".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub runs_note: String,
    pub editable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// The same question a recipe's editability answers, in the same terms: an
/// automation node holds what was deployed, and editing it there is how the
/// next deployment silently loses the change.
fn uneditable(inst: &Instance) -> Option<&'static str> {
    (!inst.writable()).then(|| tr("This instance is read-only: a scenario is changed there by deployment, not by hand.", "Cette instance est en lecture seule : un scénario s'y modifie par déploiement, pas à la main."))
}

pub(crate) async fn handle_scenario(State(s): State<Server>, method: Method, q: Params, raw: Bytes) -> Response {
    match method {
        Method::GET => read_one(s, q).await,
        Method::PUT => write_one(s, raw).await,
        _ => not_allowed("GET, PUT"),
    }
}

async fn read_one(s: Server, q: Params) -> Response {
    let project = param(&q, "project").trim();
    let id = param(&q, "id").trim();
    if project.is_empty() || id.is_empty() {
        return bad(tr("project and id parameters required", "paramètres project et id requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.scenario(&client, project, id).await {
        Ok(resp) => ok(&resp),
        Err(e) => fail(&e),
    }
}

/// One named change to one scenario.
///
/// Exactly one of the changes is acted on, and the server re-reads the
/// scenario before applying it. That is the round trip: what is written is
/// what a read returned with only the named field replaced, and never a body
/// the frontend has been holding — except for `settings`, where the body *is*
/// the user's edit of exactly such a read.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ScenarioUpdate {
    instance: String,
    pub project: String,
    pub id: String,
    active: Option<bool>,
    step: Option<StepToggle>,
    trigger: Option<TriggerTime>,
    settings: Option<Obj>,
    pub payload: Option<String>,
    // The edits that spare the raw JSON. Each is one named change to one step,
    // applied to the definition the server has just re-read.
    mode: Option<StepMode>,
    objects: Option<StepObjects>,
    r#move: Option<StepMove>,
    remove: Option<StepRef>,
    copy: Option<StepRef>,
    raw: Option<StepRaw>,
    pub code: Option<StepCodeEdit>,
    /// The script the editor started from, when it sends one. Same guard as
    /// the code step's `was`, for the script of a script-bodied scenario.
    pub payload_was: Option<String>,
}

impl ScenarioUpdate {
    /// The update names a change to the settings, as opposed to carrying only
    /// a script.
    fn names_a_change(&self) -> bool {
        self.active.is_some()
            || self.step.is_some()
            || self.trigger.is_some()
            || self.mode.is_some()
            || self.objects.is_some()
            || self.r#move.is_some()
            || self.remove.is_some()
            || self.copy.is_some()
            || self.raw.is_some()
            || self.code.is_some()
    }
}

/// Replaces the query or the script of one code step.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct StepCodeEdit {
    pub index: i64,
    pub text: String,
    /// The text the editor last knew DSS to hold. The editor saves by itself,
    /// a pause at a time, and a scenario is shared: somebody who changed the
    /// same query in DSS meanwhile would otherwise lose it to a keystroke here.
    pub was: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StepMode {
    index: i64,
    mode: String,
}

/// Adds or removes one object from a build step.
#[derive(Deserialize, Default)]
#[serde(default)]
struct StepObjects {
    index: i64,
    add: String,
    drop: String,
    /// What the flow says the added object is, so the item written carries the
    /// type DSS expects rather than a guess at it.
    kind: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StepMove {
    index: i64,
    to: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StepRef {
    index: i64,
}

/// One step replaced whole, from its own JSON. The escape hatch, cut down from
/// the whole scenario to the twenty lines of one step.
#[derive(Deserialize, Default)]
#[serde(default)]
struct StepRaw {
    index: i64,
    step: Option<Obj>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StepToggle {
    /// 1-based, as the panel numbers them.
    index: i64,
    enabled: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TriggerTime {
    /// 1-based.
    index: i64,
    hour: i64,
    minute: i64,
}

/// The modes this client offers, in DSS's spelling. Only the ones it can also
/// name in French: a mode offered and then displayed as a raw constant is a
/// control that asks the user to know DSS's vocabulary.
const BUILD_MODES: [&str; 3] = ["RECURSIVE_BUILD", "RECURSIVE_FORCED_BUILD", "NON_RECURSIVE_FORCED_BUILD"];

/// Why a change was not applied.
enum Refused {
    /// The request asks for something this scenario cannot take.
    Bad(String),
    /// What it was made against is no longer what DSS holds: answered 409
    /// rather than 400, since the request was fine and the ground moved.
    Stale(String),
}

fn refusal(msg: String) -> Refused {
    Refused::Bad(msg)
}

fn reopen() -> &'static str {
    tr("Reopen the scenario to start again from what DSS holds.", "Rouvrez le scénario pour repartir de ce que DSS contient.")
}

async fn write_one(s: Server, raw: Bytes) -> Response {
    let req: ScenarioUpdate = match serde_json::from_slice(&raw) {
        Ok(b) => b,
        Err(e) => return bad(tr(format!("unreadable request body: {e}"), format!("corps de requête illisible : {e}"))),
    };
    if req.project.trim().is_empty() || req.id.trim().is_empty() {
        return bad(tr("project and id fields required", "champs project et id requis"));
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.save_scenario(&client, &req).await)
}

/// A refusal in the route's words.
fn said<T>(status: StatusCode, error: String, hint: &str) -> Answer<T> {
    Err((status, ErrorResponse { error, hint: hint.into() }))
}

impl Server {
    /// One named change to one scenario, applied to a fresh read of it; the
    /// scenario as saved.
    pub(crate) async fn save_scenario(&self, client: &Client, req: &ScenarioUpdate) -> Answer<ScenarioResponse> {
        let (project, id) = (req.project.trim(), req.id.trim());
        if let Some(reason) = uneditable(client.instance()) {
            return said(StatusCode::FORBIDDEN, reason.into(), "");
        }
        let saved = within(30, async {
            let mut current = client.scenario_def(project, id).await?;

            // The script, where the read found it: its own endpoint, or the
            // settings themselves — in which case it is saved with them, below.
            let mut script_in_settings = false;
            if let Some(payload) = &req.payload {
                if !current.payload_read {
                    let mut msg = tr(
                        "this scenario's script could not be read again: saving would overwrite something that was not seen.",
                        "le script de ce scénario n'a pas pu être relu : enregistrer écraserait quelque chose qui n'a pas été vu.",
                    )
                    .to_string();
                    if !current.payload_note.is_empty() {
                        msg.push_str(&format!(" ({})", current.payload_note));
                    }
                    return Ok(said(StatusCode::CONFLICT, msg, ""));
                }
                if let Some(was) = &req.payload_was
                    && *was != current.payload
                    && *payload != current.payload
                {
                    return Ok(said(StatusCode::CONFLICT, tr("the script was changed in DSS since it was opened: saving would overwrite that change.", "le script a été modifié dans DSS depuis son ouverture : enregistrer écraserait ce changement.").into(), reopen()));
                }
                if *payload != current.payload {
                    if current.payload_from == SCRIPT_IN_SETTINGS {
                        script_in_settings = set_settings_script(&mut current.settings, payload);
                    } else {
                        client.save_scenario_payload(project, id, payload, &current.payload_from).await?;
                    }
                    current.payload = payload.clone();
                }
            }

            let mut changed = script_in_settings;
            let settings = if let Some(settings) = req.settings.clone() {
                changed = true;
                settings
            } else if req.payload.is_some() && !req.names_a_change() {
                // The script alone, already applied above: the settings are saved
                // only when that is where it lives, and otherwise a save of them
                // would put a version in the history for nothing.
                current.settings
            } else {
                let mut settings = current.settings;
                match apply_change(&mut settings, req) {
                    Ok(named) => changed |= named,
                    Err(Refused::Stale(msg)) => return Ok(said(StatusCode::CONFLICT, msg, reopen())),
                    Err(Refused::Bad(msg)) => return Ok(said(StatusCode::BAD_REQUEST, msg, "")),
                }
                settings
            };
            if changed {
                client.save_scenario(project, id, &settings).await?;
            }
            Ok(Ok(ScenarioResponse {
                project: project.into(),
                id: id.into(),
                view: Some(read_scenario(Some(&settings))),
                settings: Some(settings),
                payload: current.payload,
                payload_read: current.payload_read,
                payload_note: current.payload_note,
                editable: true,
                ..Default::default()
            }))
        })
        .await;
        saved.unwrap_or_else(|e| Err(failed(e)))
    }

    /// A new scenario: a copy of `from`, its identity and its past taken
    /// off, as the instance kept it.
    pub(crate) async fn create_scenario(&self, client: &Client, project: &str, from: &str, id: &str, name: &str) -> Answer<ScenarioResponse> {
        if let Some(reason) = uneditable(client.instance()) {
            return said(StatusCode::FORBIDDEN, reason.into(), "");
        }
        // Said by its outermost words, which already carry the rest.
        within(30, client.new_scenario(project, from, id, name)).await.map_err(|e| super::failure(&e, e.to_string()))?;
        crate::journal!("ui: scenario {project}/{id} created on {}, copied from {from}", client.instance().name);
        // Re-read rather than echo what was posted: what the instance kept is the
        // only account of the new scenario worth showing, and it is what the panel
        // will be editing a second later.
        Ok(match within(30, client.scenario_def(project, id)).await {
            Ok(def) => ScenarioResponse {
                project: project.into(),
                id: id.into(),
                view: Some(read_scenario(Some(&def.settings))),
                settings: Some(def.settings),
                payload: def.payload,
                payload_read: def.payload_read,
                payload_note: def.payload_note,
                editable: true,
                ..Default::default()
            },
            Err(_) => ScenarioResponse {
                project: project.into(),
                id: id.into(),
                editable: true,
                reason: tr("Scenario created, but reading it back failed: reopen it from the list.", "Scénario créé, mais sa relecture a échoué : rouvrez-le depuis la liste.").into(),
                ..Default::default()
            },
        })
    }
}

/// The steps of a definition, every one of them an object.
fn steps_of(settings: &mut Obj) -> Result<&mut Vec<Value>, Refused> {
    let unreadable = || refusal(tr("this scenario has no readable steps", "ce scénario n'a pas d'étapes lisibles").into());
    let steps = settings.get_mut("params").and_then(Value::as_object_mut).ok_or_else(unreadable)?;
    let steps = steps.get_mut("steps").and_then(Value::as_array_mut).ok_or_else(unreadable)?;
    if steps.iter().any(|s| !s.is_object()) {
        return Err(refusal(tr("a step of this scenario is unreadable", "une étape de ce scénario est illisible").into()));
    }
    Ok(steps)
}

/// The position of step `index` (1-based, as the panel shows them).
fn step_index(steps: &[Value], index: i64) -> Result<usize, Refused> {
    if index < 1 || index as usize > steps.len() {
        return Err(refusal(tr(format!("step {index}: this scenario has {}", steps.len()), format!("étape {index} : ce scénario en a {}", steps.len()))));
    }
    Ok(index as usize - 1)
}

/// One step of a definition, by the number the panel shows.
fn step_at(settings: &mut Obj, index: i64) -> Result<&mut Obj, Refused> {
    let steps = steps_of(settings)?;
    let i = step_index(steps, index)?;
    Ok(steps[i].as_object_mut().unwrap())
}

/// A step's parameters; refuses to make one up. A step whose params were never
/// read is one whose shape this client does not hold, and creating the map to
/// write into it would be inventing the half of the step that matters.
fn step_params(step: &mut Obj, index: i64) -> Result<&mut Obj, Refused> {
    step.get_mut("params")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| refusal(tr(format!("step {index}: its parameters were not read, they cannot be changed from here"), format!("étape {index} : ses paramètres n'ont pas été lus, ils ne peuvent pas être modifiés d'ici"))))
}

/// Replaces one field of a definition that was just read.
///
/// It reaches into the map rather than rebuilding it, which is the whole
/// point: everything it does not touch goes back exactly as DSS sent it,
/// including the fields this client has never heard of.
fn apply_change(settings: &mut Obj, body: &ScenarioUpdate) -> Result<bool, Refused> {
    if let Some(active) = body.active {
        if settings.get("active").and_then(Value::as_bool) == Some(active) {
            return Ok(false);
        }
        settings.insert("active".into(), active.into());
        return Ok(true);
    }
    if let Some(t) = &body.step {
        let step = step_at(settings, t.index)?;
        let (has_enabled, has_disabled) = (step.contains_key("enabled"), step.contains_key("disabled"));
        if !has_enabled && !has_disabled {
            // The step has no on/off field of its own, and writing one in
            // would be writing a field this instance does not read: the switch
            // would appear to work and do nothing.
            return Err(refusal(tr(
                format!("step {}: this instance carries no on/off state on its steps, it cannot be written from here", t.index),
                format!("étape {} : cette instance ne porte pas d'état activé/désactivé sur ses étapes, il ne peut pas être écrit d'ici", t.index),
            )));
        }
        // Both are kept in step when both are there: a stale "disabled" beside
        // a fresh "enabled" would make the result depend on which one the
        // instance reads first.
        if has_enabled {
            step.insert("enabled".into(), t.enabled.into());
        }
        if has_disabled {
            step.insert("disabled".into(), (!t.enabled).into());
        }
        return Ok(true);
    }
    if let Some(m) = &body.mode {
        let step = step_at(settings, m.index)?;
        if !BUILD_MODES.contains(&m.mode.as_str()) {
            return Err(refusal(format!("mode de construction inconnu : {}", m.mode)));
        }
        let params = step_params(step, m.index)?;
        // jobType where the instance put it, and only there: writing both
        // spellings would leave a scenario carrying two modes.
        let key = if params.contains_key("buildMode") { "buildMode" } else { "jobType" };
        if str_of(params, key) == m.mode {
            return Ok(false);
        }
        params.insert(key.into(), m.mode.clone().into());
        return Ok(true);
    }
    if let Some(o) = &body.objects {
        let step = step_at(settings, o.index)?;
        return change_builds(step_params(step, o.index)?, o);
    }
    if let Some(m) = &body.r#move {
        let steps = steps_of(settings)?;
        let (from, to) = (m.index - 1, m.to - 1);
        let n = steps.len() as i64;
        if from < 0 || from >= n || to < 0 || to >= n {
            return Err(refusal(tr(format!("step {} → {}: this scenario has {n}", m.index, m.to), format!("étape {} → {} : ce scénario en a {n}", m.index, m.to))));
        }
        if from == to {
            return Ok(false);
        }
        let step = steps.remove(from as usize);
        steps.insert(to as usize, step);
        return Ok(true);
    }
    if let Some(r) = &body.remove {
        let steps = steps_of(settings)?;
        let i = step_index(steps, r.index)?;
        steps.remove(i);
        return Ok(true);
    }
    if let Some(c) = &body.copy {
        // Adding a step is copying one, for the same reason creating a
        // scenario is copying one: a step's shape carries a dozen fields this
        // client does not read, and one written here would be a payload nobody
        // has seen DSS accept. The copy keeps everything but the id, which has
        // to be its own.
        let steps = steps_of(settings)?;
        let i = step_index(steps, c.index)?;
        let mut clone = steps[i].as_object().unwrap().clone();
        for (key, suffix) in [("id", "_copie"), ("name", " (copie)")] {
            let v = str_of(&clone, key).to_string();
            if !v.is_empty() {
                clone.insert(key.into(), format!("{v}{suffix}").into());
            }
        }
        steps.insert(i + 1, Value::Object(clone));
        return Ok(true);
    }
    if let Some(r) = &body.raw {
        let steps = steps_of(settings)?;
        let i = step_index(steps, r.index)?;
        let Some(step) = &r.step else {
            return Err(refusal(tr(format!("step {}: empty definition", r.index), format!("étape {} : définition vide", r.index))));
        };
        steps[i] = Value::Object(step.clone());
        return Ok(true);
    }
    if let Some(c) = &body.code {
        let step = step_at(settings, c.index)?;
        // Where the text goes is where a read found it, asked of the same
        // reading the page was shown — never a key chosen here.
        let Some(code) = read_step_code(step) else {
            return Err(refusal(tr(format!("step {}: it is not a code step", c.index), format!("étape {} : ce n'est pas une étape de code", c.index))));
        };
        if code.field.is_empty() {
            return Err(refusal(format!("{} {}{} {}", tr("step", "étape"), c.index, tr(":", " :"), code.note)));
        }
        if code.text == c.text {
            return Ok(false);
        }
        if let Some(was) = &c.was
            && *was != code.text
        {
            return Err(Refused::Stale(tr(
                format!("step {}: its code was changed in DSS since it was opened — saving would overwrite that change.", c.index),
                format!("étape {} : son code a été modifié dans DSS depuis son ouverture — enregistrer écraserait ce changement.", c.index),
            )));
        }
        step_params(step, c.index)?.insert(code.field, c.text.clone().into());
        return Ok(true);
    }
    if let Some(t) = &body.trigger {
        let triggers = settings.get_mut("triggers").and_then(Value::as_array_mut);
        let n = triggers.as_ref().map_or(0, |t| t.len());
        if t.index < 1 || t.index as usize > n {
            return Err(refusal(tr(format!("trigger {}: this scenario has {n}", t.index), format!("déclencheur {} : ce scénario en a {n}", t.index))));
        }
        let Some(trigger) = triggers.and_then(|ts| ts[t.index as usize - 1].as_object_mut()) else {
            return Err(refusal(tr(format!("trigger {} unreadable", t.index), format!("déclencheur {} illisible", t.index))));
        };
        let Some(params) = trigger.get_mut("params").and_then(Value::as_object_mut) else {
            // No params to reach into: the hour would have to be written into
            // a shape that was never read, which is how a trigger of a kind
            // this client does not know gets quietly rewritten.
            return Err(refusal(tr(format!("trigger {}: its shape was not read, its hour cannot be changed from here", t.index), format!("déclencheur {} : sa forme n'a pas été lue, son heure ne peut pas être changée d'ici", t.index))));
        };
        params.insert("hour".into(), t.hour.into());
        params.insert("minute".into(), t.minute.into());
        return Ok(true);
    }
    Err(refusal(tr("no change asked for", "aucune modification demandée").into()))
}

/// Adds or drops one object from a build step.
///
/// Adding copies the shape of an item already in the scenario rather than
/// writing one: a build item carries fields beyond the name — the partition
/// spec, and whatever this DSS version adds — and a copy keeps them. With
/// nothing to copy, this refuses, the same way creating a scenario refuses
/// without a model.
fn change_builds(params: &mut Obj, want: &StepObjects) -> Result<bool, Refused> {
    let mut items: Vec<Value> = params.get("builds").and_then(Value::as_array).cloned().unwrap_or_default();
    if !want.drop.is_empty() {
        let before = items.len();
        items.retain(|raw| raw.as_object().is_none_or(|item| build_item_ref(item) != want.drop));
        if items.len() == before {
            return Err(refusal(tr(format!("{} is not built by this step", want.drop), format!("{} n'est pas construit par cette étape", want.drop))));
        }
        params.insert("builds".into(), Value::Array(items));
        return Ok(true);
    }
    if want.add.is_empty() {
        return Err(refusal(tr("no object to add or remove", "aucun objet à ajouter ni à retirer").into()));
    }
    if items.iter().filter_map(Value::as_object).any(|item| build_item_ref(item) == want.add) {
        return Ok(false);
    }
    let Some(model) = items.iter().find_map(Value::as_object) else {
        return Err(refusal(
            tr("this step builds nothing yet: add the first object from DSS, the next ones will follow it", "cette étape ne construit encore rien : ajoutez le premier objet depuis DSS, les suivants s'en inspireront").into(),
        ));
    };
    let mut item = model.clone();
    match want.add.split_once('.') {
        Some((project, name)) => {
            item.insert("projectKey".into(), project.into());
            item.insert("itemId".into(), name.into());
        }
        None => {
            item.remove("projectKey");
            item.insert("itemId".into(), want.add.clone().into());
        }
    }
    if !want.kind.is_empty() {
        item.insert("type".into(), want.kind.clone().into());
    }
    items.push(Value::Object(item));
    params.insert("builds".into(), Value::Array(items));
    Ok(true)
}

/// A build item spelled the way the flow spells the object.
fn build_item_ref(item: &Obj) -> String {
    let mut name = str_of(item, "itemId");
    if name.is_empty() {
        name = str_of(item, "id");
    }
    match str_of(item, "projectKey") {
        "" => name.to_string(),
        project => format!("{project}.{name}"),
    }
}

/// What starting a scenario gives back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScenarioRunResponse {
    project: String,
    id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    run_id: String,
    /// What could not be learned of the run that was just started. DSS answers
    /// a trigger with a handle whose spelling varies, and a run that started
    /// but cannot be named afterwards is worth saying out loud rather than
    /// leaving as an empty id the panel would poll forever.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ScenarioTarget {
    instance: String,
    project: String,
    id: String,
    from: String,
    name: String,
}

fn scenario_target(raw: &Bytes) -> Result<ScenarioTarget, Response> {
    let mut req: ScenarioTarget = serde_json::from_slice(raw).map_err(|e| bad(tr(format!("unreadable request body: {e}"), format!("corps de requête illisible : {e}"))))?;
    req.project = req.project.trim().into();
    req.id = req.id.trim().into();
    req.from = req.from.trim().into();
    req.name = req.name.trim().into();
    if req.project.is_empty() || req.id.is_empty() {
        return Err(bad(tr("project and id fields required", "champs project et id requis")));
    }
    Ok(req)
}

pub(crate) async fn handle_scenario_run(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req = match scenario_target(&raw) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.run_scenario(&client, &req.project, &req.id).await)
}

/// A new scenario, asked for as a copy of one that already works on this
/// instance.
pub(crate) async fn handle_scenario_create(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let mut req = match scenario_target(&raw) {
        Ok(r) => r,
        Err(r) => return r,
    };
    if req.name.is_empty() {
        req.name = req.id.clone();
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.create_scenario(&client, &req.project, &req.from, &req.id, &req.name).await)
}

#[cfg(test)]
mod tests;
