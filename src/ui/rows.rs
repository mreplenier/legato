//! A dataset's rows: read, counted, and compared with another instance's.
//!
//! Every read decides here where it goes. A table on a database this client
//! can write SQL for is asked directly — through DSS's query API, on the
//! dataset's own connection — whenever the question is one the database
//! answers better: a filter, an order, a draw at random. Everything else, and
//! anything the database path refuses or fails on, goes through DSS's data
//! endpoint, and the answer says which one it was and why.

use crate::i18n::tr;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;

use super::history::{Answer, failed};
use super::{ErrorResponse, Params, Server, bad, dss_message, fail, json, ok, param, within};
use crate::dss::data::{DataSample, DatasetRead, ReadSource, SAMPLE_LIMIT};
use crate::dss::datadiff::{DataDiff, compare_rows, key_candidates, missing_keys};
use crate::dss::rowfilter::{FilterTerm, filter_formula};
use crate::dss::tablesql::{ReadSpec, SortKey, TablePlan, plan_table};
use crate::dss::variables::VarSources;
use crate::dss::{self, Client, Column};

/// A refusal, with the status it is answered with, or a failure of DSS.
pub(crate) enum RowsError {
    Refused(StatusCode, String),
    Dss(anyhow::Error),
}

impl From<anyhow::Error> for RowsError {
    fn from(e: anyhow::Error) -> Self {
        RowsError::Dss(e)
    }
}

impl RowsError {
    /// The words a panel says of it, with DSS's hint when it has one.
    pub(crate) fn said(&self) -> String {
        match self {
            RowsError::Refused(_, msg) => msg.clone(),
            RowsError::Dss(e) => super::failure(e, format!("{e:#}")).1.said(),
        }
    }
}

fn answer(e: RowsError) -> Response {
    match e {
        RowsError::Refused(status, msg) => json(status, &ErrorResponse { error: msg, hint: String::new() }),
        RowsError::Dss(e) => fail(&e),
    }
}

/// What a read of a dataset needs to know about it.
pub(crate) struct DatasetSource {
    pub schema: Vec<Column>,
    pub plan: Option<TablePlan>,
    /// Why `plan` is `None`.
    pub why: String,
    /// The definition declares no schema and the columns were read from the
    /// table itself; `no_schema`, that it declares none and they could not be
    /// (it says why).
    from_table: bool,
    no_schema: String,
}

/// A read of a dataset whose schema was never computed.
fn no_schema_note() -> &'static str {
    tr(
        "This dataset has no schema in DSS (never computed): the columns and rows come straight from the table.",
        "Ce dataset n'a pas de schéma dans DSS (jamais calculé) : les colonnes et les lignes viennent directement de la table.",
    )
}

fn has_column(schema: &[Column], name: &str) -> bool {
    schema.iter().any(|c| c.name == name)
}

fn header_of(s: &DataSample) -> Vec<String> {
    s.columns.iter().map(|c| c.name.clone()).collect()
}

/// Rows read under one header put into another's column order.
fn reorder(from: &[String], rows: Vec<Vec<String>>, to: &[String]) -> Vec<Vec<String>> {
    let pos: std::collections::HashMap<&str, usize> = from.iter().enumerate().map(|(i, h)| (h.as_str(), i)).collect();
    rows.into_iter()
        .map(|row| to.iter().map(|h| pos.get(h.as_str()).and_then(|&i| row.get(i)).cloned().unwrap_or_default()).collect())
        .collect()
}

impl Server {
    /// A dataset's rows as `spec` asks for them, wherever they are best read.
    pub(crate) async fn dataset_rows(&self, client: &Client, project: &str, name: &str, spec: &ReadSpec) -> Result<DatasetRead, RowsError> {
        tokio::time::timeout(std::time::Duration::from_secs(90), async {
            let src = self.dataset_source(client, project, name).await?;
            self.read_from(client, project, name, &src, spec).await
        })
        .await
        .unwrap_or_else(|_| Err(RowsError::Dss(anyhow::anyhow!("context deadline exceeded"))))
    }

