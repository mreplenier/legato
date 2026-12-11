//! What changed in a project, and who changed it.
//!
//! DSS keeps a timeline per project: one item per action, with who, when, on
//! what. Read raw it is a log; what a person opening a shared project wants is
//! which objects moved, by whom, and when. So the items are told three ways:
//! by object, by session (one person's run of work), and by hour or day.
//!
//! The timeline is read with a count, not a date, so the window asked for may
//! reach further back than the items read. When it does, that is said.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, bail};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};
use serde::Serialize;
use serde_json::Value;

use super::{Client, escape, first_string};

/// How many items a read asks for: a month of a busy project may not fit, and
/// that is what `partial` is for.
pub const TIMELINE_COUNT: usize = 1000;

impl Client {
    /// A project's timeline, raw.
    pub async fn timeline(&self, project_key: &str, count: usize) -> Result<Value> {
        let n = count.to_string();
        self.get(&format!("/projects/{}/timeline", escape(project_key)), &[("itemCount", &n)]).await
    }

    /// The login the API key acts as: how "my changes" are told from others'.
    pub async fn whoami(&self) -> Result<String> {
        let info: super::Obj = self.get("/auth/info", &[]).await?;
        let who = first_string(&info, &["authIdentifier", "login", "userLogin"]);
        if who.is_empty() {
            bail!("{}", tr("/auth/info names nobody", "/auth/info ne nomme personne"));
        }
        Ok(who.into())
    }
}

pub const CHANGE_CREATED: &str = "created";
pub const CHANGE_CHANGED: &str = "changed";
pub const CHANGE_DELETED: &str = "deleted";

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn is_zero_u(n: &usize) -> bool {
    *n == 0
}

/// One object and what happened to it in the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ObjectChange {
    /// DSS's word: DATASET, RECIPE, SCENARIO…
    #[serde(rename = "type")]
    pub r#type: String,
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The distinct things done to it, most recent first, in words.
    pub actions: Vec<String>,
    pub count: usize,
    pub last: i64,
    pub users: Vec<String>,
    /// The object's card on the flow, filled by whoever holds the graph.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub r#ref: String,
    /// Within a session, the object was deleted later on.
    #[serde(skip_serializing_if = "is_false")]
    pub gone: bool,
}

/// A timeline read for one window.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Changes {
    pub since: i64,
    pub until: i64,
    pub objects: Vec<ObjectChange>,
    pub sessions: Vec<Session>,
    #[serde(serialize_with = "super::null_empty")]
    pub buckets: Vec<Bucket>,
    /// Everyone who did something in the window, hidden ones included.
    pub contributors: Vec<Contributor>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// The names behind the logins: a timeline says u01385, a person reads a name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub people: BTreeMap<String, String>,
    pub read: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub oldest: i64,
    /// The items read do not reach back to `since`; `note` says where they stop.
    #[serde(skip_serializing_if = "is_false")]
    pub partial: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Items that named no object, counted rather than dropped in silence.
    #[serde(skip_serializing_if = "is_zero_u")]
    pub skipped: usize,
}

/// A run of one person's actions with no long pause between two of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Session {
    pub user: String,
    pub start: i64,
    pub end: i64,
    /// The heading the session falls under, by its end.
    pub day: String,
    pub count: usize,
    pub objects: Vec<ObjectChange>,
}

/// One slice of the window. `unread`: the history read stops after it ends — an
/// empty bar there is not a quiet day, it is a day not read.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Bucket {
    pub start: i64,
    pub end: i64,
    pub label: String,
    pub count: usize,
    #[serde(skip_serializing_if = "is_false")]
    pub unread: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Contributor {
    pub login: String,
    pub count: usize,
}

/// What part of a timeline is wanted, without the actions of the `hide` logins.
/// Times in epoch milliseconds; `until` zero is now.
#[derive(Clone, Debug, Default)]
pub struct TimelineWindow {
    pub since: i64,
    pub until: i64,
    pub hide: Vec<String>,
}

/// The pause that ends a session: long enough for a coffee and a build.
const SESSION_GAP_MS: i64 = 45 * 60 * 1000;

#[derive(Clone, Debug, Default)]
struct Item {
    time: i64,
    user: String,
    action: String,
    obj_type: String,
    id: String,
    name: String,
}

