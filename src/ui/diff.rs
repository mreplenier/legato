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

use reqwest::StatusCode;
use serde::Serialize;

use super::history::{Answer, failed};
use super::{ErrorResponse, Server, within};
use crate::dss::diff::{self, FlowDiff, Snapshot};
use crate::dss::projects::is_code_recipe;
use crate::dss::scenariodiff::{self, DiffOptions, ScenarioDiff};
use crate::dss::{Client, is_not_found};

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
