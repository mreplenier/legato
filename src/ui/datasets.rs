//! A dataset's settings, and the renames of datasets and recipes.

use crate::i18n::tr;
use reqwest::StatusCode;
use serde::Serialize;

use super::history::{Answer, failed};
use super::{ErrorResponse, Server, now_rfc3339, project_key, read_only, within};
use crate::config::Instance;
use crate::dss::build::DatasetMetrics;
use crate::dss::datasets::DatasetSettings;

/// A dataset's settings and what may be done with them.
///
/// Connections come with it rather than from a second request: the panel
/// needs them the moment it opens, and they are the project's own — a dataset
/// being re-pointed is nearly always moving to a connection the project
/// already uses.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DatasetResponse {
    pub(crate) project: String,
    pub(crate) settings: DatasetSettings,
    /// What DSS last computed about the dataset: when it was built, how long
    /// that took, how many rows it holds. Fetched alongside the settings
    /// because the one panel that wants it already asks for these.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) metrics: Option<DatasetMetrics>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) connections: Vec<String>,
    pub(crate) editable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) saved_at: String,
}

/// Why a dataset's settings may not be changed, in one place. Same rule as a
/// build and a recipe save.
pub(crate) fn dataset_read_only(inst: &Instance) -> Option<String> {
    (!inst.writable()).then(|| {
        let (name, role) = (&inst.name, inst.role.as_str());
        tr(
            format!("Instance {name} is read-only (role {role}): its objects are changed from the design node."),
            format!("L'instance {name} est en lecture seule (rôle {role}) : ses objets se modifient depuis le nœud de design."),
        )
    })
}

pub(crate) fn saved_response(project: &str, settings: DatasetSettings) -> DatasetResponse {
    DatasetResponse {
        project: project.to_string(),
        settings,
        metrics: None,
        connections: vec![],
        editable: true,
        reason: String::new(),
        saved_at: now_rfc3339(),
    }
}

impl Server {
    /// A dataset's settings, its metrics and the project's connections.
    pub(crate) async fn dataset(&self, client: &crate::dss::Client, project: &str, name: &str) -> anyhow::Result<DatasetResponse> {
        // Three independent reads, asked together: one after the other, the
        // panel waited three round trips, the last of them a listing of every
        // dataset. A project whose datasets cannot be listed is not a failure
        // of this panel: the settings are on screen, and the suggestions are
        // a convenience.
        let (settings, metrics, connections) = tokio::join!(
            within(30, client.dataset_settings(project, name)),
            client.dataset_metrics(project, name),
            within(30, client.project_connections(project)),
        );
        let reason = dataset_read_only(client.instance());
        Ok(DatasetResponse {
            project: project.to_string(),
            settings: settings?,
            metrics: Some(metrics),
            connections: connections.unwrap_or_default(),
            editable: reason.is_none(),
            reason: reason.unwrap_or_default(),
            saved_at: String::new(),
        })
    }

    /// Writes a dataset's settings and answers them as DSS then holds them.
    pub(crate) async fn save_dataset(&self, client: &crate::dss::Client, project: &str, name: &str, settings: &DatasetSettings) -> Answer<DatasetResponse> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return Err((StatusCode::FORBIDDEN, ErrorResponse { error: reason, hint: String::new() }));
        }
        within(30, client.save_dataset_settings(project, name, settings)).await.map_err(failed)?;
        // A connection change shows in the flow — it is what a dataset's card
        // is coloured and labelled by — so the cached graph no longer
        // describes the project it came from.
        self.forget(&project_key(client, project));
        let settings = within(30, client.dataset_settings(project, name)).await.map_err(failed)?;
        crate::journal!("ui: settings of {project}/{name} saved on {}", client.instance().name);
        Ok(saved_response(project, settings))
    }

    /// Renames a dataset and everything that points at it.
    pub(crate) async fn rename_dataset(&self, client: &crate::dss::Client, project: &str, name: &str, new_name: &str) -> Answer<DatasetResponse> {
        if let Some(reason) = dataset_read_only(client.instance()) {
            return Err((StatusCode::FORBIDDEN, ErrorResponse { error: reason, hint: String::new() }));
        }
        within(60, client.rename_dataset(project, name, new_name)).await.map_err(failed)?;
        // Every recipe around it has just been rewritten, so nothing cached
        // about this project is true any more — neither the graph nor the
        // column index.
        let key = project_key(client, project);
        self.forget(&key);
        self.forget_columns(&key);
        let settings = within(30, client.dataset_settings(project, new_name)).await.map_err(failed)?;
        crate::journal!("ui: {project}/{name} renamed to {new_name} on {}", client.instance().name);
        Ok(saved_response(project, settings))
    }

    /// Renames a recipe: DSS moves its code, files and history with it.
    pub(crate) async fn rename_recipe(&self, client: &crate::dss::Client, project: &str, name: &str, new_name: &str) -> anyhow::Result<()> {
        if let Some(reason) = read_only(client.instance()) {
            return Err(super::flow::Forbidden(reason).into());
        }
        client.rename_recipe(project, name, new_name).await?;
        // The graph names the recipe by id; the column index does not, and stays.
        self.forget(&project_key(client, project));
        crate::journal!("ui: recipe {project}/{name} renamed to {new_name} on {}", client.instance().name);
        Ok(())
    }
}
