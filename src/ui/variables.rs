//! The variables endpoint, and the lookup the recipe editor uses.
//!
//! Reading is one request for the project's two scopes and one for the
//! instance's, which most keys cannot read — that refusal is kept as a reason
//! rather than turned into an empty map, because "no instance variable is
//! called that" and "the instance's variables could not be looked at" lead to
//! different conclusions about a `${…}` nobody defines.

use crate::i18n::tr;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::history::{Answer, answer, failed};
use super::{CACHE_TTL, ErrorResponse, Params, Server, bad, body, fail, not_allowed, now_rfc3339, ok, param, project_key, within};
use crate::config::{Instance, ROLE_AUTOMATION};
use crate::dss::variables::{self as vars, SCOPE_LOCAL, SCOPE_STANDARD, VarRef, VarRow, VarSources};
use crate::dss::{self, Client, Obj};

/// A project's variables, as edited and as resolved.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VariablesResponse {
    pub(crate) project: String,
    /// The two scopes as text, indented and sorted: what the panel edits, and
    /// what it sends back as the base a save is checked against.
    pub(crate) standard: String,
    pub(crate) local: String,
    /// Every variable with the value a recipe sees.
    pub(crate) rows: Vec<VarRow>,
    /// Why the instance's variables are not among the rows.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) instance_unread: String,
    pub(crate) standard_editable: bool,
    pub(crate) local_editable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) saved_at: String,
}

/// A save. `base` is the text each scope had when the panel read it; a scope
/// sent without its base is refused rather than written blind.
#[derive(Deserialize, Default)]
#[serde(default)]
struct VariablesUpdate {
    instance: String,
    project: String,
    standard: Option<String>,
    local: Option<String>,
    base: HashMap<String, String>,
}

/// A design node edits both scopes. An automation node edits its locals —
/// they are what it holds of its own, the reason the scope exists — and not
/// the standard ones, which the next bundle overwrites.
fn editability(inst: &Instance) -> (bool, bool, String) {
    if inst.writable() {
        return (true, true, String::new());
    }
    if inst.role.as_str() == ROLE_AUTOMATION {
        return (
            false,
            true,
            tr(
                format!("On {} (automation), standard variables come from the bundle and will be replaced at the next deployment: only local ones are changed here.", inst.name),
                format!("Sur {} (automation), les variables standard viennent du bundle et seront remplacées au prochain déploiement : seules les locales se modifient ici.", inst.name),
            ),
        );
    }
    (false, false, tr(format!("The instance {} is read-only (role {}).", inst.name, inst.role.as_str()), format!("L'instance {} est en lecture seule (rôle {}).", inst.name, inst.role.as_str())))
}

/// What a lookup needs, kept for a minute, so that a recipe saved ten times in
/// a row does not read the variables ten times. A save of the variables drops
/// it.
#[derive(Default)]
pub(crate) struct VarCache(Mutex<HashMap<String, CachedVars>>);

impl VarCache {
    pub(crate) fn forget(&self) {
        self.0.lock().unwrap().clear();
    }
}

#[derive(Clone)]
pub(crate) struct CachedVars {
    pub src: VarSources,
    pub raw: Obj,
    fetched: Instant,
}

impl Server {
    /// Everything a lookup consults, read or reused. The project's scopes
    /// failing is an error; the instance's failing is a reason.
    pub(crate) async fn variable_sources(&self, client: &Client, project: &str, fresh: bool) -> anyhow::Result<CachedVars> {
        let key = project_key(client, project);
        // Declared on every read: it is configuration, not something DSS
        // said, and a settings save must not wait out the cache.
        let declared = client.instance().variables.clone().unwrap_or_default();
        if !fresh && let Some(mut e) = self.vars.0.lock().unwrap().get(&key).filter(|e| e.fetched.elapsed() <= CACHE_TTL).cloned() {
            e.src.declared = declared;
            return Ok(e);
        }
        let (inst, raw) = tokio::join!(client.instance_variables(), client.project_variables(project));
        let raw = raw?;
        let mut src = vars::sources_of(project, &raw);
        match inst {
            Ok(v) => src.instance = v,
            Err(e) if dss::is_forbidden(&e) => src.instance_unread = tr("reserved to administrators", "réservées aux administrateurs").into(),
            Err(e) => src.instance_unread = format!("{e:#}"),
        }
        let mut e = CachedVars { src, raw, fetched: Instant::now() };
        self.vars.0.lock().unwrap().insert(key, e.clone());
        e.src.declared = declared;
        Ok(e)
    }

    pub(crate) fn drop_vars(&self, key: &str) {
        self.vars.0.lock().unwrap().remove(key);
    }

    /// What the editor shows under a SQL recipe: each `${…}` it uses and what
    /// DSS will put there. Empty for a recipe whose language DSS does not
    /// substitute into, and empty — not an error — when the variables cannot
    /// be read: the recipe is open either way.
    pub(crate) async fn recipe_variables(&self, client: &Client, project: &str, recipe_type: &str, payload: &str) -> Vec<VarRef> {
        if !substitutes(recipe_type) || !payload.contains("${") {
            return vec![];
        }
        match self.variable_sources(client, project, false).await {
            Ok(e) => vars::used_variables(payload, &e.src),
            Err(e) => {
                crate::journal!("ui: variables of {project} unreadable: {e:#}");
                vec![]
            }
        }
    }
}

/// Whether DSS expands `${…}` in a recipe of this type before running it: the
/// SQL flavours do. A Python recipe reads its variables through the API, and a
/// `${` in it is text.
pub(crate) fn substitutes(recipe_type: &str) -> bool {
    let t = recipe_type.to_lowercase();
    t.contains("sql") || t == "hive" || t == "impala"
}

