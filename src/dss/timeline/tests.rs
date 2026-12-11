//! timeline_test.go, ported: a project's timeline told by object, by session
//! and by day.

use serde_json::json;

use super::*;

/// 2026-10-01 12:00 UTC, in epoch milliseconds.
const NOW: i64 = 1_790_856_000_000;
const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;

fn item(hours_ago: i64, user: &str, action: &str, obj_type: &str, id: &str) -> Value {
    json!({"time": NOW - hours_ago * HOUR, "user": user, "action": action, "objectType": obj_type, "objectId": id})
}

fn raw(items: Vec<Value>) -> Value {
    json!({ "items": items })
}

fn window(hours: i64) -> TimelineWindow {
    TimelineWindow { since: NOW - hours * HOUR, until: NOW, hide: vec![] }
}

#[test]
fn now_is_the_go_tests_now() {
    assert_eq!(chrono::Utc.with_ymd_and_hms(2026, 10, 1, 12, 0, 0).unwrap().timestamp_millis(), NOW);
}

#[test]
fn the_timeline_is_grouped_by_object_most_recent_first() {
    let r = raw(vec![
        item(1, "alice", "EDIT", "RECIPE", "compute_a"),
        item(5, "bob", "EDIT", "RECIPE", "compute_a"),
        item(3, "bob", "CREATE", "DATASET", "b"),
        item(2, "bob", "EDIT", "DATASET", "b"),
        item(4, "alice", "DELETE", "DATASET", "c"),
        item(400, "alice", "EDIT", "DATASET", "old"),
    ]);
    let c = read_timeline(&r, &window(24), 100);
    assert_eq!(c.objects.len(), 3, "objects = {:?}", c.objects);
    let (a, b, gone) = (&c.objects[0], &c.objects[1], &c.objects[2]);
    assert!(a.id == "compute_a" && a.count == 2 && a.kind == CHANGE_CHANGED && a.users.join(",") == "alice,bob", "a = {a:?}");
    assert!(b.id == "b" && b.kind == CHANGE_CREATED, "created then edited is created: {b:?}");
    assert!(gone.id == "c" && gone.kind == CHANGE_DELETED && gone.actions[0] == "supprimé", "deleted: {gone:?}");
    assert!(c.sessions.iter().flat_map(|s| &s.objects).all(|o| !o.gone), "nothing created here was deleted later");

    let later = read_timeline(&raw(vec![item(5, "bob", "CREATE", "DATASET", "d"), item(1, "bob", "DELETE", "DATASET", "d")]), &window(24), 100);
    let s = &later.sessions;
    assert!(s.len() == 2 && s[1].objects[0].gone && !s[0].objects[0].gone, "a creation deleted in a later session says so: {s:?}");
    assert!(!c.partial, "a read that reaches past the window is not partial");
}

#[test]
fn a_full_read_that_stops_inside_the_window_says_where() {
    let items = (0..10).map(|i| item(i, "alice", "EDIT", "RECIPE", &format!("r{i}"))).collect();
    let c = read_timeline(&raw(items), &window(30 * 24), 10);
    assert!(c.partial && c.note.contains("s'arrête"), "partial={} note={:?}", c.partial, c.note);
}

#[test]
fn an_item_without_an_object_is_counted_not_dropped() {
    let c = read_timeline(&raw(vec![json!({"time": NOW, "action": "EDIT"})]), &window(1), 100);
    assert!(c.skipped == 1 && c.objects.is_empty(), "got {c:?}");
}

#[test]
fn a_bare_list_and_an_unknown_action_are_read() {
    let c = read_timeline(&json!([item(1, "alice", "CHANGE_CONNECTION", "DATASET", "x")]), &window(2), 100);
    assert!(c.objects.len() == 1 && c.objects[0].actions[0] == "change connection", "got {:?}", c.objects);
}

#[test]
fn a_hidden_person_is_left_out_but_still_listed() {
    let r = raw(vec![
        item(1, "me", "EDIT", "RECIPE", "mine"),
        item(1, "me", "EDIT", "RECIPE", "both"),
        item(2, "bob", "EDIT", "RECIPE", "both"),
        item(2, "bob", "EDIT", "RECIPE", "theirs"),
    ]);
    let c = read_timeline(&r, &TimelineWindow { hide: vec!["me".into()], ..window(24) }, 100);
    for o in &c.objects {
        assert_eq!(o.users, ["bob"], "what is left is what bob did: {o:?}");
    }
    assert_eq!(c.objects.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["both", "theirs"]);
    assert!(
        c.contributors.len() == 2 && c.sessions.len() == 1 && c.sessions[0].user == "bob",
        "contributors = {:?}, sessions = {:?}",
        c.contributors,
        c.sessions
    );
}

