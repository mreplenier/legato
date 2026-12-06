//! The settings panel: the configuration, read and written, and the checks
//! that try a connection before it is saved.
//!
//! The settings never send a secret back to the page. They say only whether a
//! secret exists and where it comes from, and take a new value as an explicit
//! field: a GET that returned keys would put them in the page's memory and in
//! every network log, for no gain, since a field nobody can read is exactly as
//! editable as one they can.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::flow::unique_non_empty;
use super::history::{Answer, answer};
use super::{Caches, ErrorResponse, Server, bad, ok, plain};
use crate::config::{self, Config, GITLAB_SECRET_NAME, Instance, Role, SNOWFLAKE_SECRET_NAME, SQL_KEYWORD_CASES, THEMES};
use crate::dss::sqlrules::{FORMAT_STEPS, FormatStep, LINT_RULES, SqlRule, known_format_step, known_lint_rule};
use crate::dss::{self, Client};
use crate::i18n::LANGUAGES;

use crate::{secret, snowflake};

/// A secret, without its value.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SecretState {
    /// A value is resolvable from some source.
    pub(crate) configured: bool,
    /// Where the effective value comes from, in the person's words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) source: String,
    /// The environment variable that overrides everything else.
    pub(crate) env_var: String,
    /// The environment wins: the page disables the field, since a value an
    /// export silently overrides is the kind of thing people debug for an hour.
    pub(crate) from_env: bool,
    /// The value sits in plaintext in config.json, which the next save moves
    /// into the trousseau.
    pub(crate) in_file: bool,
}