    pub(crate) async fn dataset_source(&self, client: &Client, project: &str, name: &str) -> anyhow::Result<DatasetSource> {
        let def = client.dataset(project, name).await?;
        // Without the variables a table name with ${…} in it cannot be
        // written; one without any still can, and the plan says which.
        let vars = self
            .variable_sources(client, project, false)
            .await
            .map(|e| e.src)
            .unwrap_or_else(|_| VarSources { project: project.into(), ..Default::default() });
        let (mut plan, why) = match plan_table(&def, &vars) {
            Ok(p) => (Some(p), String::new()),
            Err(why) => (None, why),
        };
        let mut src = DatasetSource { schema: dss::tablesql::schema_of(&def), plan: None, why, from_table: false, no_schema: String::new() };
        // A table pointed at and never built has no schema in DSS, and DSS's
        // data endpoint reads through that schema: it gave nothing. The table
        // knows its columns, so it is asked.
        if src.schema.is_empty() {
            match plan.as_mut() {
                None => src.no_schema = src.why.clone(),
                Some(p) => match client.table_columns(project, p).await {
                    Ok(cols) => {
                        src.schema = cols;
                        src.from_table = true;
                    }
                    Err(e) => src.no_schema = tr(format!("the table could not be queried: {}", dss_message(&e)), format!("la table n'a pas pu être interrogée : {}", dss_message(&e))),
                },
            }
        }
        src.plan = plan;
        Ok(src)
    }

