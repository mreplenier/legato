//! Moving objects between flow zones, and editing the zones themselves.
//!
//! A zone is a partition the authors of the project made on purpose, and this
//! client's whole layout follows it to the letter. Putting an object in the
//! wrong zone is an expensive mistake, and fixing it should take one gesture.
//!
//! DSS holds an object in exactly one zone, so a move is an add: posting an item
//! into a zone takes it out of the one it was in. The DELETE on the same
//! collection is deliberately not used — it puts the object in the default zone,
//! a different act from moving it.
//!
//! Client-only endpoints, like everything about zones: the Python client reaches
//! them, the published REST reference does not describe them.

use crate::i18n::tr;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::flow::ZoneResponse;
use super::{Client, Obj, escape, first_non_empty, str_of};
use crate::model::{Graph, Node, NodeKind, Zone};

/// One object to move, in the vocabulary the zone endpoints use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneRef {
    #[serde(default)]
    pub project_key: String,
    #[serde(default)]
    pub object_id: String,
    #[serde(default)]
    pub object_type: String,
}

/// What DSS calls a kind of object inside a zone. Not the build vocabulary: a
/// recipe is not buildable but it very much lives in a zone.
fn zone_object_type(kind: NodeKind) -> Option<&'static str> {
    Some(match kind {
        NodeKind::Dataset => "DATASET",
        NodeKind::Recipe => "RECIPE",
        NodeKind::ManagedFolder => "MANAGED_FOLDER",
        NodeKind::SavedModel => "SAVED_MODEL",
        NodeKind::ModelEvaluationStore => "MODEL_EVALUATION_STORE",
        NodeKind::StreamingEndpoint => "STREAMING_ENDPOINT",
        NodeKind::Unknown => return None,
    })
}

/// The reference for one node of the flow.
pub fn zone_ref_for(project_key: &str, node: &Node) -> Result<ZoneRef> {
    if node.foreign() {
        bail!("{}", tr(format!("{} belongs to project {}: its zones are set from there", node.name, node.foreign_project), format!("{} appartient au projet {} : ses zones se règlent depuis là-bas", node.name, node.foreign_project)));
    }
    let ty = zone_object_type(node.kind).ok_or_else(|| anyhow!("{}", tr(format!("{} is not an object a zone can hold", node.name), format!("{} n'est pas un objet qu'une zone peut contenir", node.name))))?;
    Ok(ZoneRef { project_key: project_key.into(), object_id: node.id.clone(), object_type: ty.into() })
}

/// What a new zone is coloured from. DSS refuses a zone without a colour, and
/// the first entry is the one the Python client sends when given none; the rest
/// are the flow's own kind colours.
const ZONE_PALETTE: [&str; 7] = ["#2ab1ac", "#4c8dff", "#9b7fe8", "#e5a83b", "#e86a8c", "#46c0a0", "#8a8f98"];

/// The palette a zone's colour is offered from, the same list new zones are
/// coloured from, so the two agree.
pub fn zone_palette() -> Vec<&'static str> {
    ZONE_PALETTE.to_vec()
}

/// The colour of a new zone: the first of the palette no zone of the project
/// already wears, so two neighbouring boxes are told apart.
pub fn zone_color_for(existing: &[Zone]) -> String {
    let used: std::collections::HashSet<String> = existing.iter().map(|z| z.color.to_lowercase()).collect();
    ZONE_PALETTE
        .iter()
        .find(|c| !used.contains(**c))
        .unwrap_or(&ZONE_PALETTE[existing.len() % ZONE_PALETTE.len()])
        .to_string()
}

fn zone_path(project_key: &str, zone_id: &str) -> String {
    format!("/projects/{}/flow/zones/{}", escape(project_key), escape(zone_id))
}

impl Client {
    /// Puts objects into a zone, and returns those that landed. One call per
    /// object, because that is the shape of the endpoint; nothing transactional
    /// is pretended, so a failure halfway says what had already moved.
    pub async fn move_to_zone(&self, project_key: &str, zone_id: &str, refs: &[ZoneRef]) -> (Vec<String>, Result<()>) {
        let zone_id = zone_id.trim();
        if zone_id.is_empty() {
            return (Vec::new(), Err(anyhow!("{}", tr("no zone given", "aucune zone indiquée"))));
        }
        if refs.is_empty() {
            return (Vec::new(), Err(anyhow!("{}", tr("no object to move", "aucun objet à déplacer"))));
        }
        let path = format!("{}/items", zone_path(project_key, zone_id));
        let mut moved = Vec::with_capacity(refs.len());
        for r in refs {
            if r.object_id.is_empty() || r.object_type.is_empty() {
                return (moved, Err(anyhow!("{}", tr("incomplete object in the move request", "objet incomplet dans la demande de déplacement"))));
            }
            let mut r = r.clone();
            if r.project_key.is_empty() {
                r.project_key = project_key.into();
            }
            if let Err(e) = self.post::<Value>(&path, &[], Some(&r)).await {
                return (moved, Err(e.context(tr(format!("moving {}", r.object_id), format!("déplacement de {}", r.object_id)))));
            }
            moved.push(r.object_id);
        }
        (moved, Ok(()))
    }

    /// Adds a zone to a project. Moving an object somewhere that does not exist
    /// yet is the ordinary reason to want one.
    pub async fn create_zone(&self, project_key: &str, name: &str, color: &str) -> Result<Zone> {
        let name = name.trim();
        if name.is_empty() {
            bail!("{}", tr("empty zone name", "nom de zone vide"));
        }
        let color = if color.is_empty() { ZONE_PALETTE[0] } else { color };
        let body = serde_json::json!({"name": name, "color": color});
        let path = format!("/projects/{}/flow/zones/", escape(project_key));
        let resp: ZoneResponse = self.post(&path, &[], Some(&body)).await?;
        Ok(Zone {
            id: first_non_empty(&[&resp.id, &resp.name, name]).into(),
            name: first_non_empty(&[&resp.name, name]).into(),
            color: first_non_empty(&[&resp.color, color]).into(),
            empty: false,
        })
    }