#[test]
fn one_persons_close_actions_are_one_session() {
    let at = |minutes_ago: i64, user: &str, action: &str, id: &str| {
        let mut it = item(0, user, action, "RECIPE", id);
        it["time"] = json!(NOW - minutes_ago * MINUTE);
        it
    };
    let r = raw(vec![
        at(10, "alice", "EDIT", "a"),
        at(30, "bob", "EDIT", "b"), // bob in the middle of alice's afternoon
        at(40, "alice", "EDIT", "a"),
        at(60, "alice", "CREATE", "c"),
        at(300, "alice", "EDIT", "a"), // after a long pause: another session
    ]);
    let c = read_timeline(&r, &window(24), 100);
    let got: Vec<String> = c.sessions.iter().map(|s| format!("{}:{}:{}", s.user, s.count, s.objects.len())).collect();
    assert_eq!(got.join(" "), "alice:3:2 bob:1:1 alice:1:1");
    let first = &c.sessions[0].objects;
    assert!(first[0].id == "a" && first[0].count == 2 && first[1].kind == CHANGE_CREATED, "a session groups its own objects: {first:?}");
    assert_eq!(c.sessions[0].day, "Aujourd'hui");
}

#[test]
fn the_overview_says_which_days_were_not_read() {
    let items: Vec<Value> = (0..4).map(|i| item(i * 24, "alice", "EDIT", "RECIPE", &format!("r{i}"))).collect();
    let c = read_timeline(&raw(items.clone()), &window(7 * 24), 4);
    assert!((7..=8).contains(&c.buckets.len()), "a week is seven or eight days on the clock: {}", c.buckets.len());
    for b in c.buckets.iter().filter(|b| b.unread) {
        assert_eq!(b.count, 0, "an unread day has nothing in it: {b:?}");
    }
    let total: usize = c.buckets.iter().map(|b| b.count).sum();
    let unread = c.buckets.iter().filter(|b| b.unread).count();
    assert!(
        total == 4 && unread >= 3 && c.buckets.last().unwrap().label == "Aujourd'hui",
        "total={total} unread={unread} buckets={:?}",
        c.buckets
    );
    let day = read_timeline(&raw(items), &window(24), 100);
    assert!((24..=25).contains(&day.buckets.len()), "a day is cut in hours: {}", day.buckets.len());
}

/// What a DSS 12.6 design node answers, trimmed: the action carries the
/// object's type, the names are under details, the people beside the items.
#[test]
fn the_timeline_of_a_real_instance_is_read() {
    let r = json!({
      "allContributors": [{"displayName": "CARLU Ludovic", "login": "u01385"},
                          {"displayName": "Mathieu Eplenier", "login": "u04217"}],
      "items": [
        {"action": "RECIPE_EDIT", "details": {"objectDisplayName": "compute_x", "recipeType": "python", "userDisplayName": "CARLU Ludovic"},
         "objectId": "compute_x", "objectType": "RECIPE", "projectKey": "P", "time": NOW - HOUR, "user": "u01385"},
        {"action": "MANAGED_FOLDER_EDIT", "details": {"objectDisplayName": "gds_get", "userDisplayName": "Mathieu Eplenier"},
         "objectId": "dJXeU2ux", "objectType": "MANAGED_FOLDER", "projectKey": "P", "time": NOW - 2 * HOUR, "user": "u04217"}
      ]
    });
    let c = read_timeline(&r, &window(24), 100);
    assert_eq!(c.objects.len(), 2, "objects = {:?}", c.objects);
    let (a, f) = (&c.objects[0], &c.objects[1]);
    assert!(a.actions[0] == "modifié" && a.kind == CHANGE_CHANGED, "RECIPE_EDIT is an edit: {a:?}");
    assert!(f.name == "gds_get" && f.id == "dJXeU2ux", "a folder is called by its display name: {f:?}");
    assert_eq!(c.people["u01385"], "CARLU Ludovic");
}

/// The Rust's own case before the port.
#[test]
fn a_timeline_is_told_by_object_and_by_session() {
    let base = 1_700_000_000_000i64;
    let raw = json!({"items": [
        {"time": base, "user": "u1", "objectType": "RECIPE", "objectId": "r", "action": "RECIPE_CREATE"},
        {"time": base + 60_000, "user": "u1", "objectType": "RECIPE", "objectId": "r", "action": "RECIPE_EDIT",
         "details": {"objectDisplayName": "compute_r", "userDisplayName": "Une Personne"}},
        {"time": base + 4 * 3_600_000, "user": "u1", "objectType": "DATASET", "objectId": "d", "action": "DATASET_DELETE"},
        {"time": base + 1, "user": "u2"}
    ]});
    let w = TimelineWindow { since: base - 1, until: base + 5 * 3_600_000, hide: vec![] };
    let c = read_timeline(&raw, &w, 1000);
    assert_eq!(c.objects.len(), 2);
    assert_eq!(c.objects[1].kind, CHANGE_CREATED);
    assert_eq!(c.objects[1].actions, vec!["modifié", "créé"]);
    assert_eq!(c.objects[0].kind, CHANGE_DELETED);
    assert_eq!(c.sessions.len(), 2);
    assert_eq!(c.skipped, 1);
    assert_eq!(c.people["u1"], "Une Personne");
    assert_eq!(c.buckets.iter().map(|b| b.count).sum::<usize>(), 3);
}