    /// A dataset read as `spec` asks, from the database when that is the
    /// better place and possible, from DSS otherwise.
    pub(crate) async fn read_from(&self, client: &Client, project: &str, name: &str, src: &DatasetSource, spec: &ReadSpec) -> Result<DatasetRead, RowsError> {
        // A term that does not fit the schema is refused before anything is
        // sent, so that it reads as what it is rather than as DSS failing.
        if let Err(e) = filter_formula(&spec.filter, &src.schema) {
            return Err(RowsError::Refused(StatusCode::BAD_REQUEST, format!("{e:#}")));
        }
        let missing = spec.sort.iter().map(|s| &s.column).chain(&spec.columns).find(|c| !has_column(&src.schema, c));
        if let Some(c) = missing {
            return Err(RowsError::Refused(StatusCode::BAD_REQUEST, tr(format!("column {c} is not in the dataset's schema"), format!("la colonne {c} n'est pas dans le schéma du dataset"))));
        }

        // Without a schema in DSS, its data endpoint has nothing to read
        // through: the table is the only place the rows can come from. And a
        // connection read directly is read directly for everything, the first
        // rows included: that is what was set up, and DSS's data endpoint would
        // read the same table through other rights.
        let mut wants_db = !spec.filter.is_empty() || spec.sort.is_some() || spec.random || src.from_table;
        if let Some(p) = &src.plan
            && !client.direct_name(&p.target).is_empty()
        {
            wants_db = true;
        }
        let mut fallback = String::new();
        let refused_key = src.plan.as_ref().map(|p| format!("{}/{}", client.instance().name, p.target.connection));
        if let Some(k) = &refused_key
            && wants_db
            && let Some(why) = self.sql_refused.lock().unwrap().get(k)
        {
            fallback = why.clone();
        }
        match &src.plan {
            Some(p) if wants_db && fallback.is_empty() => match client.dataset_table_sample(project, p, SAMPLE_LIMIT, spec).await {
                Ok(mut res) => {
                    if src.from_table {
                        res.sample.notes.insert(0, no_schema_note().into());
                    }
                    return Ok(res);
                }
                Err(e) => {
                    if dss::is_forbidden(&e) {
                        fallback = tr(format!("the key is not allowed to query connection {}", p.target.connection), format!("la clé n'a pas le droit d'interroger la connexion {}", p.target.connection));
                        self.sql_refused.lock().unwrap().insert(refused_key.clone().unwrap(), fallback.clone());
                    } else {
                        fallback = tr(format!("the database could not be queried directly: {}", dss_message(&e)), format!("la base n'a pas pu être interrogée directement : {}", dss_message(&e)));
                    }
                    crate::journal!("ui: direct read of {project}/{name} refused, read through DSS: {e:#}");
                }
            },
            None if wants_db => fallback = src.why.clone(),
            _ => {}
        }

        // Through DSS: it does not sort, and whether it applies its sampling
        // before or after its filter is not documented — the two together
        // would be rows nobody could describe.
        let mut dss_spec = spec.clone();
        dss_spec.sort = None;
        if spec.random && !spec.filter.is_empty() {
            return Err(RowsError::Refused(
                StatusCode::UNPROCESSABLE_ENTITY,
                tr(
                    format!("Random draw and filter together: only when the database can be queried directly ({fallback})."),
                    format!("Tirage au hasard et filtre ensemble : seulement quand la base peut être interrogée directement ({fallback})."),
                ),
            ));
        }
        let mut res = match client.dataset_sample(project, name, &src.schema, SAMPLE_LIMIT, &dss_spec).await {
            Ok(r) => r,
            Err(e) if src.schema.is_empty() => {
                let why = if src.no_schema.is_empty() { &fallback } else { &src.no_schema };
                return Err(RowsError::Refused(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    {
                        let said = dss_message(&e);
                        tr(
                            format!("This dataset has no schema in DSS — it was never computed — and its table could not be read directly ({why}): DSS does not read its rows ({said}). Computing the schema from the script that writes it, or in DSS, will make it readable."),
                            format!("Ce dataset n'a pas de schéma dans DSS — il n'a jamais été calculé — et sa table ne s'est pas laissé lire directement ({why}) : DSS n'en lit pas les lignes ({said}). Calculer le schéma depuis le script qui l'écrit, ou dans DSS, le rendra lisible."),
                        )
                    },
                ));
            }
            Err(e) => return Err(e.into()),
        };
        if src.schema.is_empty() && !res.sample.columns.is_empty() {
            res.sample.notes.insert(
                0,
                tr(
                    "This dataset has no schema in DSS: the columns are those DSS returned with the rows, without their type.",
                    "Ce dataset n'a pas de schéma dans DSS : les colonnes sont celles que DSS a rendues avec les lignes, sans leur type.",
                )
                .into(),
            );
        }
        res.source.fallback = fallback.clone();
        if client.has_direct() {
            res.source.why = match &src.plan {
                None => src.why.clone(),
                Some(_) if !fallback.is_empty() => fallback.clone(),
                Some(p) => tr(format!("connection {} is not in the direct-read settings", p.target.connection), format!("la connexion {} n'est pas dans les réglages de lecture directe", p.target.connection)),
            };
        }
        res.queryable = src.plan.is_some() && fallback.is_empty();
        if src.plan.is_none() {
            res.query_note = src.why.clone();
        } else if !fallback.is_empty() {
            res.query_note = fallback.clone();
        }
        if spec.sort.is_some() {
            res.sample
                .notes
                .insert(0, tr(format!("The database could not sort ({fallback}): the rows read are sorted, on screen."), format!("Le tri n'a pas pu être fait par la base ({fallback}) : ce sont les lignes lues qui sont triées, à l'écran.")));
        }
        Ok(res)
    }
}

/// The spec a page sends: JSON in the `spec` parameter.
fn read_spec_of(q: &Params) -> Result<ReadSpec, RowsError> {
    match param(q, "spec") {
        "" => Ok(ReadSpec::default()),
        raw => serde_json::from_str(raw).map_err(|e| RowsError::Refused(StatusCode::BAD_REQUEST, format!("lecture illisible : {e}"))),
    }
}

pub(crate) async fn handle_dataset_data(State(s): State<Server>, q: Params) -> Response {
    let (project, name) = (param(&q, "project").trim(), param(&q, "name").trim());
    if project.is_empty() || name.is_empty() {
        return bad(tr("project and name parameters required", "paramètres project et name requis"));
    }
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    let spec = match read_spec_of(&q) {
        Ok(s) => s,
        Err(e) => return answer(e),
    };
    match s.dataset_rows(&client, project, name, &spec).await {
        Ok(res) => ok(&res),
        Err(e) => answer(e),
    }
}

