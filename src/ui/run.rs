//! Running SQL and looking at what comes back: a recipe's query, and the
//! console's text, which take the same path — variables replaced, the last
//! statement limited, what writes named and asked about before it is sent —
//! and answer the same shape, so that the page draws both with the same code.
//!
//! The console is SQL typed by hand, sent to Snowflake directly. It is the
//! recipe run without the recipe: there is no recipe whose inputs say which
//! connection, so the connection is chosen among the ones the settings read
//! directly. Snowflake only: a query through DSS runs one statement on a
//! connection of its own choosing, with no session to speak of, and a console
//! that behaved like that for some connections and like a session for others
//! would be two tools under one name.

use crate::i18n::tr;
use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::{ErrorResponse, Params, Server, bad, body, dss_message, failure, json, not_allowed, ok, param, within};
use crate::config::Snowflake;
use crate::dss::completion::{InputSchema, input_schemas};
use crate::dss::data::{
    PreparedQuery, QueryResult, QueryTarget, SAMPLE_LIMIT, Statement, prepare_query, query_target_of, recipe_inputs, recipe_outputs,
    split_statements,
};
use crate::dss::script::prepare_script;
use crate::dss::sqlerror::{ErrorPlace, RunText, locate_error};
use crate::dss::tablesql::plan_table;
use crate::dss::variables::{VarRef, VarRow, VarSources, resolved_rows, substitute};
use crate::dss::{self, Client, Obj, str_of};

/// A recipe's query to run. `unbounded` is the second press: the answer to
/// "this query cannot be limited on the database side, run it whole anyway?".
#[derive(Deserialize, Default)]
#[serde(default)]
struct RunRequest {
    instance: String,
    project: String,
    name: String,
    unbounded: bool,
    /// The statements that change more than the session were seen and are
    /// wanted: the second press of a button that asked first.
    writes: bool,
    /// Picks one (1-based) when the recipe's text holds several.
    statement: usize,
}

/// A query run, or the question asked before running it.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunResponse {
    #[serde(flatten)]
    pub(crate) result: Option<QueryResult>,
    /// Set, and nothing has run, when the query would run whole on the
    /// database; `why` says why it cannot be limited.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) needs_confirm: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) why: String,
    pub(crate) pending: PreparedQuery,
    /// Set, and nothing has run, when the text holds several: which one is the
    /// result is the caller's to say, not a guess.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) statements: Vec<Statement>,
    /// Set, and nothing has run, when the script holds statements that can
    /// change data beyond its session: they are named, and run only when asked
    /// again with `writes`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) will_write: Vec<Statement>,
    /// The script ran with statements that change more than its session,
    /// which the caller had been told of and asked for.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) wrote: bool,
    /// Set when a script ran: every statement, in the order they ran in one
    /// session, the last being the one whose rows these are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) steps: Vec<Statement>,
    /// What was substituted into the text before it was sent.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) variables: Vec<VarRef>,
}

/// A run the database refused, and where in the typed text its message
/// points, when it names a place.
#[derive(Serialize)]
pub(crate) struct RunError {
    pub(crate) error: String,
    /// What to do about it, when a refusal of DSS's says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) place: Option<ErrorPlace>,
}

/// A run's answer, or why there is none, with the status a route sends.
pub(crate) type Ran = Result<RunResponse, (StatusCode, RunError)>;

fn no(status: StatusCode, msg: impl Into<String>) -> (StatusCode, RunError) {
    (status, RunError { error: msg.into(), hint: String::new(), place: None })
}

fn failed(e: &anyhow::Error) -> (StatusCode, RunError) {
    let (status, r) = failure(e, format!("{e:#}"));
    (status, RunError { error: r.error, hint: r.hint, place: None })
}

fn answer(ran: Ran) -> Response {
    match ran {
        Ok(r) => ok(&r),
        Err((status, e)) => json(status, &e),
    }
}

