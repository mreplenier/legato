//! Comparing a project across two instances.
//!
//! The two snapshots are fetched at the same time: they are two independent
//! instances, and doing them in turn would make the wait the sum of two round
//! trips to two machines for no reason. Everything after that is the pure
//! comparison in dss.
//!
//! Nothing here is cached. A diff is asked when someone is about to deploy,
//! which is exactly when a five-minute-old answer is worse than none.

use crate::i18n::tr;
use std::collections::HashMap;

use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde::Serialize;

use super::history::{Answer, answer, failed};
use super::{ErrorResponse, Params, Server, bad, fail, not_allowed, ok, param, refuse, within};
use crate::dss::diff::{self, FlowDiff, Snapshot};
use crate::dss::projects::is_code_recipe;
use crate::dss::scenariodiff::{self, DiffOptions, ScenarioDiff};
use crate::dss::{Client, is_not_found, schema};

/// The comparison, with the two instances it was made between.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiffResponse {
    #[serde(flatten)]
    pub(crate) diff: FlowDiff,
    /// The answer is missing something — one side answered about the flow
    /// but not its datasets — said out loud rather than returned as a shorter
    /// list of differences, which would read as "nothing else differs".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) partial: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) note: String,
    /// How many recipes had their code read on both sides, how many could not
    /// be, and how many the pass did not reach: "no code difference" and "the
    /// code was never read" look the same in a list, and only one of them is
    /// safe to deploy on.
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) code_read: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) code_unread: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) code_skipped: usize,
    /// What a setting left out of the comparison, in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) waived: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One object on two instances, with the verdict written out: the panel shows
/// the sentence, it does not compose it.
#[derive(Serialize)]
pub(crate) struct Verdict<T> {
    #[serde(flatten)]
    pub diff: T,
    pub here: String,
    pub there: String,
    pub summary: String,
}

impl Server {
    pub(crate) fn diff_options(&self) -> DiffOptions {
        DiffOptions { ignore_run_as: self.config().compare.ignore_run_as }
    }

    /// The two clients a comparison is between, or the refusal to send.
    fn both(&self, q: &HashMap<String, String>) -> Result<(Client, Client), Response> {
        let here = self.client(param(q, "instance")).map_err(|e| bad(format!("{e:#}")))?;
        let there = self.client(param(q, "against").trim()).map_err(|e| bad(format!("{e:#}")))?;
        Ok((here, there))
    }

    /// One scenario on both sides: its triggers, its steps and its script.
    pub(crate) async fn scenario_diff(&self, here: &Client, there: &Client, project: &str, id: &str) -> Answer<Verdict<ScenarioDiff>> {
        let (h, t) = (here.instance().name.clone(), there.instance().name.clone());
        match within(60, scenariodiff::compare_scenario(here, there, project, id, self.diff_options())).await {
            Ok(d) => Ok(Verdict { summary: d.summary(&h, &t), diff: d, here: h, there: t }),
            Err(e) if is_not_found(&e) => Err((StatusCode::NOT_FOUND, ErrorResponse { error: tr(format!("scenario {id} cannot be found on {t}"), format!("le scénario {id} est introuvable sur {t}")), hint: String::new() })),
            Err(e) => Err(failed(e)),
        }
    }

    /// The project on two instances: both flows, their datasets, then the
    /// code of the recipes found on both sides.
    pub(crate) async fn project_diff(&self, here: &Client, there: &Client, project: &str) -> Answer<DiffResponse> {
        // Two instances, possibly one of them across a VPN: the deadline covers
        // both and is generous, because the alternative to waiting is deploying
        // without having looked.
        let work = async {
            let (a, b) = tokio::join!(here.snapshot_flow(project), there.snapshot_flow(project));
            let a = a.map_err(failed)?;
            // The instance that could not be read is named: "the project does not
            // exist on prod" is the most common answer here, and it is an answer.
            let b = b.map_err(|e| match is_not_found(&e) {
                true => (StatusCode::NOT_FOUND, ErrorResponse { error: tr(format!("project {project} cannot be found on {}", there.instance().name), format!("le projet {project} est introuvable sur {}", there.instance().name)), hint: String::new() }),
                false => failed(e),
            })?;
            let opts = self.diff_options();
            let mut resp = DiffResponse {
                diff: diff::diff_snapshots(&a, &b, opts),
                partial: false,
                note: String::new(),
                code_read: 0,
                code_unread: 0,
                code_skipped: 0,
                waived: String::new(),
            };
            if opts.ignore_run_as {
                resp.waived = tr("The scenarios' run-as user is not compared (settings).", "L'utilisateur d'exécution des scénarios n'est pas comparé (réglages).").into();
            }
            if let Some(missing) = side_without_schemas(&a, &b) {
                resp.partial = true;
                resp.note = tr(
                    format!("The datasets of {missing} could not be read: neither schemas nor addresses are compared."),
                    format!("Les datasets de {missing} n'ont pas pu être lus : ni les schémas ni les adresses ne sont comparés."),
                );
            }
            for snap in [&a, &b] {
                if snap.types_unread.is_empty() {
                    continue;
                }
                resp.partial = true;
                let (note, instance, why) = (&resp.note, &snap.instance, &snap.types_unread);
                resp.note = tr(
                    format!("{note} The script list of {instance} could not be read ({why}): their types are not known, and their code is not compared."),
                    format!("{note} La liste des scripts de {instance} n'a pas pu être lue ({why}) : leurs types ne sont pas connus, et leur code n'est pas comparé."),
                )
                .trim()
                .to_string();
            }

            // The second pass, over the recipes found on both sides: the expensive
            // half — two requests per recipe — but not optional, since a query
            // edited here and never deployed matches on everything two listings
            // can see.
            let names = code_recipes(&a, &b);
            if !names.is_empty() {
                let verdicts = diff::compare_code(&here, &there, project, &names).await;
                diff::add_code_diff(&mut resp.diff, &verdicts);
                resp.code_unread = verdicts.values().filter(|v| !v.note.is_empty() && !v.differs).count();
                resp.code_read = verdicts.len() - resp.code_unread;
                resp.code_skipped = names.len() - verdicts.len();
            }
            Ok(resp)
        };
        match tokio::time::timeout(std::time::Duration::from_secs(120), work).await {
            Ok(got) => got,
            Err(_) => Err(failed(anyhow::anyhow!("context deadline exceeded"))),
        }
    }
}

