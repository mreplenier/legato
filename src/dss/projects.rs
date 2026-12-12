//! Projects, recipes, datasets as objects, and the listings that type them.

use crate::i18n::tr;
use std::collections::HashMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::datasets::read_dataset_settings;
use super::{Client, Obj, arr_of, escape, nullable, obj_of, str_of};
use crate::model::{Detail, Graph, NodeKind};

/// The summary DSS returns from the project list endpoint.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(rename = "projectKey", default, deserialize_with = "nullable")]
    pub key: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(rename = "ownerLogin", default, deserialize_with = "nullable")]
    pub owner_login: String,
    /// The owner as people know them; the login is only a badge number.
    #[serde(rename = "ownerDisplayName", default, skip_serializing_if = "String::is_empty", deserialize_with = "nullable")]
    pub owner_name: String,
    #[serde(rename = "shortDesc", default, deserialize_with = "nullable")]
    pub description: String,
    #[serde(default, deserialize_with = "nullable", serialize_with = "super::null_empty")]
    pub tags: Vec<String>,
    /// The last modification in epoch milliseconds, read from the versionTag DSS
    /// puts on every summary. Zero means the instance did not say, and the
    /// interface then shows no date rather than a made-up one.
    #[serde(rename = "modifiedOn", default, skip_serializing_if = "is_zero", deserialize_with = "nullable")]
    pub modified_on: i64,
    #[serde(rename = "versionTag", default, skip_serializing)]
    version_tag: Option<VersionTag>,
}

/// The body of the project duplication endpoint.
///
/// Connection and code-environment remapping are the fields that matter for
/// per-developer sandboxes: a sandbox should read the same sources but must not
/// write over the shared project's managed datasets.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateOptions {
    pub target_project_key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target_project_name: String,
    #[serde(rename = "targetProjectFolderId", skip_serializing_if = "String::is_empty")]
    pub target_project_folder: String,
    /// MINIMAL, SHARING, FULL or NONE. Dataiku documents the accepted values
    /// but not their semantics, so this client defaults to MINIMAL — the least
    /// data-copying of them — and leaves the choice explicit rather than
    /// guessing on the caller's behalf.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub duplication_mode: String,
    pub export_analysis_models: bool,
    pub export_saved_models: bool,
    pub export_git_repository: bool,
    pub export_insights_data: bool,
    pub export_uploads: bool,
}