/// A run's text: as typed, and with its variables replaced.
struct TypedText {
    typed: String,
    vars: VarSources,
    text: String,
}

/// Which recipes have a query to run: a sql_query is one SELECT. A script is
/// statements, and a Spark or Hive query does not run on a connection.
fn unrunnable(recipe_type: &str) -> Option<String> {
    (recipe_type != "sql_query").then(|| {
        tr(
            format!("A {recipe_type} script does not run here: only sql_query scripts, which are a single read, have a result to show."),
            format!("Un script {recipe_type} ne s'exécute pas ici : seuls les scripts sql_query, qui sont une seule lecture, ont un résultat à montrer."),
        )
    })
}

fn missing_values(missing: &[String], what: &str) -> (StatusCode, RunError) {
    no(
        StatusCode::UNPROCESSABLE_ENTITY,
        {
            let vars = missing.join("}, ${");
            tr(
                format!("Without a value for ${{{vars}}}, {what} is not the one DSS would run: it is not sent."),
                format!("Sans valeur pour ${{{vars}}}, {what} n'est pas celle que DSS exécuterait : elle n'est pas envoyée."),
            )
        },
    )
}

/// `run_recipe`, for the page.
pub(crate) async fn handle_recipe_run(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    let req: RunRequest = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let (project, name) = (req.project.trim().to_string(), req.name.trim().to_string());
    if project.is_empty() || name.is_empty() {
        return bad("champs project et name requis");
    }
    let client = match s.client(&req.instance) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    answer(s.run_recipe(&client, &project, &name, req.unbounded, req.writes, req.statement).await)
}

impl Server {
    /// Runs a SQL recipe's query, as DSS holds it, on the connection its
    /// inputs share, and returns the first rows; `statement` picks one of
    /// several (1-based).
    pub(crate) async fn run_recipe(&self, client: &Client, project: &str, name: &str, unbounded: bool, writes: bool, statement: usize) -> Ran {
        let req = RunRequest { unbounded, writes, statement, ..Default::default() };
        let ran = within(120, async {
            let recipe = client.recipe(project, name).await?;
            if let Some(reason) = unrunnable(recipe.r#type()) {
                return Ok(Err(no(StatusCode::UNPROCESSABLE_ENTITY, reason)));
            }
            let (inputs, outputs) = (recipe_inputs(&recipe.recipe), recipe_outputs(&recipe.recipe));
            let all: Vec<String> = inputs.iter().chain(&outputs).cloned().collect();
            let defs = self.definitions_of(client, project, &all).await?;
            let target = match query_target_of(&inputs, &outputs, &defs) {
                Ok(t) => t,
                Err(e) => return Ok(Err(no(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))),
            };
            let vars = self.variable_sources(client, project, false).await?;
            let (text, refs, missing) = substitute(&recipe.payload, &vars.src);
            if !missing.is_empty() {
                return Ok(Err(missing_values(&missing, tr("the query", "la requête"))));
            }
            let tt = TypedText { typed: recipe.payload.clone(), vars: vars.src, text };
            Ok(run_text(client, project, name, target, tt, refs, &req, false).await)
        })
        .await;
        ran.unwrap_or_else(|e| Err(failed(&e)))
    }
}