/// A raw timeline read over a window. `count` is what was asked for: a read
/// that came back full may have been cut short.
pub fn read_timeline(raw: &Value, w: &TimelineWindow, count: usize) -> Changes {
    let (items, people) = timeline_items(raw);
    let until = if w.until == 0 { Local::now().timestamp_millis() } else { w.until };
    let cut = w.since;
    let mut out = Changes { since: cut, until, read: items.len(), people, hidden: w.hide.clone(), ..Default::default() };
    let hidden: HashSet<&String> = w.hide.iter().collect();
    let mut activity: HashMap<String, usize> = HashMap::new();
    let mut kept = Vec::new();
    for it in items {
        if out.oldest == 0 || it.time < out.oldest {
            out.oldest = it.time;
        }
        if it.time < cut {
            continue;
        }
        if it.id.is_empty() || it.obj_type.is_empty() {
            out.skipped += 1;
            continue;
        }
        if !it.user.is_empty() {
            *activity.entry(it.user.clone()).or_default() += 1;
        }
        if !hidden.contains(&it.user) {
            kept.push(it);
        }
    }
    // Oldest first: an object's state is decided by its last action, and a
    // session is extended by the next one.
    kept.sort_by_key(|it| it.time);
    out.objects = by_object(&kept);
    out.sessions = by_session(&kept, until);
    let deleted: HashSet<(String, String)> =
        out.objects.iter().filter(|o| o.kind == CHANGE_DELETED).map(|o| (o.r#type.clone(), o.id.clone())).collect();
    for s in &mut out.sessions {
        for o in &mut s.objects {
            o.gone = o.kind != CHANGE_DELETED && deleted.contains(&(o.r#type.clone(), o.id.clone()));
        }
    }
    out.contributors = activity.into_iter().map(|(login, count)| Contributor { login, count }).collect();
    out.contributors.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.login.cmp(&b.login)));
    if out.read >= count && out.oldest > cut {
        out.partial = true;
        let (at, read) = (local(out.oldest), out.read);
        out.note = tr(
            format!("The history read stops at {} ({read} actions read): what changed before is not counted.", at.format("%m/%d %H:%M")),
            format!("L'historique lu s'arrête au {} ({read} actions lues) : ce qui a changé avant n'est pas compté.", at.format("%d/%m %H:%M")),
        );
    }
    out.buckets = buckets(&kept, cut, until, out.partial, out.oldest);
    out
}

fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now)
}

fn without(list: &[String], drop: &str) -> Vec<String> {
    list.iter().filter(|s| *s != drop).cloned().collect()
}

/// Items, oldest first, grouped by object, the most recently touched first.
fn by_object(items: &[Item]) -> Vec<ObjectChange> {
    let mut objects: HashMap<(String, String), ObjectChange> = HashMap::new();
    let mut order = Vec::new();
    let mut created = HashSet::new();
    for it in items {
        let key = (it.obj_type.clone(), it.id.clone());
        let oc = objects.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            ObjectChange {
                r#type: it.obj_type.clone(),
                id: it.id.clone(),
                name: if it.name.is_empty() { it.id.clone() } else { it.name.clone() },
                ..Default::default()
            }
        });
        oc.count += 1;
        oc.last = it.time;
        // The latest action decides whether the object is gone.
        if it.action == "DELETE" {
            oc.kind = CHANGE_DELETED.into();
        } else if oc.kind == CHANGE_DELETED {
            oc.kind.clear();
        }
        if it.action == "CREATE" {
            created.insert(key.clone());
        }
        // Most recent first, and a word or a person met again moves to the front.
        let word = action_word(&it.action);
        if !word.is_empty() {
            let mut a = vec![word.clone()];
            a.extend(without(&oc.actions, &word));
            oc.actions = a;
        }
        if !it.user.is_empty() {
            let mut u = vec![it.user.clone()];
            u.extend(without(&oc.users, &it.user));
            oc.users = u;
        }
    }
    let mut out: Vec<ObjectChange> = order
        .into_iter()
        .map(|key| {
            let mut oc = objects.remove(&key).unwrap();
            if oc.kind.is_empty() {
                oc.kind = if created.contains(&key) { CHANGE_CREATED } else { CHANGE_CHANGED }.into();
            }
            oc
        })
        .collect();
    out.sort_by(|a, b| b.last.cmp(&a.last));
    out
}

/// Items, oldest first, cut into runs of one person's work, most recent first.
fn by_session(items: &[Item], now: i64) -> Vec<Session> {
    let mut open: HashMap<&str, usize> = HashMap::new();
    let mut runs: Vec<Vec<Item>> = Vec::new();
    let mut last: Vec<i64> = Vec::new();
    for it in items {
        if let Some(&i) = open.get(it.user.as_str()) {
            if it.time - last[i] <= SESSION_GAP_MS {
                runs[i].push(it.clone());
                last[i] = it.time;
                continue;
            }
        }
        open.insert(&it.user, runs.len());
        runs.push(vec![it.clone()]);
        last.push(it.time);
    }
    let mut out: Vec<Session> = runs
        .iter()
        .map(|run| {
            let end = run[run.len() - 1].time;
            Session {
                user: run[0].user.clone(),
                start: run[0].time,
                end,
                day: day_label(local(end), local(now)),
                count: run.len(),
                objects: by_object(run),
            }
        })
        .collect();
    out.sort_by(|a, b| b.end.cmp(&a.end));
    out
}

