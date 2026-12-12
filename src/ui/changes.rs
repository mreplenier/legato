//! What changed in a project lately, and whether the flow on screen is still
//! the project's. The timeline is read and grouped in dss; here it meets the
//! graph, so that each object that has a card says which, and the key's owner,
//! so that "without mine" can be asked.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use serde::Serialize;

use super::{Server, project_key, within};
use crate::dss::timeline::{self, CHANGE_DELETED, Changes, ObjectChange, TimelineWindow};
use crate::dss::Client;
use crate::model::{Graph, NodeKind};

/// Each instance's answer to /auth/info: it does not change while the key
/// does not.
#[derive(Default)]
pub(crate) struct Whoamis(Mutex<HashMap<String, String>>);

impl Whoamis {
    pub(crate) fn forget(&self) {
        self.0.lock().unwrap().clear();
    }
}

impl Server {
    pub(crate) async fn whoami(&self, client: &Client) -> anyhow::Result<String> {
        let name = &client.instance().name;
        if let Some(who) = self.who.0.lock().unwrap().get(name) {
            return Ok(who.clone());
        }
        let who = client.whoami().await?;
        self.who.0.lock().unwrap().insert(name.clone(), who.clone());
        Ok(who)
    }
}

fn me_unread() -> String {
    tr("the instance does not say whom the API key belongs to", "l'instance ne dit pas à qui appartient la clé d'API").into()
}

/// The grouped timeline of one window.
#[derive(Serialize)]
pub(crate) struct ChangesResponse {
    #[serde(flatten)]
    pub changes: Changes,
    pub days: i64,
    /// Who the API key acts as; `me_unread` why that is not known. Without it,
    /// "you" cannot be told from everyone else, and the panel says so.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub me: String,
    #[serde(rename = "meUnread", skip_serializing_if = "String::is_empty")]
    pub me_unread: String,
}

impl Server {
    /// What changed in `project` over the last `days`, the actions of the
    /// logins in `hide` left out.
    pub(crate) async fn changes(&self, client: &Client, project: &str, days: i64, hide: Vec<String>) -> anyhow::Result<ChangesResponse> {
        let (me, raw) = tokio::join!(self.whoami(client), within(30, client.timeline(project, timeline::TIMELINE_COUNT)));
        let raw = raw?;
        // `hide` is the logins whose actions are left out. A person hidden is
        // still counted among the contributors, so that the panel can offer
        // them back.
        let since = chrono::Local::now() - chrono::Days::new(days as u64);
        let mut changes = timeline::read_timeline(&raw, &TimelineWindow { since: since.timestamp_millis(), until: 0, hide }, timeline::TIMELINE_COUNT);
        place_on_flow(&mut changes, self.graph_for_names(&project_key(client, project)).as_deref());
        let (me, me_unread) = match me {
            Ok(me) => (me, String::new()),
            Err(_) => (String::new(), me_unread()),
        };
        Ok(ChangesResponse { changes, days, me, me_unread })
    }
}

/// Names each object's card. An object is matched on its id and its kind both:
/// a recipe and a dataset may share a name, and a card of the wrong kind lit up
/// is worse than none. A deleted object has no card, even when the graph on
/// hand is older than its deletion.
pub(crate) fn place_on_flow(c: &mut Changes, g: Option<&Graph>) {
    let Some(g) = g else { return };
    let by_id: HashMap<&str, NodeKind> = g.nodes.iter().filter(|n| !n.foreign()).map(|n| (n.id.as_str(), n.kind)).collect();
    let place = |o: &mut ObjectChange| {
        if o.kind == CHANGE_DELETED {
            return;
        }
        if let Some(&kind) = by_id.get(o.id.as_str())
            && timeline_kind(&o.r#type) == Some(kind)
        {
            o.r#ref = o.id.clone();
        }
    };
    c.objects.iter_mut().for_each(place);
    for session in &mut c.sessions {
        session.objects.iter_mut().filter(|o| !o.gone).for_each(place);
    }
}

/// Which card a timeline object type is drawn as. A type not here is not on
/// the flow.
fn timeline_kind(t: &str) -> Option<NodeKind> {
    Some(match t {
        "DATASET" => NodeKind::Dataset,
        "RECIPE" => NodeKind::Recipe,
        "MANAGED_FOLDER" => NodeKind::ManagedFolder,
        "SAVED_MODEL" => NodeKind::SavedModel,
        "MODEL_EVALUATION_STORE" => NodeKind::ModelEvaluationStore,
        "STREAMING_ENDPOINT" => NodeKind::StreamingEndpoint,
        _ => return None,
    })
}

// ---- stale ----
//
// The flow is read once, when the project opens. A colleague who adds a recipe
// or saves a dataset meanwhile leaves a picture that looks current and is not.
// The window asks now and then what others did since it read, and offers the
// reload when there is something. It is the project's activity feed that
// answers, so what is reported is what people did, not a guess at what the
// flow would look like.

/// How many actions of the feed are read: the newest ones are all that is
/// needed, and a read that comes back full says so.
pub(crate) const STALE_COUNT: usize = 100;

/// What others did in a project since a point in its feed.
#[derive(Serialize)]
pub(crate) struct StaleResponse {
    /// The time of the newest action the feed holds, on DSS's clock: the point
    /// the next question is asked from.
    pub newest: i64,
    /// What others touched after `since`, the most recent first. Empty when no
    /// point was given: that call only reads `newest`.
    pub objects: Vec<ObjectChange>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub people: BTreeMap<String, String>,
    /// The feed read was full of newer actions, so there are more than the
    /// objects listed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
    /// Why the actions of the person asking could not be left out: the
    /// instance does not say who the key is. They are then counted, and a save
    /// made from here is counted with them.
    #[serde(rename = "meUnread", skip_serializing_if = "String::is_empty")]
    pub me_unread: String,
}

impl Server {
    /// What others did in `project` after `since` in its feed (nothing when
    /// it is 0), and the newest point of the feed to ask from next.
    pub(crate) async fn flow_stale(&self, client: &Client, project: &str, since: i64) -> anyhow::Result<StaleResponse> {
        let (me, raw) = tokio::join!(self.whoami(client), within(30, client.timeline(project, STALE_COUNT)));
        let raw = raw?;
        let mut resp = StaleResponse {
            newest: timeline::timeline_newest(&raw),
            objects: vec![],
            people: BTreeMap::new(),
            more: false,
            me_unread: String::new(),
        };
        if since <= 0 {
            return Ok(resp);
        }
        let mut window = TimelineWindow { since: since + 1, ..Default::default() };
        match me {
            Ok(me) => window.hide = vec![me],
            Err(_) => resp.me_unread = me_unread(),
        }
        let mut changes = timeline::read_timeline(&raw, &window, STALE_COUNT);
        place_on_flow(&mut changes, self.graph_for_names(&project_key(client, project)).as_deref());
        resp.objects = changes.objects;
        resp.more = changes.partial;
        resp.people = changes.people;
        Ok(resp)
    }
}