impl SecretState {
    fn of(env_var: String, in_file: bool, resolved: anyhow::Result<(String, String)>) -> SecretState {
        let source = resolved.map(|(_, source)| source).unwrap_or_default();
        SecretState { configured: !source.is_empty(), from_env: source.starts_with('$'), source, env_var, in_file }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsInstance {
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) role: String,
    pub(crate) insecure_skip_verify: bool,
    pub(crate) writable: bool,
    pub(crate) key: SecretState,
    /// The declared instance variables as the panel edits them.
    pub(crate) variables: String,
}

#[derive(Serialize)]
pub(crate) struct SettingsSnowflake {
    pub(crate) account: String,
    pub(crate) warehouse: String,
    pub(crate) role: String,
    pub(crate) database: String,
    pub(crate) schema: String,
    pub(crate) connections: Vec<String>,
    pub(crate) token: SecretState,
}

#[derive(Serialize)]
pub(crate) struct SettingsGitLab {
    pub(crate) url: String,
    pub(crate) group: String,
    pub(crate) token: SecretState,
}

#[derive(Serialize)]
pub(crate) struct Switch<T: Serialize> {
    #[serde(flatten)]
    pub(crate) item: T,
    pub(crate) on: bool,
}

/// Where the settings live and how well the secrets are protected, said
/// plainly — "not encrypted" included: a settings screen quiet about it
/// implies a guarantee it may not be giving.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StorageInfo {
    pub(crate) config_path: String,
    pub(crate) secrets_path: String,
    pub(crate) encrypted: bool,
    pub(crate) scheme: String,
    pub(crate) detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsResponse {
    pub(crate) instances: Vec<SettingsInstance>,
    pub(crate) gitlab: SettingsGitLab,
    pub(crate) default_instance: String,
    pub(crate) mirror_root: String,
    pub(crate) storage: StorageInfo,
    /// Leaves the user a scenario runs as out of every comparison.
    pub(crate) ignore_run_as: bool,
    pub(crate) theme: String,
    pub(crate) language: String,
    /// How the formatter writes SQL's words, and the case names are shown in.
    pub(crate) sql_keywords: String,
    pub(crate) sql_names: String,
    /// The formatter's steps and the linter's rules, each with whether it is
    /// on: the panel draws its switches from them.
    pub(crate) sql_format: Vec<Switch<&'static FormatStep>>,
    pub(crate) sql_lint: Vec<Switch<&'static SqlRule>>,
    pub(crate) snowflake: SettingsSnowflake,
}

/// A body read as Go's decoder with DisallowUnknownFields reads it: a field
/// this side does not know is refused rather than dropped.
fn strict<T: DeserializeOwned>(raw: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(raw).map_err(|e| bad(tr(format!("invalid request body: {e}"), format!("corps de requête invalide : {e}"))))
}

fn method_not_allowed(allow: &'static str) -> Response {
    let mut resp = plain(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
    resp.headers_mut().insert(header::ALLOW, HeaderValue::from_static(allow));
    resp
}

pub(crate) async fn handle_settings(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    match method {
        Method::GET => ok(&s.settings()),
        Method::POST => match strict(&raw) {
            Ok(body) => answer(s.save_settings(body)),
            Err(r) => r,
        },
        _ => method_not_allowed("GET, POST"),
    }
}

impl Server {
    /// The settings as the panel reads them: every secret by its state only.
    pub(crate) fn settings(&self) -> SettingsResponse {
        self.settings_snapshot(&self.config())
    }

    fn settings_snapshot(&self, cfg: &Config) -> SettingsResponse {
        let store = self.secrets();
        let instances = cfg
            .instances
            .iter()
            .map(|inst| SettingsInstance {
                name: inst.name.clone(),
                url: inst.url.clone(),
                role: inst.role.as_str().to_string(),
                insecure_skip_verify: inst.insecure_skip_verify,
                writable: inst.writable(),
                key: SecretState::of(inst.api_key_env_var(), !inst.api_key.is_empty(), inst.resolve_api_key(store)),
                variables: inst.variables.as_ref().map(config::declared_text).unwrap_or_default(),
            })
            .collect();
        let (gl, sf) = (&cfg.gitlab, &cfg.snowflake);
        let off = |ids: &[String]| ids.iter().cloned().collect::<HashSet<String>>();
        let (format_off, lint_off) = (off(&cfg.sql_format_off), off(&cfg.sql_lint_off));
        SettingsResponse {
            instances,
            gitlab: SettingsGitLab {
                url: gl.url.clone(),
                group: gl.group.clone(),
                token: SecretState::of("LEGATO_GITLAB_TOKEN".into(), !gl.token.is_empty(), gl.resolve_token(store)),
            },
            default_instance: cfg.default_instance.clone(),
            mirror_root: cfg.mirror_root.clone(),
            storage: self.storage_info(),
            ignore_run_as: cfg.compare.ignore_run_as,
            theme: cfg.theme.clone(),
            language: cfg.language.clone(),
            sql_keywords: cfg.sql_keywords.clone(),
            sql_names: cfg.sql_names.clone(),
            sql_format: FORMAT_STEPS.iter().map(|st| Switch { item: st, on: !format_off.contains(st.id) }).collect(),
            sql_lint: LINT_RULES.iter().map(|r| Switch { item: r, on: !lint_off.contains(r.id) }).collect(),
            snowflake: SettingsSnowflake {
                account: sf.account.clone(),
                warehouse: sf.warehouse.clone(),
                role: sf.role.clone(),
                database: sf.database.clone(),
                schema: sf.schema.clone(),
                connections: sf.connections.clone(),
                token: SecretState::of("LEGATO_SNOWFLAKE_TOKEN".into(), !sf.token.is_empty(), sf.resolve_token(store)),
            },
        }
    }

    fn storage_info(&self) -> StorageInfo {
        let encrypted = secret::encrypted();
        let detail = if self.store.is_none() {
            tr(
                "Keychain unavailable: the keys entered here will not be kept. Use environment variables.",
                "Trousseau indisponible : les clés saisies ici ne seront pas conservées. Utilisez les variables d'environnement.",
            )
        } else if encrypted {
            tr(
                "Encrypted by DPAPI with your Windows account: the file is unreadable on another machine or under another account.",
                "Chiffré par DPAPI avec votre compte Windows : le fichier est illisible sur une autre machine ou sous un autre compte.",
            )
        } else {
            tr(
                "Not encrypted on this platform: the file is readable by your account alone. To avoid any storage on disk, use environment variables.",
                "Non chiffré sur cette plateforme : le fichier est lisible par votre compte seul. Pour éviter tout stockage sur disque, utilisez les variables d'environnement.",
            )
        };
        StorageInfo {
            config_path: config::path().to_string_lossy().into_owned(),
            secrets_path: secret::path(&config::dir()).to_string_lossy().into_owned(),
            encrypted,
            scheme: secret::scheme().into(),
            detail: detail.into(),
        }
    }
}

/// A save. Secrets are options so that three intentions stay apart: absent
/// leaves it alone, empty deletes it, a value replaces it — a plain string
/// would make the page echo the current secret back on every save.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SettingsUpdate {
    #[serde(default, deserialize_with = "dss::nullable")]
    pub(crate) instances: Vec<InstanceUpdate>,
    #[serde(default)]
    pub(crate) gitlab: Option<GitLabUpdate>,
    #[serde(default)]
    pub(crate) default_instance: String,
    #[serde(default)]
    pub(crate) mirror_root: String,
    /// Options like the secrets: a body that predates a preference does not
    /// switch it off.
    #[serde(default)]
    pub(crate) ignore_run_as: Option<bool>,
    #[serde(default)]
    pub(crate) theme: Option<String>,
    #[serde(default)]
    pub(crate) language: Option<String>,
    #[serde(default)]
    pub(crate) sql_keywords: Option<String>,
    #[serde(default)]
    pub(crate) sql_names: Option<String>,
    #[serde(default)]
    pub(crate) snowflake: Option<SnowflakeUpdate>,
    /// What is switched off, by id; an empty list switches everything back on.
    #[serde(default)]
    pub(crate) sql_format_off: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) sql_lint_off: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnowflakeUpdate {
    #[serde(default)]
    pub(crate) account: String,
    #[serde(default)]
    pub(crate) warehouse: String,
    #[serde(default)]
    pub(crate) role: String,
    #[serde(default)]
    pub(crate) database: String,
    #[serde(default)]
    pub(crate) schema: String,
    #[serde(default, deserialize_with = "dss::nullable")]
    pub(crate) connections: Vec<String>,
    #[serde(default)]
    pub(crate) token: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct InstanceUpdate {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) role: String,
    #[serde(default)]
    pub(crate) insecure_skip_verify: bool,
    #[serde(default)]
    pub(crate) api_key: Option<String>,
    #[serde(default)]
    pub(crate) variables: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GitLabUpdate {
    #[serde(default)]
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) group: String,
    #[serde(default)]
    pub(crate) token: Option<String>,
}

/// Refuses an id the lists in dss do not have, and drops repeats: a typo kept
/// in the file would be a switch that looks set and does nothing.
fn known_ids(ids: &[String], known: fn(&str) -> bool, what: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = vec![];
    for id in ids {
        if !known(id) {
            return Err(format!("{what}{} {id:?}", tr(":", " :")));
        }
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    Ok(out)
}

fn refused(status: StatusCode, error: impl Into<String>) -> (StatusCode, ErrorResponse) {
    (status, ErrorResponse { error: error.into(), hint: String::new() })
}

/// The instance a secret name belongs to, as Instance::secret_name writes it.
fn instance_of_secret(name: &str) -> Option<&str> {
    name.strip_prefix("instance:")?.strip_suffix(":apiKey")
}

impl Server {
    /// A save: the configuration written, the secrets moved into the
    /// trousseau, every cache dropped; answers the settings as they now are.
    pub(crate) fn save_settings(&self, body: SettingsUpdate) -> Answer<SettingsResponse> {
        // Held throughout, as Go's mutex: the configuration and the clients
        // built from it are replaced in one critical section.
        let mut c = self.cfg.lock().unwrap();
        let cur = &c.cfg;
        let mut next = Config {
            default_instance: body.default_instance.trim().into(),
            mirror_root: body.mirror_root.trim().into(),
            sandboxes: cur.sandboxes.clone(),
            gitlab: cur.gitlab.clone(),
            compare: cur.compare.clone(),
            snowflake: cur.snowflake.clone(),
            theme: cur.theme.clone(),
            language: cur.language.clone(),
            sql_keywords: cur.sql_keywords.clone(),
            sql_names: cur.sql_names.clone(),
            sql_format_off: cur.sql_format_off.clone(),
            sql_lint_off: cur.sql_lint_off.clone(),
            instances: vec![],
        };
        if let Some(v) = body.ignore_run_as {
            next.compare.ignore_run_as = v;
        }
        let pick = |v: &Option<String>, allowed: &[&str], what: &str, into: &mut String| match v {
            Some(v) if !allowed.contains(&v.as_str()) => Err(refused(StatusCode::BAD_REQUEST, format!("{what}{} {v:?}", tr(":", " :")))),
            Some(v) => {
                *into = v.clone();
                Ok(())
            }
            None => Ok(()),
        };
        let case = tr("unknown case", "casse inconnue");
        if let Err(r) = pick(&body.theme, &THEMES, tr("unknown theme", "thème inconnu"), &mut next.theme)
            .and_then(|_| pick(&body.language, &LANGUAGES, tr("unknown language", "langue inconnue"), &mut next.language))
            .and_then(|_| pick(&body.sql_keywords, &SQL_KEYWORD_CASES, case, &mut next.sql_keywords))
            .and_then(|_| pick(&body.sql_names, &SQL_KEYWORD_CASES, case, &mut next.sql_names))
        {
            return Err(r);
        }
        if let Some(ids) = &body.sql_format_off {
            match known_ids(ids, known_format_step, tr("unknown formatting step", "étape de formatage inconnue")) {
                Ok(off) => next.sql_format_off = off,
                Err(e) => return Err(refused(StatusCode::BAD_REQUEST, e)),
            }
        }
        if let Some(ids) = &body.sql_lint_off {
            match known_ids(ids, known_lint_rule, tr("unknown linter rule", "règle du linter inconnue")) {
                Ok(off) => next.sql_lint_off = off,
                Err(e) => return Err(refused(StatusCode::BAD_REQUEST, e)),
            }
        }
        if let Some(gl) = &body.gitlab {
            (next.gitlab.url, next.gitlab.group) = (gl.url.trim().into(), gl.group.trim().into());
        }

        // The current instances, so a key already on disk is carried over or
        // migrated rather than lost; secrets are applied only once the
        // configuration validates, so a refused form cannot leave the
        // trousseau half updated.
        let previous: HashMap<&str, &Instance> = cur.instances.iter().map(|i| (i.name.as_str(), i)).collect();
        let has_store = self.store.is_some();
        let mut pending: Vec<(String, String)> = vec![];
        let mut live = HashSet::new();
        for u in &body.instances {
            let mut inst = Instance {
                name: u.name.trim().into(),
                url: u.url.trim().trim_end_matches('/').into(),
                role: Role(u.role.trim().into()),
                insecure_skip_verify: u.insecure_skip_verify,
                ..Default::default()
            };
            let old = previous.get(inst.name.as_str()).copied().cloned().unwrap_or_default();
            inst.variables = old.variables.clone();
            if let Some(text) = &u.variables {
                match config::parse_declared(text) {
                    Ok(vars) => inst.variables = vars,
                    Err(e) => return Err(refused(StatusCode::BAD_REQUEST, tr(format!("Instance variables of {}: {e:#}", inst.name), format!("Variables d'instance de {} : {e:#}", inst.name)))),
                }
            }
            match &u.api_key {
                // A new value, or a deletion, goes to the trousseau, and the
                // plaintext copy in config.json is dropped either way.
                Some(key) if has_store => pending.push((inst.secret_name(), key.trim().into())),
                // No trousseau: keeping the value in the file at least honours
                // the action, and the storage line already said so.
                Some(key) => inst.api_key = key.trim().into(),
                // An untouched plaintext key: every save moves it out of the
                // shareable file into the trousseau.
                None if has_store && !old.api_key.is_empty() => pending.push((inst.secret_name(), old.api_key.clone())),
                None => inst.api_key = old.api_key.clone(),
            }
            live.insert(inst.name.clone());
            next.instances.push(inst);
        }

        if let Some(sf) = &body.snowflake {
            let n = &mut next.snowflake;
            (n.account, n.warehouse, n.role) = (sf.account.trim().into(), sf.warehouse.trim().into(), sf.role.trim().into());
            (n.database, n.schema) = (sf.database.trim().into(), sf.schema.trim().into());
            n.connections = unique_non_empty(&sf.connections);
            match &sf.token {
                Some(t) if has_store => {
                    pending.push((SNOWFLAKE_SECRET_NAME.into(), t.trim().into()));
                    n.token.clear();
                }
                Some(t) => n.token = t.trim().into(),
                None => {}
            }
        }
        if !next.snowflake.token.is_empty() && has_store {
            pending.push((SNOWFLAKE_SECRET_NAME.into(), std::mem::take(&mut next.snowflake.token)));
        }
        match body.gitlab.as_ref().and_then(|g| g.token.as_ref()) {
            Some(t) if has_store => {
                pending.push((GITLAB_SECRET_NAME.into(), t.trim().into()));
                next.gitlab.token.clear();
            }
            Some(t) => next.gitlab.token = t.trim().into(),
            None if has_store && !next.gitlab.token.is_empty() => {
                pending.push((GITLAB_SECRET_NAME.into(), std::mem::take(&mut next.gitlab.token)));
            }
            None => {}
        }

        if let Err(e) = next.validate() {
            return Err((
                StatusCode::BAD_REQUEST,
                ErrorResponse {
                    error: format!("{e:#}"),
                    hint: tr("Each instance needs a name, an http(s) URL and a design or automation role.", "Chaque instance a besoin d'un nom, d'une URL en http(s) et d'un rôle design ou automation.").into(),
                },
            ));
        }
        if next.mirror_root.is_empty() {
            next.mirror_root = config::default_mirror_root().to_string_lossy().into_owned();
        }
        if let Err(e) = config::save(&next) {
            return Err(refused(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")));
        }
        if let Some(store) = &self.store {
            for (name, value) in &pending {
                store.set(name, value);
            }
            // A removed or renamed instance does not leave its key behind.
            for name in store.names() {
                if instance_of_secret(&name).is_some_and(|i| !live.contains(i)) {
                    store.delete(&name);
                }
            }
            if let Err(e) = store.save() {
                return Err(refused(StatusCode::INTERNAL_SERVER_ERROR, tr(format!("configuration saved but the keychain failed: {e:#}"), format!("configuration enregistrée mais le trousseau a échoué : {e:#}"))));
            }
        }

        crate::i18n::set(&next.language);
        c.cfg = next;
        c.clients.clear();
        let snapshot = self.settings_snapshot(&c.cfg);
        drop(c);
        self.forget_everything();
        Ok(snapshot)
    }

    /// Every cache here is keyed by instance name but holds what came back
    /// from a URL and a key, so a settings change drops them wholesale:
    /// rebuilding costs a round trip and is obviously correct, which a
    /// targeted eviction would not be. Who a key is and the variables it reads
    /// go too — Go kept them, though they depend on the key as much as the
    /// rest.
    fn forget_everything(&self) {
        *self.cache.write().unwrap() = Caches::default();
        self.sql_refused.lock().unwrap().clear();
        self.forget_early();
        self.search.forget();
        self.forget_histories();
        self.who.forget();
        self.vars.forget();
    }
}

/// The outcome of a connection probe.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestResult {
    pub(crate) ok: bool,
    pub(crate) message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) hint: String,
    #[serde(rename = "latencyMs")]
    pub(crate) latency_ms: i64,
    /// How many projects the key sees. Zero with ok is a real and confusing
    /// state — the key authenticates but has no project rights — and is said
    /// rather than hidden behind a green tick.
    pub(crate) projects: usize,
}

pub(crate) async fn handle_test_connection(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return method_not_allowed("POST");
    }
    match strict(&raw) {
        Ok(u) => ok(&s.test_instance(u).await),
        Err(r) => r,
    }
}

/// Who Snowflake sees.
#[derive(Serialize)]
pub(crate) struct SnowflakeTest {
    pub(crate) user: String,
    pub(crate) role: String,
    pub(crate) warehouse: String,
}

pub(crate) async fn handle_snowflake_test(State(s): State<Server>, method: Method, raw: Bytes) -> Response {
    if method != Method::POST {
        return super::not_allowed("POST");
    }
    match super::body(&raw) {
        Ok(u) => answer(s.test_snowflake(u).await),
        Err(r) => r,
    }
}

impl Server {
    /// Probes an instance with the values in the form, without saving them:
    /// testing the saved ones would make the person keep a URL they are not
    /// yet sure of.
    pub(crate) async fn test_instance(&self, u: InstanceUpdate) -> TestResult {
        let inst = Instance {
            name: u.name.trim().into(),
            url: u.url.trim().trim_end_matches('/').into(),
            role: Role(u.role.clone()),
            insecure_skip_verify: u.insecure_skip_verify,
            ..Default::default()
        };
        if inst.url.is_empty() {
            return TestResult { message: tr("Fill in the instance's URL before testing.", "Renseignez l'URL de l'instance avant de tester.").into(), ..Default::default() };
        }
        let mut key = u.api_key.as_deref().map(str::trim).unwrap_or("").to_string();
        if key.is_empty()
            && let Ok(saved) = self.config().instance(&inst.name)
        {
            key = saved.resolve_api_key(self.secrets()).map(|(k, _)| k).unwrap_or_default();
        }
        if key.is_empty() {
            return TestResult {
                message: tr("No API key to test.", "Aucune clé d'API à tester.").into(),
                hint: tr(format!("Enter a key in the field, or export {}.", inst.api_key_env_var()), format!("Saisissez une clé dans le champ, ou exportez {}.", inst.api_key_env_var())),
                ..Default::default()
            };
        }
        // One attempt only: a settings test should report a flaky instance
        // rather than quietly retry until it looks healthy.
        let opts = dss::Options { timeout: Duration::from_secs(15), max_retries: 0, ..Default::default() };
        let client = match Client::with_key(inst, &key, opts) {
            Ok(c) => c,
            Err(e) => return TestResult { message: format!("{e:#}"), ..Default::default() },
        };
        let start = Instant::now();
        let projects = tokio::time::timeout(Duration::from_secs(20), client.list_projects())
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("context deadline exceeded")));
        let latency_ms = start.elapsed().as_millis() as i64;
        match projects {
            Err(e) => TestResult {
                message: format!("{e:#}"),
                hint: if dss::is_forbidden(&e) {
                    tr(
                        "The instance answered, but the key is refused or has no rights. Check that it is active and personal.",
                        "L'instance a répondu, mais la clé est refusée ou sans droits. Vérifiez qu'elle est active et personnelle.",
                    )
                } else if dss::is_not_found(&e) {
                    tr(
                        "URL reachable but /public/api missing: the URL may point to a reverse proxy or another service.",
                        "URL joignable mais /public/api absent : l'URL pointe peut-être sur un reverse proxy ou un autre service.",
                    )
                } else {
                    tr("Check the URL, the VPN, and the instance's TLS certificate.", "Vérifiez l'URL, le VPN, et le certificat TLS de l'instance.")
                }
                .into(),
                latency_ms,
                ..Default::default()
            },
            Ok(p) if p.is_empty() => TestResult {
                ok: true,
                message: tr("Authentication succeeded, but no project is visible.", "Authentification réussie, mais aucun projet visible.").into(),
                hint: tr("The key works; it lacks read rights on the projects.", "La clé fonctionne ; il lui manque des droits de lecture sur les projets.").into(),
                latency_ms,
                projects: 0,
            },
            Ok(p) => TestResult { ok: true, message: tr(format!("Connected — {} project(s) visible.", p.len()), format!("Connecté — {} projet(s) visible(s).", p.len())), latency_ms, projects: p.len(), ..Default::default() },
        }
    }

    /// Checks the form's values — not the saved ones — by asking Snowflake
    /// who it is talking to: a read of three session functions, nothing else.
    pub(crate) async fn test_snowflake(&self, u: SnowflakeUpdate) -> Answer<SnowflakeTest> {
        let mut token = u.token.as_deref().map(str::trim).unwrap_or("").to_string();
        if token.is_empty() {
            match self.config().snowflake.resolve_token(self.secrets()) {
                Ok((t, _)) => token = t,
                Err(e) => return Err(refused(StatusCode::BAD_REQUEST, format!("{e:#}"))),
            }
        }
        let cfg = snowflake::Config {
            account: u.account,
            warehouse: u.warehouse,
            role: u.role,
            database: u.database,
            schema: u.schema,
            ..Default::default()
        };
        let client = snowflake::Client::new(cfg, &token).map_err(|e| refused(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
        let asked = tokio::time::timeout(
            Duration::from_secs(30),
            client.query("SELECT CURRENT_USER(), CURRENT_ROLE(), CURRENT_WAREHOUSE()", 1, None),
        )
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("context deadline exceeded")));
        let r = asked.map_err(|e| refused(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
        match r.rows.first().filter(|row| row.len() >= 3) {
            Some(row) if r.rows.len() == 1 => Ok(SnowflakeTest { user: row[0].clone(), role: row[1].clone(), warehouse: row[2].clone() }),
            _ => Err(refused(StatusCode::BAD_GATEWAY, tr("Snowflake answered without saying whom it saw", "Snowflake a répondu sans dire qui il voyait"))),
        }
    }
}