/// The end of every run, a recipe's or the console's: the text with its
/// variables replaced, sent to a target, or the question asked in place of
/// sending it.
///
/// `as_script` sends even a lone statement through the script path when the
/// target is read directly. A recipe is a SELECT by contract, so its single
/// statement keeps the plain path and its refusal of anything else; a console
/// is not, and "only a read runs here" would be the wrong thing to tell
/// someone who typed a CREATE and may have it armed.
#[allow(clippy::too_many_arguments)]
async fn run_text(
    client: &Client,
    project: &str,
    label: &str,
    target: QueryTarget,
    tt: TypedText,
    refs: Vec<VarRef>,
    req: &RunRequest,
    as_script: bool,
) -> Ran {
    let mut text = tt.text.clone();
    // Several statements are one script, and a script runs in one session —
    // but only where this client can send it as one: Snowflake's SQL API takes
    // the whole text in a single request, while DSS's query API runs one query
    // on a connection of its own choosing and says nothing of which statement
    // the rows are from. There the statements are listed and one is chosen.
    let stmts = split_statements(&text);
    let mut sent = vec![0];
    let direct = !client.direct_name(&target).is_empty();
    let (mut prepared, mut steps, mut wrote) = (None, vec![], false);
    if stmts.len() > 1 || (direct && stmts.len() == 1 && (as_script || !stmts[0].read)) {
        if direct {
            sent = (0..stmts.len()).collect();
            let (p, writes) = match prepare_script(&stmts, &target.r#type, SAMPLE_LIMIT) {
                Ok(got) => got,
                Err(e) => return Err(no(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}"))),
            };
            wrote = !writes.is_empty();
            // An instance kept read-only is read-only for the warehouse too:
            // the role says what this window may change from here, and the
            // question "do you want to?" would offer what it must not do.
            let inst = client.instance();
            if wrote && !inst.writable() {
                let names: Vec<String> = writes.iter().map(|st| format!("{} {}", tr("no.", "n°"), st.index)).collect();
                return Err(no(
                    StatusCode::FORBIDDEN,
                    {
                        let (name, role, which) = (&inst.name, inst.role.as_str(), names.join(", "));
                        tr(
                            format!("Instance {name} is read-only (role {role}): this text holds statements that change data ({which}), and is not run."),
                            format!("L'instance {name} est en lecture seule (rôle {role}) : ce texte contient des instructions qui modifient des données ({which}), et n'est pas exécuté."),
                        )
                    },
                ));
            }
            if wrote && !req.writes {
                return Ok(RunResponse { will_write: writes, pending: p, variables: refs, ..Default::default() });
            }
            prepared = Some(p);
            steps = stmts;
        } else {
            if req.statement < 1 || req.statement > stmts.len() {
                return Ok(RunResponse {
                    statements: stmts,
                    variables: refs,
                    why: tr(
                        "Through DSS, a query runs alone, on a connection nobody picks: the statements cannot share a session. Snowflake direct reading (Settings) runs them one after the other, in the same one.",
                        "Par DSS, une requête s'exécute seule, sur une connexion qu'on ne choisit pas : les instructions ne peuvent pas partager une session. La lecture directe de Snowflake (Réglages) les exécute à la suite, dans la même.",
                    )
                    .into(),
                    ..Default::default()
                });
            }
            text = stmts[req.statement - 1].sql.clone();
            sent = vec![req.statement - 1];
        }
    }
    let prepared = match prepared {
        Some(p) => p,
        None => match prepare_query(&text, &target.r#type, SAMPLE_LIMIT) {
            Ok(p) => p,
            Err(e) => return Err(no(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}"))),
        },
    };
    if !prepared.bounded && !req.unbounded {
        return Ok(RunResponse { needs_confirm: true, why: prepared.why.clone(), pending: prepared, variables: refs, ..Default::default() });
    }
    let sql = prepared.sql.clone();
    match client.run_query(project, target.clone(), prepared, SAMPLE_LIMIT).await {
        Ok(res) => Ok(RunResponse { result: Some(res), variables: refs, steps, wrote, ..Default::default() }),
        Err(e) => {
            crate::journal!("ui: query of {project}/{label} refused on {}: {e:#}", target.connection);
            if dss::is_forbidden(&e) {
                return Err(failed(&e));
            }
            let msg = dss_message(&e);
            let place = locate_error(&RunText { typed: tt.typed, vars: tt.vars, substituted: tt.text, sql, sent }, &msg);
            Err((StatusCode::BAD_GATEWAY, RunError { error: tr(format!("The query failed: {msg}"), format!("La requête a échoué : {msg}")), hint: String::new(), place }))
        }
    }
}

// ---- the console ----

/// What the console can do, and with what to complete.
#[derive(Serialize, Default)]
pub(crate) struct ConsoleResponse {
    /// There is a Snowflake to send to; `why` says what is missing when there
    /// is not, in words the button's tooltip can carry.
    pub(crate) ready: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) why: String,
    /// Who the text runs as. The rows come with the token's rights and not the
    /// connection's, which is worth having on screen next to a Run button.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) account: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) role: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) warehouse: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) database: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) schema: String,
    /// The DSS connections read directly, and the one in use. It scopes the
    /// completion — whose tables are offered — and nothing else: the account
    /// is the same for all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) connections: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) connection: String,
    /// What the completion offers, only when a project was asked for: the
    /// tables of the project's datasets on the connection, with the columns
    /// they declare, and the variables a `${` can name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) inputs: Vec<InputSchema>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) known: Vec<VarRow>,
    /// What could not be read, beside what was.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) notes: Vec<String>,
}

impl Server {
    /// The Snowflake the settings describe, and why the console cannot use it
    /// when it cannot.
    fn console_config(&self) -> (Snowflake, String) {
        let cfg = self.config().snowflake;
        let why = if cfg.account.trim().is_empty() {
            tr("No Snowflake account: fill it in the settings.", "Aucun compte Snowflake : renseignez-le dans les réglages.").to_string()
        } else if cfg.connections.is_empty() {
            tr("No DSS connection is read directly in Snowflake: name one in the settings.", "Aucune connexion DSS n'est lue en direct dans Snowflake : nommez-en une dans les réglages.").to_string()
        } else {
            cfg.resolve_token(self.secrets()).err().map(|e| format!("{e:#}")).unwrap_or_default()
        };
        (cfg, why)
    }
}

/// `console`, for the page.
pub(crate) async fn handle_console(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    match s.console(param(&q, "instance"), param(&q, "project"), param(&q, "connection")).await {
        Ok(r) => ok(&r),
        Err(e) => bad(e),
    }
}

impl Server {
    /// Whether the console can run, and with a project, what it can
    /// complete. Without one it reads nothing from DSS: the button asks it on
    /// every project and has to be cheap. Errs only on an unknown instance.
    pub(crate) async fn console(&self, instance: &str, project: &str, connection: &str) -> Result<ConsoleResponse, String> {
        let (cfg, why) = self.console_config();
        if !why.is_empty() {
            return Ok(ConsoleResponse { why, ..Default::default() });
        }
        let connections: Vec<String> = cfg.connections.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).map(String::from).collect();
        let want = connection.trim();
        let connection = connections.iter().find(|c| !want.is_empty() && c.eq_ignore_ascii_case(want)).unwrap_or(&connections[0]).clone();
        let mut resp = ConsoleResponse {
            ready: true,
            account: cfg.account,
            role: cfg.role,
            warehouse: cfg.warehouse,
            database: cfg.database,
            schema: cfg.schema,
            connections,
            connection,
            ..Default::default()
        };
        let project = project.trim();
        if project.is_empty() {
            return Ok(resp);
        }
        let client = self.client(instance).map_err(|e| format!("{e:#}"))?;
        // A failure here costs the completion, never the console: it is said,
        // and the text can still be typed and run.
        let vars = match within(30, self.variable_sources(&client, project, false)).await {
            Ok(e) => {
                resp.known = resolved_rows(&e.src);
                e.src
            }
            Err(e) => {
                resp.notes.push(tr(format!("The project's variables could not be read: {}", dss_message(&e)), format!("Les variables du projet n'ont pas pu être lues : {}", dss_message(&e))));
                VarSources::default()
            }
        };
        let listing = match within(30, client.list_datasets(project)).await {
            Ok(l) => l,
            Err(e) => {
                let said = dss_message(&e);
                resp.notes.push(tr(
                    format!("The project's datasets could not be read: completion does not know their tables ({said})."),
                    format!("Les datasets du projet n'ont pas pu être lus : la complétion ne connaît pas leurs tables ({said})."),
                ));
                return Ok(resp);
            }
        };
        resp.inputs = console_inputs(&listing, &resp.connection, &vars);
        if resp.inputs.is_empty() {
            resp.notes.push(tr(
                format!("No dataset of this project is a table of {}: completion offers only SQL's words.", resp.connection),
                format!("Aucun dataset de ce projet n'est une table de {} : la complétion n'offre que les mots du SQL.", resp.connection),
            ));
        }
        Ok(resp)
    }
}