/// The window cut in hours when it is a day or less, in days otherwise, on the
/// local clock: a day is the user's day, not UTC's.
fn buckets(items: &[Item], since: i64, until: i64, partial: bool, oldest: i64) -> Vec<Bucket> {
    let (s, u) = (local(since), local(until));
    let hourly = until - since <= 25 * 3600 * 1000;
    let midnight = |d: NaiveDate| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap();
    let mut t = if hourly {
        s.with_minute(0).and_then(|x| x.with_second(0)).and_then(|x| x.with_nanosecond(0)).unwrap_or(s)
    } else {
        midnight(s.date_naive())
    };
    let mut out: Vec<Bucket> = Vec::new();
    while t < u {
        let (next, label) = if hourly {
            (t + Duration::hours(1), format!("{}, {} h", day_label(t, u), t.hour()))
        } else {
            (midnight(t.date_naive().succ_opt().unwrap()), day_label(t, u))
        };
        out.push(Bucket {
            start: t.timestamp_millis(),
            end: next.timestamp_millis(),
            label,
            count: 0,
            unread: partial && next.timestamp_millis() <= oldest,
        });
        t = next;
    }
    for it in items {
        let i = out.partition_point(|b| b.end <= it.time);
        if i < out.len() {
            out[i].count += 1;
        }
    }
    out
}

const FR_WEEKDAYS: [&str; 7] = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const FR_MONTHS: [&str; 13] =
    ["", "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

/// t's day named as seen from now, on the local clock.
pub fn day_label(t: DateTime<Local>, now: DateTime<Local>) -> String {
    let days = (now.date_naive() - t.date_naive()).num_days();
    if days <= 0 {
        return tr("Today", "Aujourd'hui").into();
    }
    if days == 1 {
        return tr("Yesterday", "Hier").into();
    }
    if !crate::i18n::french() {
        let mut label = t.format("%A, %B %-d").to_string();
        if t.year() != now.year() {
            label += &format!(", {}", t.year());
        }
        return label;
    }
    let mut label =
        format!("{} {} {}", FR_WEEKDAYS[t.weekday().num_days_from_sunday() as usize], t.day(), FR_MONTHS[t.month() as usize]);
    if t.year() != now.year() {
        label += &format!(" {}", t.year());
    }
    let mut c = label.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => label,
    }
}

fn int64_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

/// The items, whatever they are wrapped in — a bare list, or an object carrying
/// them under items or allItems — and the display name of each login. Spelled
/// as a DSS 12.6 design node answers: the action is prefixed with the object's
/// type (RECIPE_EDIT), the names are under details.
fn timeline_items(raw: &Value) -> (Vec<Item>, BTreeMap<String, String>) {
    let mut people = BTreeMap::new();
    let list: Vec<Value> = match raw {
        Value::Array(a) => a.clone(),
        Value::Object(w) => {
            for c in w.get("allContributors").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
                let (login, name) = (first_string(c, &["login"]), first_string(c, &["displayName"]));
                if !login.is_empty() && !name.is_empty() {
                    people.insert(login.to_string(), name.to_string());
                }
            }
            ["items", "allItems", "timeline"]
                .iter()
                .find_map(|k| w.get(*k).and_then(Value::as_array).cloned())
                .unwrap_or_default()
        }
        _ => return (Vec::new(), people),
    };
    let empty = super::Obj::new();
    let mut out = Vec::with_capacity(list.len());
    for m in list.iter().filter_map(Value::as_object) {
        let details = super::obj_of(m, "details").unwrap_or(&empty);
        let obj_type = first_string(m, &["objectType"]).to_uppercase();
        let mut name = first_string(details, &["objectDisplayName"]);
        if name.is_empty() {
            name = first_string(m, &["objectDisplayName", "objectName"]);
        }
        let action = first_string(m, &["action"]).to_uppercase();
        let action = action.strip_prefix(&format!("{obj_type}_")).unwrap_or(&action).to_string();
        let mut time = int64_of(m.get("time"));
        if time == 0 {
            time = int64_of(m.get("timestamp"));
        }
        let user = first_string(m, &["user", "userLogin", "login"]).to_string();
        let dn = first_string(details, &["userDisplayName"]);
        if !user.is_empty() && !dn.is_empty() && !people.contains_key(&user) {
            people.insert(user.clone(), dn.to_string());
        }
        out.push(Item { time, user, action, obj_type, id: first_string(m, &["objectId"]).into(), name: name.into() });
    }
    (out, people)
}

/// The newest action a timeline read holds, on DSS's own clock, or zero. A later
/// read is compared with it rather than with this machine's clock.
pub fn timeline_newest(raw: &Value) -> i64 {
    timeline_items(raw).0.iter().map(|i| i.time).max().unwrap_or(0)
}

/// The names behind the logins, for views that only have logins.
pub fn timeline_people(raw: &Value) -> BTreeMap<String, String> {
    timeline_items(raw).1
}

/// An action in words; one never met keeps DSS's own word, in lower case.
fn action_word(action: &str) -> String {
    match action {
        "CREATE" => tr("created", "créé").into(),
        "EDIT" | "MODIFY" | "SAVE" | "UPDATE" => tr("changed", "modifié").into(),
        "DELETE" => tr("deleted", "supprimé").into(),
        "RENAME" => tr("renamed", "renommé").into(),
        "COMMENT" => tr("commented", "commenté").into(),
        "" => String::new(),
        a => a.replace('_', " ").to_lowercase(),
    }
}

#[cfg(test)]
mod tests;
