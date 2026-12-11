//! zoneplan_test.go and delete_test.go's zone cases, ported: objects moved to
//! a zone, planned before anything moves, and a zone edited or coloured.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::dss::fake::{body, client};

fn zoned_graph() -> Graph {
    let node = |id: &str, name: &str, kind, zone: &str, foreign: &str| Node {
        id: id.into(),
        name: name.into(),
        kind,
        zone: zone.into(),
        foreign_project: foreign.into(),
        ..Default::default()
    };
    let mut g = Graph::new(
        "P",
        vec![
            node("a", "a", NodeKind::Dataset, "z1", ""),
            node("r", "r", NodeKind::Recipe, "z1", ""),
            node("b", "b", NodeKind::Dataset, "", ""),
            node("c", "c", NodeKind::Dataset, "z2", ""),
            node("O.x", "x", NodeKind::Dataset, "", "O"),
        ],
        vec![],
    );
    g.zones = vec![
        Zone { id: "z1".into(), name: "Collecte".into(), ..Default::default() },
        Zone { id: "z2".into(), name: "Reporting".into(), ..Default::default() },
    ];
    g
}

fn refs(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

/// The plan says what moves and from where, what is already there, and what
/// stays and why — before anything moves.
#[test]
fn a_zone_plan_sorts_what_moves_from_what_does_not() {
    let plan = plan_zone_move(&zoned_graph(), "z2", "", &refs(&["a", "r", "b", "c", "O.x", "gone", "a"])).unwrap();
    assert!(plan.zone_name == "Reporting" && !plan.create, "target = {:?} create={}", plan.zone_name, plan.create);
    let moving: Vec<String> = plan.moving.iter().map(|m| format!("{}<{}", m.r#ref, m.from_name)).collect();
    assert_eq!(moving.join(","), "a<Collecte,r<Collecte,b<Zone par défaut");
    assert!(plan.already.len() == 1 && plan.already[0].r#ref == "c", "already = {:?}", plan.already);
    let r = &plan.refused;
    assert!(r.len() == 2 && r[0].reason.contains("projet O") && r[1].reason == "n'est plus dans le flow", "refused = {r:?}");
}

/// A « new » zone whose name is taken is the existing one, and the plan says
/// so rather than creating a second zone of the same name.
#[test]
fn a_new_zone_with_a_taken_name_is_the_existing_one() {
    let plan = plan_zone_move(&zoned_graph(), "", "reporting", &refs(&["a"])).unwrap();
    assert!(!plan.create && plan.zone == "z2" && !plan.note.is_empty(), "plan = {plan:?}");
    let fresh = plan_zone_move(&zoned_graph(), "", "Nouvelle", &refs(&["a", "c"])).unwrap();
    assert!(fresh.create && fresh.moving.len() == 2 && fresh.already.is_empty(), "fresh = {fresh:?}");
}

#[test]
fn a_zone_plan_refuses_an_unknown_zone() {
    assert!(plan_zone_move(&zoned_graph(), "z9", "", &refs(&["a"])).is_err(), "a zone the project does not have is not a target");
    assert!(plan_zone_move(&zoned_graph(), "", "", &refs(&["a"])).is_err(), "no target is not a plan");
}

/// A new zone always has a colour — DSS refuses one without — and not one a
/// zone of the project already wears.
#[test]
fn a_new_zone_gets_a_colour_no_other_zone_wears() {
    assert_eq!(zone_color_for(&[]), ZONE_PALETTE[0], "first zone");
    let coloured = |c: &str| Zone { color: c.into(), ..Default::default() };
    assert_eq!(zone_color_for(&[coloured("#2AB1AC"), coloured("#4c8dff")]), "#9b7fe8", "third zone");
    let all: Vec<Zone> = (0..=ZONE_PALETTE.len()).map(|i| coloured(ZONE_PALETTE[i % ZONE_PALETTE.len()])).collect();
    assert!(!zone_color_for(&all).is_empty(), "past the palette, still a colour");
}

/// A zone is edited on what the instance returned: the fields not named stay
/// as they were, and a colour that is not one is refused rather than written.
#[test]
fn editing_a_zone_keeps_what_it_does_not_name() {
    let Value::Object(mut z) = json!({"id": "z1", "name": "Contrats", "color": "#9b7fe8", "position": {"x": 3}}) else { unreachable!() };
    assert!(edit_zone(&mut z, "Contrats et polices", "#2AB1AC").unwrap(), "changed");
    assert!(
        z["name"] == "Contrats et polices" && z["color"] == "#2ab1ac" && z.contains_key("position") && z["id"] == "z1",
        "zone = {z:?}"
    );
    assert!(!edit_zone(&mut z, "Contrats et polices", "#2ab1ac").unwrap(), "the same name and colour are not a change");
    assert!(edit_zone(&mut z, "", "bleu").is_err(), "a colour that is not #rrggbb is refused");
}

// delete_test.go's zone cases: objects moved into a zone.

fn zone_ref(id: &str, ty: &str) -> ZoneRef {
    ZoneRef { object_id: id.into(), object_type: ty.into(), ..Default::default() }
}

#[tokio::test]
async fn move_to_zone_posts_the_item_the_read_spelling() {
    let posted = Arc::new(Mutex::new(Vec::new()));
    let seen = posted.clone();
    let c = client(Arc::new(move |_, path, raw| {
        seen.lock().unwrap().push((path.to_string(), serde_json::from_str::<Value>(raw).unwrap_or_default()));
        body("{}")
    }))
    .await;
    let (moved, res) = c.move_to_zone("P", "z-sinistres", &[zone_ref("scores", "DATASET"), zone_ref("compute_scores", "RECIPE")]).await;
    res.unwrap();
    assert_eq!(moved, ["scores", "compute_scores"]);
    let posted = posted.lock().unwrap();
    let (path, first) = &posted[0];
    assert_eq!(path, "/public/api/projects/P/flow/zones/z-sinistres/items");
    // The project key is filled in rather than required of the caller.
    assert!(first["projectKey"] == "P" && first["objectId"] == "scores" && first["objectType"] == "DATASET", "corps = {first}");
}

#[tokio::test]
async fn move_to_zone_refuses_an_empty_target() {
    let c = client(Arc::new(|_, _, _| body("{}"))).await;
    assert!(c.move_to_zone("P", "", &[zone_ref("x", "DATASET")]).await.1.is_err(), "zone vide acceptée");
    assert!(c.move_to_zone("P", "z", &[]).await.1.is_err(), "déplacement sans objet accepté");
}
