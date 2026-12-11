//! The landing page's listing, read ahead of the page. The server is up before
//! the window has been made, the WebView started and the modules evaluated;
//! reading the default instance's projects in that time means the first
//! /api/projects finds them on the way or already here, instead of starting a
//! round trip that, on a real instance, takes longer than all of it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;

use super::{CACHE_TTL, Params, Server, Signal, bad, fail, ok, param, within};
use crate::dss::projects::Project;

/// The one read made ahead. It is taken by the first request for its instance
/// and never served twice: after that, the page asks when it wants to know,
/// and an answer older than its question would be a guess.
struct Early {
    done: Signal,
    got: Mutex<Option<(Instant, Option<ProjectsResponse>)>>,
}

#[derive(Default)]
pub(crate) struct Listings(Mutex<HashMap<String, Arc<Early>>>);

#[derive(Serialize, Clone, Debug)]
pub(crate) struct ProjectsResponse {
    pub projects: Vec<Project>,
    pub me: Option<Me>,
}

/// The person behind the API key.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct Me {
    pub login: String,
    /// The display name DSS gives the login as a project owner. DSS says it
    /// nowhere else to an API key, so someone who owns no project has none,
    /// and is greeted by login rather than by a name made up from it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

pub(crate) fn me_of(login: &str, projects: &[Project]) -> Option<Me> {
    if login.is_empty() {
        return None;
    }
    let name = projects
        .iter()
        .find(|p| p.owner_login == login && !p.owner_name.is_empty())
        .map(|p| p.owner_name.clone())
        .unwrap_or_default();
    Some(Me { login: login.to_string(), name })
}

impl Server {
    /// Starts reading the default instance's projects. An instance that does
    /// not answer costs nothing here: the page's own request reads again and
    /// shows the failure where it happens.
    pub fn warm(&self) {
        let Ok(client) = self.client("") else { return };
        let name = client.instance().name.clone();
        let early = Arc::new(Early { done: Signal::default(), got: Mutex::new(None) });
        self.lists.0.lock().unwrap().insert(name.clone(), early.clone());
        let me = self.clone();
        tokio::spawn(async move {
            let body = within(30, me.read_listing(&name)).await.ok();
            *early.got.lock().unwrap() = Some((Instant::now(), body));
            early.done.fire();
        });
    }

    /// The listing read ahead for `name`, waited for if it is still on the
    /// way; `None` when there is none to use.
    async fn take_early(&self, name: &str) -> Option<ProjectsResponse> {
        let early = self.lists.0.lock().unwrap().remove(name)?;
        early.done.wait().await;
        let (at, body) = early.got.lock().unwrap().take()?;
        if at.elapsed() > CACHE_TTL {
            return None;
        }
        body
    }

    /// Drops a listing read with the settings that were replaced.
    pub(crate) fn forget_early(&self) {
        self.lists.0.lock().unwrap().clear();
    }

    async fn read_listing(&self, instance: &str) -> anyhow::Result<ProjectsResponse> {
        let client = self.client(instance)?;
        // Who the key acts as, read alongside the listing: the landing page
        // greets them and can narrow to their projects. A key /auth/info will
        // not name is still a key that lists projects, so a failure here only
        // leaves it out.
        let (who, projects) = tokio::join!(self.whoami(&client), client.list_projects());
        let who = who.unwrap_or_else(|e| {
            crate::journal!("ui: auth/info de {} indisponible: {e:#}", client.instance().name);
            String::new()
        });
        let projects = projects?;
        let me = me_of(&who, &projects);
        Ok(ProjectsResponse { projects, me })
    }
}

pub(crate) async fn handle_projects(State(s): State<Server>, q: Params) -> Response {
    let client = match s.client(param(&q, "instance")) {
        Ok(c) => c,
        Err(e) => return bad(format!("{e:#}")),
    };
    match s.projects(&client.instance().name).await {
        Ok(body) => ok(&body),
        Err(e) => fail(&e),
    }
}

impl Server {
    /// The projects of `instance` and who the key acts as: the read made
    /// ahead when there is one, a fresh one otherwise.
    pub(crate) async fn projects(&self, instance: &str) -> anyhow::Result<ProjectsResponse> {
        if let Some(body) = self.take_early(instance).await {
            return Ok(body);
        }
        within(30, self.read_listing(instance)).await
    }
}

#[cfg(test)]
mod tests;