/// The datasets that are a table on the connection, as completion reads them.
/// A dataset defined by a query has no table to name, and one whose table
/// needs a variable this window cannot resolve has no name to offer — neither
/// is listed rather than listed with a name that is not one.
fn console_inputs(listing: &[Obj], connection: &str, src: &VarSources) -> Vec<InputSchema> {
    let mut defs = HashMap::new();
    for def in listing {
        let name = str_of(def, "name");
        if name.is_empty() {
            continue;
        }
        if plan_table(def, src).is_ok_and(|p| p.target.connection.eq_ignore_ascii_case(connection)) {
            defs.insert(name.to_string(), def.clone());
        }
    }
    let mut names: Vec<String> = defs.keys().cloned().collect();
    names.sort();
    input_schemas(&names, &defs, src)
}

/// A text to run on one of the connections read directly.
#[derive(Deserialize, Default)]
#[serde(default)]
struct ConsoleRunRequest {
    instance: String,
    project: String,
    connection: String,
    sql: String,
    unbounded: bool,
    writes: bool,
}

/// `run_console`, for the page.
pub(crate) async fn handle_console_run(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return not_allowed("POST");
    }
    if raw.len() > 8 << 20 {
        return bad(tr("unreadable request body: http: request body too large", "corps de requête illisible: http: request body too large"));
    }
    let req: ConsoleRunRequest = match body(&raw) {
        Ok(b) => b,
        Err(r) => return r,
    };
    answer(s.run_console(&req.instance, &req.project, &req.connection, &req.sql, req.unbounded, req.writes).await)
}