/// How many rows pass a filter, counted by the database.
#[derive(Serialize)]
pub(crate) struct CountResponse {
    pub count: i64,
    sql: String,
}

/// Counts the rows of a dataset — those that pass the filter — in its
/// database. Only there: DSS's data endpoint would have to stream the whole
/// dataset to count it, and its own record count is a metric computed at some
/// point in the past, which is another answer.
pub(crate) async fn handle_dataset_count(State(s): State<Server>, q: Params) -> Response {
    let (project, name) = (param(&q, "project").trim(), param(&q, "name").trim());
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    let spec = match read_spec_of(&q) {
        Ok(s) => s,
        Err(e) => return answer(e),
    };
    super::history::answer(s.dataset_count(&client, project, name, &spec.filter).await)
}

impl Server {
    /// How many rows of a dataset pass `filter`, counted in its database.
    pub(crate) async fn dataset_count(&self, client: &Client, project: &str, name: &str, filter: &[FilterTerm]) -> Answer<CountResponse> {
        let src = within(120, self.dataset_source(client, project, name)).await.map_err(failed)?;
        let refuse = |status, error| Err((status, ErrorResponse { error, hint: String::new() }));
        let Some(plan) = &src.plan else {
            return refuse(StatusCode::UNPROCESSABLE_ENTITY, tr(format!("Count impossible: {}.", src.why), format!("Comptage impossible : {}.", src.why)));
        };
        if let Err(e) = filter_formula(filter, &src.schema) {
            return refuse(StatusCode::BAD_REQUEST, format!("{e:#}"));
        }
        let (n, sql) = client.table_count(project, plan, filter).await;
        match n {
            Ok(count) => Ok(CountResponse { count, sql }),
            Err(e) if dss::is_forbidden(&e) => Err(failed(e)),
            Err(e) => Err((StatusCode::BAD_GATEWAY, ErrorResponse { error: tr(format!("The count failed: {}", dss_message(&e)), format!("Le comptage a échoué : {}", dss_message(&e))), hint: sql })),
        }
    }
}