/// Compares the project on two instances.
pub(crate) async fn handle_diff(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    let project = param(&q, "project").trim();
    if project.is_empty() || param(&q, "against").trim().is_empty() {
        return bad(tr("project and against parameters required", "paramètres project et against requis"));
    }
    let (here, there) = match s.both(&q) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if here.instance().name == there.instance().name {
        return bad(tr("comparing an instance with itself says nothing", "comparer une instance à elle-même ne dit rien"));
    }

    answer(s.project_diff(&here, &there, project).await)
}

/// The recipes worth a second read: a code recipe, on both instances, of the
/// same type on both — two recipes of different types sharing a name are
/// already a difference, and comparing SQL to Python line by line would say
/// nothing that the type has not said better.
fn code_recipes(a: &Snapshot, b: &Snapshot) -> Vec<String> {
    // The objects are a BTreeMap: the names come out sorted.
    a.objects
        .iter()
        .filter(|(r, here)| {
            b.objects.get(*r).is_some_and(|there| {
                here.kind == "recipe" && there.kind == "recipe" && here.sub_type == there.sub_type && is_code_recipe(&here.sub_type)
            })
        })
        .map(|(r, _)| r.clone())
        .collect()
}

/// An instance whose dataset listing came back empty while its flow did not —
/// the shape of a permission that stops at the flow.
fn side_without_schemas<'a>(a: &'a Snapshot, b: &'a Snapshot) -> Option<&'a str> {
    [a, b].into_iter().find_map(|snap| {
        let datasets: Vec<_> = snap.objects.values().filter(|o| o.kind == "dataset").collect();
        (!datasets.is_empty() && datasets.iter().all(|o| o.columns.is_empty() && o.address.is_empty())).then_some(snap.instance.as_str())
    })
}

/// The parameters every drill-down takes, or the refusal to send.
fn drill_down<'a>(q: &'a HashMap<String, String>, key: &str) -> Result<(&'a str, &'a str), Response> {
    let (project, id) = (param(q, "project").trim(), param(q, key).trim());
    if project.is_empty() || id.is_empty() || param(q, "against").trim().is_empty() {
        return Err(bad(tr(format!("project, {key} and against parameters required"), format!("paramètres project, {key} et against requis"))));
    }
    Ok((project, id))
}

/// One recipe's code on both sides. Its own endpoint because it is one request
/// per recipe per instance: asking it for every recipe of a real project would
/// be hundreds of round trips to answer a question about one of them.
pub(crate) async fn handle_recipe_diff(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    let ((project, name), (here, there)) = match drill_down(&q, "name").and_then(|p| Ok((p, s.both(&q)?))) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match within(60, diff::compare_recipe(&here, &there, project, name)).await {
        Ok(d) => ok(&d),
        Err(e) => fail(&e),
    }
}

/// One dataset's schema on both sides, for the one on screen: the comparison
/// of a whole project already says which datasets differ.
pub(crate) async fn handle_dataset_diff(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    let ((project, name), (here, there)) = match drill_down(&q, "name").and_then(|p| Ok((p, s.both(&q)?))) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let (h, t) = (here.instance().name.clone(), there.instance().name.clone());
    match within(60, schema::compare_dataset(&here, &there, project, name)).await {
        Ok(d) => ok(&Verdict { summary: d.summary(&h, &t), diff: d, here: h, there: t }),
        Err(e) if is_not_found(&e) => refuse(StatusCode::NOT_FOUND, tr(format!("dataset {name} cannot be found on {t}"), format!("le dataset {name} est introuvable sur {t}"))),
        Err(e) => fail(&e),
    }
}

/// One scenario on both sides: its triggers, its steps and its script.
pub(crate) async fn handle_scenario_diff(State(s): State<Server>, method: Method, q: Params) -> Response {
    if method != Method::GET {
        return not_allowed("GET");
    }
    let ((project, id), (here, there)) = match drill_down(&q, "id").and_then(|p| Ok((p, s.both(&q)?))) {
        Ok(v) => v,
        Err(r) => return r,
    };
    answer(s.scenario_diff(&here, &there, project, id).await)
}