impl Server {
    /// Runs what was typed on one of the connections read directly. The
    /// answer is a recipe run's, including the two questions it can ask
    /// instead of running.
    pub(crate) async fn run_console(&self, instance: &str, project: &str, connection: &str, sql: &str, unbounded: bool, writes: bool) -> Ran {
        let (project, connection) = (project.trim(), connection.trim());
        if project.is_empty() || connection.is_empty() {
            return Err(no(StatusCode::BAD_REQUEST, tr("project and connection fields required", "champs project et connection requis")));
        }
        if sql.trim().is_empty() {
            return Err(no(StatusCode::UNPROCESSABLE_ENTITY, tr("Nothing to run: the text is empty.", "Rien à exécuter : le texte est vide.")));
        }
        let client = self.client(instance).map_err(|e| no(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
        let (_, why) = self.console_config();
        if !why.is_empty() {
            return Err(no(StatusCode::UNPROCESSABLE_ENTITY, why));
        }
        // Asked of the client rather than of the settings: it is the client's
        // routing that decides where a query goes, and a console that read the
        // settings could name a connection the routing does not send to Snowflake.
        let target = QueryTarget { connection: connection.to_string(), r#type: "Snowflake".into(), ..Default::default() };
        if client.direct_name(&target).is_empty() {
            return Err(no(
                StatusCode::UNPROCESSABLE_ENTITY,
                tr(
                    format!("Connection {connection} is not read directly in Snowflake (settings): the console only talks to those."),
                    format!("La connexion {connection} n'est pas lue en direct dans Snowflake (réglages) : la console ne s'adresse qu'à celles-là."),
                ),
            ));
        }
        let ran = within(120, async {
            let vars = self.variable_sources(&client, project, false).await?;
            let (text, refs, missing) = substitute(sql, &vars.src);
            if !missing.is_empty() {
                return Ok(Err(no(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    {
                        let vars = missing.join("}, ${");
                        tr(
                            format!("Without a value for ${{{vars}}}, the text is not the one DSS would send: it is not sent."),
                            format!("Sans valeur pour ${{{vars}}}, le texte n'est pas celui que DSS enverrait : il n'est pas envoyé."),
                        )
                    },
                )));
            }
            let run = RunRequest { unbounded, writes, ..Default::default() };
            let tt = TypedText { typed: sql.to_string(), vars: vars.src, text };
            Ok(run_text(&client, project, "console", target, tt, refs, &run, true).await)
        })
        .await;
        ran.unwrap_or_else(|e| Err(failed(&e)))
    }
}

/// A dataset's table, as a first line of SQL.
#[derive(Serialize)]
pub(crate) struct ConsoleTable {
    pub(crate) connection: String,
    pub(crate) sql: String,
}

/// `console_table`, for the page.
pub(crate) async fn handle_console_table(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    match s.console_table(param(&q, "instance"), param(&q, "project"), param(&q, "name")).await {
        Ok(t) => ok(&t),
        Err((status, e)) => json(status, &e),
    }
}

impl Server {
    /// What to type to look at a dataset: its table as the connection names
    /// it, variables replaced. It refuses, with the reason, rather than
    /// writing a name that is not one — a dataset defined by a query, a table
    /// that needs a variable this window cannot read, a connection that is
    /// not read directly.
    pub(crate) async fn console_table(&self, instance: &str, project: &str, name: &str) -> Result<ConsoleTable, (StatusCode, ErrorResponse)> {
        let said = |status, error: String| (status, ErrorResponse { error, hint: String::new() });
        let (project, name) = (project.trim(), name.trim());
        if project.is_empty() || name.is_empty() {
            return Err(said(StatusCode::BAD_REQUEST, tr("project and name parameters required", "paramètres project et name requis").into()));
        }
        let client = self.client(instance).map_err(|e| said(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
        let (cfg, why) = self.console_config();
        if !why.is_empty() {
            return Err(said(StatusCode::UNPROCESSABLE_ENTITY, why));
        }
        let read = within(30, async {
            let defs = self.definitions_of(&client, project, &[name.to_string()]).await?;
            let vars = self.variable_sources(&client, project, false).await?;
            Ok((defs, vars))
        })
        .await;
        let (defs, vars) = read.map_err(|e| failure(&e, format!("{e:#}")))?;
        let Some(def) = defs.get(name) else {
            return Err(said(StatusCode::UNPROCESSABLE_ENTITY, tr(format!("The definition of {name} could not be read."), format!("La définition de {name} n'a pas pu être lue."))));
        };
        let plan = plan_table(def, &vars.src).map_err(|reason| said(StatusCode::UNPROCESSABLE_ENTITY, tr(format!("{name} has no table to query: {reason}."), format!("{name} n'a pas de table à interroger : {reason}."))))?;
        let named = cfg.connections.iter().any(|c| c.trim().eq_ignore_ascii_case(&plan.target.connection));
        if !plan.target.r#type.eq_ignore_ascii_case("Snowflake") || !named {
            return Err(said(
                StatusCode::UNPROCESSABLE_ENTITY,
                {
                    let (conn, ty) = (&plan.target.connection, &plan.target.r#type);
                    tr(
                        format!("{name} is on connection {conn} ({ty}), which is not read directly in Snowflake: the console does not talk to it."),
                        format!("{name} est sur la connexion {conn} ({ty}), qui n'est pas lue en direct dans Snowflake : la console ne s'y adresse pas."),
                    )
                },
            ));
        }
        Ok(ConsoleTable { connection: plan.target.connection, sql: format!("SELECT *\nFROM {}", plan.table) })
    }
}

#[cfg(test)]
mod tests;
