//! Deleting, and moving between zones.
//!
//! Deleting is split the way it is in dss, and for the same reason: the plan
//! reads and writes nothing, so the panel can show the whole of what a
//! deletion means — including the recipe it has to take with it and the
//! recipes it will break — before anything irreversible is offered. The POST
//! then deletes exactly what the plan named and nothing else.
//!
//! Moving is here because it is the other half of the same idea: both change
//! the shape of the flow rather than the contents of one object, and both end
//! in the same cache being dropped.
//!
//! No deadline is laid over a write here: each request has the client's own,
//! and a write cut short could not say what had already gone through.

use crate::i18n::tr;
use std::collections::HashMap;

use reqwest::StatusCode;
use serde::Serialize;

use super::datasets::dataset_read_only;
use super::flow::{Forbidden, Refusal};
use super::history::Answer;
use super::{ErrorResponse, Server, failure, project_key, within};
use crate::dss::Client;
use crate::dss::delete::RemovalItem;
use crate::dss::zones::{self, ZoneRef};
use crate::model::DEFAULT_ZONE_ID;

/// What is gone.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoveResult {
    pub project: String,
    pub deleted: Vec<String>,
    pub drop_data: bool,
}

impl Server {
    /// Carries out a removal plan's `objects`, their tables too when
    /// `drop_data` says so.
    pub(crate) async fn remove(&self, client: &Client, project: &str, objects: &[RemovalItem], drop_data: bool) -> anyhow::Result<RemoveResult> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return Err(Forbidden(reason).into());
        }
        let (deleted, res) = client.remove(project, objects, drop_data).await;
        // Whatever went is gone, failure or not, so the cached flow is wrong
        // either way — dropped before the error is reported rather than after.
        if !deleted.is_empty() {
            let key = project_key(client, project);
            self.invalidate(&key);
            crate::journal!("ui: deleted on {}: {} (data: {})", key, deleted.join(", "), drop_data);
        }
        res?;
        Ok(RemoveResult { project: project.into(), deleted, drop_data })
    }
}

// ---- zones ----

/// What moved, and where to.
#[derive(Serialize)]
pub(crate) struct ZoneMoveResult {
    pub project: String,
    pub zone: String,
    pub name: String,
    pub moved: Vec<String>,
}

impl Server {
    /// Puts `objects` in `zone`, or in a new zone called `new_zone` made for
    /// them.
    pub(crate) async fn move_to_zone(&self, client: &Client, project: &str, zone: &str, new_zone: &str, objects: &[String]) -> anyhow::Result<ZoneMoveResult> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return Err(Forbidden(reason).into());
        }
        // The kinds come from the graph rather than from the request: what an
        // object is decides what DSS is told it is, and a caller should not
        // be able to get that wrong from the other side of an HTTP boundary.
        let graph = within(60, self.graph_for(client, project)).await?;
        let by_ref: HashMap<&str, _> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut refs: Vec<ZoneRef> = Vec::with_capacity(objects.len());
        for id in objects {
            let Some(node) = by_ref.get(id.as_str()) else {
                return Err(Refusal(anyhow::anyhow!("{}", tr(format!("{id} is not in this project's flow"), format!("{id} n'est pas dans le flow de ce projet")))).into());
            };
            refs.push(zones::zone_ref_for(project, node).map_err(Refusal)?);
        }

        let mut result = ZoneMoveResult { project: project.into(), zone: zone.into(), name: String::new(), moved: vec![] };
        if !new_zone.is_empty() {
            let z = client.create_zone(project, new_zone, &zones::zone_color_for(&graph.zones)).await?;
            (result.zone, result.name) = (z.id, z.name);
        }
        let (moved, res) = client.move_to_zone(project, &result.zone, &refs).await;
        result.moved = moved;
        // A zone change moves every object in it, so the layout on screen is
        // not the project's shape any more — and a new zone changes it even
        // when nothing moved into it yet.
        let key = project_key(client, project);
        self.forget(&key);
        res?;
        crate::journal!("ui: {} moved to zone {} of {}", result.moved.join(", "), result.zone, key);
        Ok(result)
    }
}