    /// One zone whole, as the instance holds it: a zone carries more than a name
    /// and a colour on some versions, and a save built from those two would
    /// drop the rest.
    pub async fn zone_settings(&self, project_key: &str, zone_id: &str) -> Result<Obj> {
        let v: Value = self.get(&zone_path(project_key, zone_id), &[]).await?;
        Ok(v.as_object().cloned().unwrap_or_default())
    }

    /// Writes a zone back: what `zone_settings` returned, changed fields only.
    pub async fn save_zone(&self, project_key: &str, zone_id: &str, settings: &Obj) -> Result<()> {
        self.put::<Value>(&zone_path(project_key, zone_id), &[], settings).await.map(|_| ())
    }

    /// Removes a zone. DSS puts what it held back in the default zone.
    pub async fn delete_zone(&self, project_key: &str, zone_id: &str) -> Result<()> {
        self.del(&zone_path(project_key, zone_id), &[]).await
    }
}

/// What moving a set of objects into a zone would do, said before anything
/// moves: some are already there, some belong to another project, and the zones
/// they leave are part of what is being decided.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZonePlan {
    /// The target's id, empty when it is to be created.
    pub zone: String,
    pub zone_name: String,
    pub create: bool,
    pub moving: Vec<ZoneMove>,
    pub already: Vec<ZoneMove>,
    pub refused: Vec<ZoneRefusal>,
    /// What the plan decided on the reader's behalf, said.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// One object and the zone it is in now.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneMove {
    pub r#ref: String,
    pub name: String,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    pub from_name: String,
}

/// One object the move leaves where it is, and why.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ZoneRefusal {
    pub r#ref: String,
    pub name: String,
    pub reason: String,
}

/// What moving refs into a zone would do. Pure: the graph already knows every
/// object's zone, so the plan costs no request. The target is an existing
/// zone's id or the name of one to create.
pub fn plan_zone_move(g: &Graph, zone_id: &str, new_zone: &str, refs: &[String]) -> Result<ZonePlan> {
    let (zone_id, new_zone) = (zone_id.trim(), new_zone.trim());
    let names: std::collections::HashMap<&str, &str> =
        g.zones.iter().map(|z| (z.id.as_str(), first_non_empty(&[&z.name, &z.id]))).collect();
    let mut plan = ZonePlan::default();
    if !new_zone.is_empty() {
        plan.zone_name = new_zone.into();
        plan.create = true;
        if let Some(z) = g.zones.iter().find(|z| first_non_empty(&[&z.name, &z.id]).to_lowercase() == new_zone.to_lowercase()) {
            plan.zone = z.id.clone();
            plan.zone_name = names[z.id.as_str()].into();
            plan.create = false;
            let zone = &plan.zone_name;
            plan.note = tr(
                format!("zone {zone} already exists: the objects go there, rather than into a second zone of the same name."),
                format!("la zone {zone} existe déjà : les objets y vont, plutôt que dans une seconde zone du même nom."),
            );
        }
    } else if !zone_id.is_empty() {
        let name = names.get(zone_id).ok_or_else(|| anyhow!("{}", tr(format!("zone {zone_id} is not in this project"), format!("la zone {zone_id} n'est pas dans ce projet"))))?;
        plan.zone = zone_id.into();
        plan.zone_name = name.to_string();
    } else {
        bail!("{}", tr("no target zone", "aucune zone cible"));
    }
    let mut seen = std::collections::HashSet::new();
    for r in refs {
        if r.is_empty() || !seen.insert(r) {
            continue;
        }
        let Some(node) = g.node(r) else {
            plan.refused.push(ZoneRefusal { r#ref: r.clone(), name: r.clone(), reason: tr("is no longer in the flow", "n'est plus dans le flow").into() });
            continue;
        };
        if let Err(e) = zone_ref_for(&g.project_key, node) {
            plan.refused.push(ZoneRefusal { r#ref: r.clone(), name: node.name.clone(), reason: e.to_string() });
            continue;
        }
        let from_name = if node.zone.is_empty() {
            tr("Default zone", "Zone par défaut").to_string()
        } else {
            first_non_empty(&[names.get(node.zone.as_str()).copied().unwrap_or(""), &node.zone]).to_string()
        };
        let mv = ZoneMove {
            r#ref: r.clone(),
            name: node.name.clone(),
            kind: node.kind.to_string(),
            from: node.zone.clone(),
            from_name,
        };
        if !plan.create && node.zone == plan.zone {
            plan.already.push(mv);
        } else {
            plan.moving.push(mv);
        }
    }
    Ok(plan)
}

/// Applies a rename and a recolour to a zone as it was read, and says whether
/// anything changed. The fields not named here are left exactly as they were.
pub fn edit_zone(settings: &mut Obj, name: &str, color: &str) -> Result<bool> {
    let (name, color) = (name.trim(), color.trim());
    let mut changed = false;
    if !name.is_empty() && str_of(settings, "name") != name {
        settings.insert("name".into(), Value::String(name.into()));
        changed = true;
    }
    if !color.is_empty() {
        if !valid_color(color) {
            bail!("{}", tr(format!("colour {color:?}: expected #rrggbb"), format!("couleur {color:?} : attendu #rrggbb")));
        }
        if !str_of(settings, "color").eq_ignore_ascii_case(color) {
            settings.insert("color".into(), Value::String(color.to_lowercase()));
            changed = true;
        }
    }
    Ok(changed)
}

fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests;