/// What the duplication endpoint returns.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DuplicateResult {
    pub project_key: String,
    pub target_project_key: String,
    #[serde(rename = "targetProjectFolderId")]
    pub target_project_folder: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct VersionTag {
    #[serde(rename = "lastModifiedOn", default, deserialize_with = "nullable")]
    last_modified_on: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl Client {
    /// Every project the API key can read. DSS documents no pagination here and
    /// returns the complete array.
    pub async fn list_projects(&self) -> Result<Vec<Project>> {
        let mut out: Vec<Project> = self.get("/projects/", &[]).await?;
        for p in &mut out {
            if p.modified_on == 0 {
                p.modified_on = p.version_tag.as_ref().map(|v| v.last_modified_on).unwrap_or(0);
            }
        }
        // DSS returns creation order; alphabetical is what a picker needs.
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }

    /// Copies a project into a new project key.
    ///
    /// This requires ADMIN on the *source* project — notably not the global
    /// right to create projects, which is a separate permission. That
    /// distinction is what decides whether per-branch sandbox projects can be
    /// created without an administrator's involvement, so callers should
    /// surface a 403 here as a permission to request rather than as a failure.
    pub async fn duplicate(&self, project_key: &str, opts: &DuplicateOptions) -> Result<DuplicateResult> {
        let mut opts = opts.clone();
        if opts.duplication_mode.is_empty() {
            opts.duplication_mode = "MINIMAL".into();
        }
        let path = format!("/projects/{}/duplicate/", escape(project_key));
        self.post(&path, &[], Some(&opts)).await
    }

    /// A recipe's settings and payload.
    ///
    /// DSS warns that responses carry attributes beyond the documented ones and
    /// that a write must be based on the matching read, so the settings are a
    /// generic map: a struct would silently discard whatever this DSS version
    /// adds, and writing it back would erase those fields.
    pub async fn recipe(&self, project_key: &str, name: &str) -> Result<RecipeAndPayload> {
        let path = format!("/projects/{}/recipes/{}", escape(project_key), escape(name));
        self.get(&path, &[]).await
    }

    /// Writes a recipe's settings and payload back: what a matching read
    /// returned, with only the intended change applied.
    pub async fn save_recipe(&self, project_key: &str, name: &str, rp: &RecipeAndPayload) -> Result<()> {
        let path = format!("/projects/{}/recipes/{}", escape(project_key), escape(name));
        self.put::<Value>(&path, &[], rp).await.map(|_| ())
    }

    /// Changes a recipe's name. A name written into the definition would not
    /// move the recipe: DSS keeps it under the name in the path, in files named
    /// after it, and commits the move as "Renamed recipe old to new".
    ///
    /// Client-only endpoint, the twin of renameDataset (dataikuapi 15.0.2).
    pub async fn rename_recipe(&self, project_key: &str, name: &str, new_name: &str) -> Result<()> {
        let new_name = new_name.trim();
        if new_name.is_empty() || new_name == name {
            bail!("{}", tr("new name empty or unchanged", "nouveau nom vide ou identique"));
        }
        super::create::valid_name(new_name)?;
        let body = serde_json::json!({"oldName": name, "newName": new_name});
        let path = format!("/projects/{}/actions/renameRecipe", escape(project_key));
        self.post::<Value>(&path, &[], Some(&body)).await.map(|_| ())
    }

    /// A dataset's full definition, kept as a generic map for the same
    /// round-tripping reason as a recipe.
    pub async fn dataset(&self, project_key: &str, name: &str) -> Result<Obj> {
        let path = format!("/projects/{}/datasets/{}", escape(project_key), escape(name));
        let v: Value = self.get(&path, &[]).await?;
        Ok(match v {
            Value::Object(m) => m,
            _ => Obj::new(),
        })
    }

    /// The project's internal Git state. Informational only: the checkout is
    /// global to the project and shared by every collaborator.
    pub async fn git_status(&self, project_key: &str) -> Result<GitStatus> {
        let path = format!("/projects/{}/git/status", escape(project_key));
        self.get(&path, &[]).await
    }

    /// Every dataset of a project with its columns, from one request: the
    /// listing already carries each schema.
    ///
    /// A dataset whose schema DSS does not know comes back with no columns
    /// rather than being dropped, so that "no columns here" stays
    /// distinguishable from "does not exist".
    pub async fn schemas(&self, project_key: &str) -> Result<Vec<DatasetSchema>> {
        Ok(schemas_of(&self.list_dataset_summaries(project_key).await?))
    }

    /// Each recipe of a project and what kind it is. One request.
    pub async fn recipe_types(&self, project_key: &str) -> Result<HashMap<String, String>> {
        self.list_types(&format!("/projects/{}/recipes/", escape(project_key))).await
    }

    async fn list_types(&self, path: &str) -> Result<HashMap<String, String>> {
        let raw: Vec<Obj> = self.get(path, &[]).await?;
        Ok(raw
            .iter()
            .filter_map(|e| {
                let (name, kind) = (str_of(e, "name"), str_of(e, "type"));
                (!name.is_empty() && !kind.is_empty()).then(|| (name.to_string(), kind.to_string()))
            })
            .collect())
    }

    /// Both listings, read together.
    pub async fn object_types(&self, project_key: &str) -> Result<ObjectTypes> {
        let (recipes, datasets) = tokio::join!(self.recipe_types(project_key), self.list_dataset_summaries(project_key));
        let mut out = ObjectTypes::default();
        let recipe_err = match recipes {
            Ok(m) => {
                out.recipes = m;
                None
            }
            Err(e) => Some(e),
        };
        match datasets {
            Ok(defs) => {
                for def in &defs {
                    let (name, kind) = (str_of(def, "name"), str_of(def, "type"));
                    if name.is_empty() {
                        continue;
                    }
                    if !kind.is_empty() {
                        out.datasets.insert(name.into(), kind.into());
                    }
                    out.details.insert(name.into(), read_dataset_settings(name, def).details());
                }
                out.schemas = Some(schemas_of(&defs));
            }
            // Half an answer is worth having: recipes without dataset types
            // still give the chips and the code search.
            Err(e) => {
                if let Some(re) = recipe_err {
                    return Err(re.context(e.to_string()));
                }
            }
        }
        Ok(out)
    }
}

/// A recipe's settings together with its code.
///
/// The payload is a string for both flavours of recipe: the script itself for
/// code recipes, and a JSON-encoded blob of settings for visual ones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecipeAndPayload {
    #[serde(default, deserialize_with = "nullable")]
    pub recipe: Obj,
    #[serde(default, deserialize_with = "nullable")]
    pub payload: String,
}

/// The recipe types whose payload is a script a person wrote and can edit as
/// text. The others carry a JSON blob of settings in the same field, and
/// handing that to a text editor would be a way to corrupt a recipe with a
/// stray comma.
const CODE_RECIPE_TYPES: &[&str] = &[
    "python",
    "r",
    "sql_query",
    "sql_script",
    "hive",
    "impala",
    "spark_sql_query",
    "pyspark",
    "sparkr",
    "spark_scala",
    "shell",
    "streaming_spark_scala",
    "cpython",
    "julia",
];

/// Whether a recipe type's payload is editable source code. A type this client
/// has never heard of whose name says sql is far more likely a query than a
/// settings blob, so it is treated as code: the worst case is recoverable.
pub fn is_code_recipe(recipe_type: &str) -> bool {
    CODE_RECIPE_TYPES.contains(&recipe_type) || recipe_type.to_lowercase().contains("sql")
}