impl Server {
    /// What moving `objects` into `zone`, or into a new zone `new_zone`,
    /// would do, read off the project's graph.
    pub(crate) async fn zone_plan(&self, client: &Client, project: &str, zone: &str, new_zone: &str, objects: &[String]) -> Answer<zones::ZonePlan> {
        let graph = within(60, self.graph_for(client, project)).await.map_err(|e| failure(&e, format!("{e:#}")))?;
        zones::plan_zone_move(&graph, zone, new_zone, objects).or_else(|e| said(StatusCode::BAD_REQUEST, format!("{e:#}")))
    }
}

/// What was done, zone by zone, in the order asked.
#[derive(Serialize)]
pub(crate) struct ZoneEditResult {
    pub zone: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    pub changed: bool,
    pub done: Vec<String>,
}

fn said<T>(status: StatusCode, error: String) -> Answer<T> {
    Err((status, ErrorResponse { error, hint: String::new() }))
}

impl Server {
    /// Renames or recolours zones. Each change is applied to what the
    /// instance returned for that zone, read again here, never to a body the
    /// caller was holding: a zone saved from two fields would lose the rest.
    ///
    /// Several zones are handled one after the other, and a failure stops
    /// there and says so: DSS has nothing transactional to offer, and
    /// reporting the whole batch as failed while half of it went through
    /// would be the wrong answer.
    pub(crate) async fn edit_zones(&self, client: &Client, project: &str, ids: &[String], name: &str, color: &str) -> Answer<ZoneEditResult> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return said(StatusCode::FORBIDDEN, reason);
        }
        let key = project_key(client, project);
        let mut result = ZoneEditResult { zone: ids[0].clone(), name: String::new(), color: String::new(), changed: false, done: vec![] };
        for id in ids {
            let res = async {
                let mut settings = client.zone_settings(project, id).await?;
                let changed = match zones::edit_zone(&mut settings, name, color) {
                    Ok(c) => c,
                    Err(e) => return Ok(Err(format!("{e:#}"))),
                };
                if changed {
                    client.save_zone(project, id, &settings).await?;
                    result.changed = true;
                }
                if ids.len() == 1 {
                    let field = |k: &str| settings.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    (result.name, result.color) = (field("name"), field("color"));
                }
                anyhow::Ok(Ok(()))
            };
            match within(60, res).await {
                Ok(Ok(())) => result.done.push(id.clone()),
                Ok(Err(refused)) => return said(StatusCode::BAD_REQUEST, refused),
                Err(e) => {
                    self.forget(&key);
                    let n = result.done.len();
                    let msg = tr(format!("zone {id}: {e:#} ({n} saved before)"), format!("zone {id} : {e:#} ({n} enregistrée(s) avant)"));
                    return Err(failure(&e, msg));
                }
            }
        }
        if result.changed {
            self.forget(&key);
            crate::journal!("ui: zone(s) {} of {} saved", result.done.join(", "), key);
        }
        Ok(result)
    }

    /// Deletes zones, one after the other; their objects go back to the
    /// default zone, which is never deleted: they would have nowhere to go.
    pub(crate) async fn delete_zones(&self, client: &Client, project: &str, ids: &[String]) -> Answer<ZoneEditResult> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return said(StatusCode::FORBIDDEN, reason);
        }
        if ids.iter().any(|id| id == DEFAULT_ZONE_ID) {
            return said(StatusCode::BAD_REQUEST, tr("the default zone cannot be deleted: its objects would have nowhere to go", "la zone par défaut ne se supprime pas : ses objets n'auraient nulle part où aller").into());
        }
        let key = project_key(client, project);
        let mut result = ZoneEditResult { zone: ids[0].clone(), name: String::new(), color: String::new(), changed: false, done: vec![] };
        for id in ids {
            if let Err(e) = within(60, client.delete_zone(project, id)).await {
                self.forget(&key);
                let n = result.done.len();
                let msg = tr(format!("zone {id}: {e:#} ({n} deleted before)"), format!("zone {id} : {e:#} ({n} supprimée(s) avant)"));
                return Err(failure(&e, msg));
            }
            result.done.push(id.clone());
        }
        self.forget(&key);
        crate::journal!("ui: zone(s) {} deleted from {}", result.done.join(", "), key);
        Ok(result)
    }
}