/// A dataset's rows compared on two instances.
#[derive(Serialize)]
pub(crate) struct DataDiffResponse {
    #[serde(flatten)]
    pub diff: DataDiff,
    pub here: String,
    pub there: String,
    pub summary: String,
    candidates: Vec<String>,
    pub sources: [ReadSource; 2],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Reads the same rows of one dataset on two instances and matches them by
/// key. The rows read on one side only are then asked of the other directly,
/// so that « missing » is said only of a row the other side, asked, did not
/// have.
pub(crate) async fn handle_data_diff(State(s): State<Server>, q: Params) -> Response {
    let (project, name, against) = (param(&q, "project").trim(), param(&q, "name").trim(), param(&q, "against").trim());
    if project.is_empty() || name.is_empty() || against.is_empty() {
        return bad(tr("project, name and against parameters required", "paramètres project, name et against requis"));
    }
    let here = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    let there = match s.client(against) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    let spec = match read_spec_of(&q) {
        Ok(s) => s,
        Err(e) => return answer(e),
    };
    match s.data_diff(&here, &there, project, name, spec, param(&q, "key").trim().to_string()).await {
        Ok(resp) => ok(&resp),
        Err(e) => answer(e),
    }
}

impl Server {
    /// The rows `spec` filters, read on both instances and matched by `key`
    /// (the first column fit for it when empty).
    pub(crate) async fn data_diff(&self, here: &Client, there: &Client, project: &str, name: &str, mut spec: ReadSpec, key: String) -> Result<DataDiffResponse, RowsError> {
        // The comparison is of rows, not of what is on screen: every column,
        // and neither a draw at random — two draws are two different sets —
        // nor a chosen order, which the key replaces.
        spec.columns.clear();
        spec.random = false;
        spec.sort = None;
        tokio::time::timeout(std::time::Duration::from_secs(120), diff_rows(self, here, there, project, name, spec, key))
            .await
            .unwrap_or_else(|_| Err(RowsError::Dss(anyhow::anyhow!("context deadline exceeded"))))
    }
}

/// An error of the other instance, named as such.
fn on(there: &Client, e: RowsError) -> RowsError {
    match e {
        // Written "prod : …" as the Go client wrote it: the context and the
        // error are joined with ": ".
        RowsError::Dss(e) => RowsError::Dss(e.context(format!("{} ", there.instance().name))),
        refused => refused,
    }
}

async fn diff_rows(
    s: &Server,
    here: &Client,
    there: &Client,
    project: &str,
    name: &str,
    spec: ReadSpec,
    mut key: String,
) -> Result<DataDiffResponse, RowsError> {
    // Each step reads both instances at once: they are two different servers,
    // and every step waits on the slower of the two anyway.
    let (here_src, there_src) = tokio::join!(s.dataset_source(here, project, name), s.dataset_source(there, project, name));
    let here_src = here_src?;
    let there_src = match there_src {
        Ok(src) => src,
        Err(e) if dss::is_not_found(&e) => {
            return Err(RowsError::Refused(StatusCode::NOT_FOUND, tr(format!("dataset {name} cannot be found on {}", there.instance().name), format!("le dataset {name} est introuvable sur {}", there.instance().name))));
        }
        Err(e) => return Err(e.into()),
    };
    let both_tables = here_src.plan.is_some() && there_src.plan.is_some();

    // Sorted by the key on both sides when both databases can be asked: the
    // two reads then cover the same keys, and few need asking twice.
    let at = Ctx { s, project, name, spec: &spec, both_tables };
    let (here_rows, there_rows) = if !key.is_empty() {
        if !has_column(&here_src.schema, &key) || !has_column(&there_src.schema, &key) {
            return Err(RowsError::Refused(StatusCode::BAD_REQUEST, tr(format!("key {key} is not a column on both sides"), format!("la clé {key} n'est pas une colonne des deux côtés"))));
        }
        at.read_both(here, &here_src, there, &there_src, &key).await?
    } else {
        // The key is chosen from what this side's rows show, so this side is
        // read first; the reads by the key follow, on both at once.
        let first = at.read(here, &here_src, "").await?;
        let candidates = key_candidates(&first.sample);
        let Some(k) = candidates.first() else {
            return Err(RowsError::Refused(
                StatusCode::UNPROCESSABLE_ENTITY,
                tr(
                    "No column identifies the rows read (always filled, never the same value twice): pick a key.",
                    "Aucune colonne n'identifie les lignes lues (toujours remplie, jamais deux fois la même valeur) : choisir une clé.",
                )
                .into(),
            ));
        };
        key = k.clone();
        if !has_column(&there_src.schema, &key) {
            return Err(RowsError::Refused(
                StatusCode::BAD_REQUEST,
                tr(format!("key {key} is not a column on {}: pick another", there.instance().name), format!("la clé {key} n'est pas une colonne sur {} : en choisir une autre", there.instance().name)),
            ));
        }
        if both_tables {
            at.read_both(here, &here_src, there, &there_src, &key).await?
        } else {
            (first, at.read(there, &there_src, &key).await.map_err(|e| on(there, e))?)
        }
    };

    let candidates = key_candidates(&here_rows.sample);
    let (hh, mut hrows) = (header_of(&here_rows.sample), here_rows.sample.rows.clone());
    let (th, mut trows) = (header_of(&there_rows.sample), there_rows.sample.rows.clone());
    let (ask_there, ask_here) =
        missing_keys(&hh, &hrows, &th, &trows, &key).map_err(|e| RowsError::Refused(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;

    // The lookups: unfiltered, since a row that fails the filter on one side
    // only is a row that changed, not one that is missing.
    let ((found_there, ok_there), (found_here, ok_here)) =
        tokio::join!(at.lookup(there, &there_src, &key, ask_there), at.lookup(here, &here_src, &key, ask_here));
    if let Some((h, rows)) = found_there {
        trows.extend(reorder(&h, rows, &th));
    }
    if let Some((h, rows)) = found_here {
        hrows.extend(reorder(&h, rows, &hh));
    }
    let diff = compare_rows(&hh, &hrows, &th, &trows, &key, &here_src.schema, ok_here, ok_there)
        .map_err(|e| RowsError::Refused(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    let mut notes = vec![];
    if !ok_there || !ok_here {
        notes.push(tr("The rows read on one side only could not be looked for on the other: they stay unchecked.", "Les lignes lues d'un seul côté n'ont pas pu être cherchées de l'autre : elles restent non vérifiées.").into());
    }
    if !here_rows.sample.cut.is_empty() || !there_rows.sample.cut.is_empty() {
        notes.push(tr("Values cut for display are compared on their start only.", "Les valeurs coupées à l'affichage sont comparées sur leur début seulement.").into());
    }
    if !spec.filter.is_empty() {
        notes.push(
            tr(
                "The rows compared are those that pass the filter; a row that passes it on one side only shows as changed.",
                "Les lignes comparées sont celles qui passent le filtre ; une ligne qui ne le passe plus que d'un côté apparaît comme modifiée.",
            )
            .into(),
        );
    }
    let (here_name, there_name) = (here.instance().name.clone(), there.instance().name.clone());
    Ok(DataDiffResponse {
        summary: diff.summary(&here_name, &there_name),
        diff,
        here: here_name,
        there: there_name,
        candidates,
        sources: [here_rows.source, there_rows.source],
        notes,
    })
}

/// What every read of a comparison shares.
struct Ctx<'a> {
    s: &'a Server,
    project: &'a str,
    name: &'a str,
    spec: &'a ReadSpec,
    both_tables: bool,
}

impl Ctx<'_> {
    async fn read(&self, client: &Client, src: &DatasetSource, sort_key: &str) -> Result<DatasetRead, RowsError> {
        let mut sp = self.spec.clone();
        if !sort_key.is_empty() && self.both_tables {
            sp.sort = Some(SortKey { column: sort_key.into(), desc: false });
        }
        let mut res = self.s.read_from(client, self.project, self.name, src, &sp).await?;
        if sp.sort.is_some() && res.sorted.is_none() && !res.sample.notes.is_empty() {
            // One side could not sort after all: its first rows are not the
            // same as the other side's, and the lookups cover the difference.
            res.sample.notes.remove(0);
        }
        Ok(res)
    }

    async fn read_both(
        &self,
        here: &Client,
        here_src: &DatasetSource,
        there: &Client,
        there_src: &DatasetSource,
        key: &str,
    ) -> Result<(DatasetRead, DatasetRead), RowsError> {
        let (h, t) = tokio::join!(self.read(here, here_src, key), self.read(there, there_src, key));
        Ok((h?, t.map_err(|e| on(there, e))?))
    }

    /// The rows of `keys`, asked of one side; `false` when they could not be.
    async fn lookup(&self, client: &Client, src: &DatasetSource, key: &str, keys: Vec<String>) -> (Option<(Vec<String>, Vec<Vec<String>>)>, bool) {
        if keys.is_empty() {
            return (None, true);
        }
        let spec = ReadSpec { filter: vec![FilterTerm { column: key.into(), op: "in".into(), values: keys, ..Default::default() }], ..Default::default() };
        let why = match self.s.read_from(client, self.project, self.name, src, &spec).await {
            Ok(res) if !res.sample.filter.as_ref().is_some_and(|f| f.ignored > 0) && !res.sample.more => {
                return (Some((header_of(&res.sample), res.sample.rows)), true);
            }
            Ok(_) => "<nil>".to_string(),
            Err(RowsError::Dss(e)) => format!("{e:#}"),
            Err(RowsError::Refused(_, m)) => m,
        };
        crate::journal!("ui: looking up the keys of {}/{} on {} impossible: {why}", self.project, self.name, client.instance().name);
        (None, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The other side's lookups come back in its own column order, and are
    // compared in this side's.
    #[test]
    fn rows_read_under_one_header_take_another_ones_order() {
        let from = ["b".to_string(), "a".to_string()];
        let to = ["a".to_string(), "b".to_string(), "c".to_string()];
        let rows = vec![vec!["2".to_string(), "1".to_string()], vec!["4".to_string()]];
        assert_eq!(reorder(&from, rows, &to), vec![vec!["1", "2", ""], vec!["", "4", ""]]);
    }
}