impl RecipeAndPayload {
    /// The recipe's type, which decides whether its payload is code.
    pub fn r#type(&self) -> &str {
        str_of(&self.recipe, "type")
    }

    /// What the recipe says about itself: its description and its tags.
    pub fn labels(&self) -> (String, Vec<String>) {
        let desc = super::first_string(&self.recipe, &["shortDesc", "description"]).to_string();
        (desc, strings_of(self.recipe.get("tags")))
    }

    /// Writes a description and tags into the definition as read, and says
    /// whether that changed anything: an unchanged save is a commit in the
    /// project's history for nothing, and is not sent.
    pub fn set_labels(&mut self, desc: &str, tags: &[String]) -> bool {
        let (old_desc, old_tags) = self.labels();
        if old_desc == desc && old_tags == tags {
            return false;
        }
        self.recipe.insert("shortDesc".into(), Value::String(desc.into()));
        self.recipe.insert("tags".into(), Value::from(tags.to_vec()));
        true
    }
}

/// The non-empty strings of a JSON list.
pub fn strings_of(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// The working-copy state of a project's internal Git repository.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitStatus {
    #[serde(deserialize_with = "nullable")]
    pub current_branch: String,
    #[serde(deserialize_with = "nullable")]
    pub clean: bool,
    #[serde(deserialize_with = "nullable")]
    pub has_uncommitted_changes: bool,
    #[serde(deserialize_with = "nullable")]
    pub tracking_count: i64,
    #[serde(deserialize_with = "nullable")]
    pub added: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub changed: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub removed: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub missing: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub modified: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub conflicting: Vec<String>,
    #[serde(deserialize_with = "nullable")]
    pub untracked: Vec<String>,
}

/// One field of a dataset's schema.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(rename = "type", default, deserialize_with = "nullable")]
    pub r#type: String,
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "nullable")]
    pub comment: String,
}

impl Column {
    pub fn new(name: impl Into<String>, ty: impl Into<String>) -> Column {
        Column { name: name.into(), r#type: ty.into(), comment: String::new() }
    }
}

/// A dataset and the columns it holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DatasetSchema {
    pub name: String,
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    #[serde(default)]
    pub columns: Vec<Column>,
}

/// The column index out of a dataset listing, so that the flow, which reads
/// that listing anyway, gets it without a request of its own.
pub fn schemas_of(defs: &[Obj]) -> Vec<DatasetSchema> {
    let mut out: Vec<DatasetSchema> = defs
        .iter()
        .filter(|d| !str_of(d, "name").is_empty())
        .map(|def| DatasetSchema {
            name: str_of(def, "name").into(),
            r#type: str_of(def, "type").into(),
            columns: obj_of(def, "schema")
                .map(|s| arr_of(s, "columns"))
                .unwrap_or(&[])
                .iter()
                .filter_map(Value::as_object)
                .map(|c| Column {
                    name: str_of(c, "name").into(),
                    r#type: str_of(c, "type").into(),
                    comment: str_of(c, "comment").into(),
                })
                .collect(),
        })
        .collect();
    // Alphabetical: the listing order is DSS's own and means nothing to a reader.
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// What each object of a project is, read from the listings.
///
/// The flow graph is supposed to carry this on each node, and on the instances
/// probed so far it carries neither the recipe type nor the dataset type. The
/// listings do, one request each. Keyed by bare name and split by kind, because
/// a recipe may share a name with a dataset.
#[derive(Clone, Debug, Default)]
pub struct ObjectTypes {
    pub recipes: HashMap<String, String>,
    pub datasets: HashMap<String, String>,
    /// Each dataset's inspector lines, from the same listing.
    pub details: HashMap<String, Vec<Detail>>,
    /// The project's column index. `None` when the listing could not be read,
    /// which is not the same as a project with no datasets.
    pub schemas: Option<Vec<DatasetSchema>>,
}

impl ObjectTypes {
    /// Fills in what the flow graph left empty. Anything without an entry keeps
    /// the empty type it had: unmarked rather than mislabelled.
    pub fn attach_types(&self, g: &mut Graph) {
        for n in &mut g.nodes {
            // An object of another project is not in this project's listing,
            // and a local dataset may share its bare name.
            if n.kind == NodeKind::Dataset && !n.foreign() {
                if let Some(d) = self.details.get(&n.name) {
                    n.details = Some(d.clone());
                }
            }
            if !n.sub_type.is_empty() {
                continue;
            }
            let found = match n.kind {
                NodeKind::Recipe => self.recipes.get(&n.name),
                NodeKind::Dataset => self.datasets.get(&n.name),
                _ => None,
            };
            if let Some(t) = found {
                n.sub_type = t.clone();
            }
        }
    }
}
