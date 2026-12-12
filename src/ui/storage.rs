//! Changing where several datasets live. The plan and the write are split the
//! way the deletion and the zone move are, for the same reason: what forty
//! datasets are about to become is read before anything is written, and the
//! write then does exactly what the plan named.

use crate::i18n::tr;
use std::collections::HashSet;

use reqwest::StatusCode;
use serde::Serialize;

use super::datasets::dataset_read_only;
use super::history::{Answer, failed};
use super::{ErrorResponse, Server, project_key, within};
use crate::dss::Client;
use crate::dss::storage::{self, StorageEdit, StoragePlan, StorageResult, StorageWrite};
use crate::model::NodeKind;

/// A plan, with whether this instance takes it.
#[derive(Serialize)]
pub(crate) struct StoragePlanResponse {
    #[serde(flatten)]
    pub plan: StoragePlan,
    pub editable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Dataset by dataset, how the write went.
#[derive(Serialize)]
pub(crate) struct StorageResultResponse {
    pub project: String,
    pub results: Vec<StorageResult>,
    pub done: usize,
}

fn said<T>(status: StatusCode, error: String) -> Answer<T> {
    Err((status, ErrorResponse { error, hint: String::new() }))
}

impl Server {
    /// What `edits` would do to `objects`, read off the project's graph and
    /// definitions, with whether this instance takes it.
    pub(crate) async fn storage_plan(&self, client: &Client, project: &str, objects: &[String], edits: &[StorageEdit]) -> Answer<StoragePlanResponse> {
        let read = within(60, async {
            let (graph, defs) = tokio::try_join!(self.graph_for(client, project), client.list_datasets(project))?;
            // What the instance says of its connections is a check, not the
            // plan: an account refused the listing still gets a plan, with
            // the checks it could not make said in it.
            let instance = client.instance_connections(&storage::dataset_types(&graph, &defs, objects)).await;
            Ok((graph, defs, instance))
        });
        let (graph, defs, instance) = read.await.map_err(failed)?;
        let plan = match storage::plan_storage(&graph, &defs, objects, edits, &instance) {
            Ok(p) => p,
            Err(e) => return said(StatusCode::BAD_REQUEST, format!("{e:#}")),
        };
        let reason = dataset_read_only(client.instance()).unwrap_or_default();
        Ok(StoragePlanResponse { plan, editable: reason.is_empty(), reason })
    }

    /// Writes what a plan named, each name checked against the flow.
    pub(crate) async fn apply_storage(&self, client: &Client, project: &str, writes: &[StorageWrite]) -> Answer<StorageResultResponse> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return said(StatusCode::FORBIDDEN, reason);
        }
        let graph = within(300, self.graph_for(client, project)).await.map_err(failed)?;
        // What is written is one of this project's own datasets, whatever
        // the body says.
        let own: HashSet<&str> =
            graph.nodes.iter().filter(|n| n.kind == NodeKind::Dataset && n.foreign_project.is_empty()).map(|n| n.name.as_str()).collect();
        let mut seen = HashSet::new();
        for w in writes {
            if !own.contains(w.name.as_str()) {
                return said(StatusCode::BAD_REQUEST, tr(format!("{} is not a dataset of this project", w.name), format!("{} n'est pas un dataset de ce projet", w.name)));
            }
            if !seen.insert(&w.name) || w.fields.is_empty() {
                return said(StatusCode::BAD_REQUEST, tr(format!("{}: empty or duplicate write", w.name), format!("{} : écriture vide ou en double", w.name)));
            }
        }

        // No deadline over the batch: each request has the client's own, and
        // a batch cut short could not say which of its writes went through.
        let results = client.apply_storage(project, writes).await;
        let done: Vec<&str> = results.iter().filter(|r| r.error.is_empty()).map(|r| r.name.as_str()).collect();
        // A connection shows on a card and in the inspector's lines, so
        // whatever went through leaves the cached flow describing a project
        // that is gone.
        if !done.is_empty() {
            self.forget(&project_key(client, project));
            crate::journal!("ui: storage changed on {}/{}: {}", client.instance().name, project, done.join(", "));
        }
        let done = done.len();
        Ok(StorageResultResponse { project: project.to_string(), results, done })
    }
}