fn variables_response(inst: &Instance, project: &str, e: &CachedVars) -> VariablesResponse {
    let (standard_editable, local_editable, reason) = editability(inst);
    VariablesResponse {
        project: project.to_string(),
        standard: vars::scope_text(&e.raw, SCOPE_STANDARD),
        local: vars::scope_text(&e.raw, SCOPE_LOCAL),
        rows: vars::resolved_rows(&e.src),
        instance_unread: e.src.instance_unread.clone(),
        standard_editable,
        local_editable,
        reason,
        saved_at: String::new(),
    }
}

pub(crate) async fn handle_variables(State(s): State<Server>, method: Method, q: Params, raw: Bytes) -> Response {
    match method {
        Method::GET => read_variables(s, q).await,
        Method::PUT => write_variables(s, raw).await,
        _ => not_allowed("GET, PUT"),
    }
}

async fn read_variables(s: Server, q: Params) -> Response {
    let project = param(&q, "project").trim();
    if project.is_empty() {
        return bad(tr("project parameter required", "paramètre project requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.variables(&client, project).await {
        Ok(r) => ok(&r),
        Err(e) => fail(&e),
    }
}

fn scope_word(scope: &str) -> &'static str {
    match (scope == SCOPE_LOCAL, crate::i18n::french()) {
        (true, false) => "local variables",
        (false, false) => "standard variables",
        (true, true) => "variables locales",
        (false, true) => "variables standard",
    }
}

async fn write_variables(s: Server, raw: Bytes) -> Response {
    let req: VariablesUpdate = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let project = req.project.trim();
    if project.is_empty() || (req.standard.is_none() && req.local.is_none()) {
        return bad(tr("project field and at least one scope required", "champs project et au moins une portée requis"));
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.save_variables(&client, project, req.standard, req.local, &req.base).await)
}

impl Server {
    /// The project's variables, as edited and as resolved — always read
    /// afresh: the panel is where someone looks at what is there now.
    pub(crate) async fn variables(&self, client: &Client, project: &str) -> anyhow::Result<VariablesResponse> {
        let e = within(30, self.variable_sources(client, project, true)).await?;
        Ok(variables_response(client.instance(), project, &e))
    }

    /// Saves one scope or both, on a fresh read, and refuses a scope that
    /// changed in DSS since the panel read it: overwriting it would revert a
    /// change nobody on this side has seen.
    pub(crate) async fn save_variables(&self, client: &Client, project: &str, standard: Option<String>, local: Option<String>, base: &HashMap<String, String>) -> Answer<VariablesResponse> {
        let said = |status, error: String| Err((status, ErrorResponse { error, hint: String::new() }));
        let (can_standard, can_local, reason) = editability(client.instance());
        if (standard.is_some() && !can_standard) || (local.is_some() && !can_local) {
            return said(StatusCode::FORBIDDEN, reason);
        }
        // Parsed before anything is read: a typo is the typist's to fix, and
        // it costs DSS nothing to say so.
        let mut edits: Vec<(&str, Obj)> = vec![];
        for (scope, text) in [(SCOPE_STANDARD, &standard), (SCOPE_LOCAL, &local)] {
            let Some(text) = text else { continue };
            let parsed = match vars::parse_scope(text) {
                Ok(p) => p,
                Err(e) => return said(StatusCode::BAD_REQUEST, tr(format!("{}: {e:#}", scope_word(scope)), format!("Variables {} : {e:#}", scope_word(scope).trim_start_matches("variables ")))),
            };
            if !base.contains_key(scope) {
                return said(StatusCode::BAD_REQUEST, tr(format!("scope {scope} sent without the version read"), format!("portée {scope} envoyée sans la version lue")));
            }
            edits.push((scope, parsed));
        }
        let saved = within(30, async {
            let mut raw = client.project_variables(project).await?;
            for (scope, _) in &edits {
                if !vars::same_scope(&vars::scope_text(&raw, scope), &base[*scope]) {
                    return Ok(Err(ErrorResponse {
                        error: tr(
                            format!("The {} changed in DSS since the panel was opened: nothing was written.", scope_word(scope)),
                            format!("Les {} ont changé dans DSS depuis l'ouverture du panneau : rien n'a été écrit.", scope_word(scope)),
                        ),
                        hint: tr("Reopen the panel to start from the current version.", "Rouvrez le panneau pour partir de la version actuelle.").into(),
                    }));
                }
            }
            let mut changed = false;
            for (scope, parsed) in edits {
                let mut alone = Obj::new();
                alone.insert(scope.to_string(), parsed.clone().into());
                if vars::same_scope(&vars::scope_text(&raw, scope), &vars::scope_text(&alone, scope)) {
                    continue;
                }
                raw.insert(scope.to_string(), parsed.into());
                changed = true;
            }
            if changed {
                client.save_project_variables(project, &raw).await?;
                crate::journal!("ui: variables of {project} saved on {}", client.instance().name);
            }
            self.drop_vars(&project_key(client, project));
            let e = self.variable_sources(client, project, true).await?;
            Ok(Ok((e, changed)))
        })
        .await;
        match saved {
            Ok(Ok((e, changed))) => {
                let mut resp = variables_response(client.instance(), project, &e);
                if changed {
                    resp.saved_at = now_rfc3339();
                }
                Ok(resp)
            }
            Ok(Err(conflict)) => Err((StatusCode::CONFLICT, conflict)),
            Err(e) => Err(failed(e)),
        }
    }
}

#[cfg(test)]
mod tests;
