//! The multi-instance configuration.
//!
//! The four DSS instances (dev, int, rec, prod) are described in one file, but
//! only dev is writable in practice, so every mutating operation checks the
//! instance's role before proceeding. That check lives here rather than in each
//! caller: an accidental write against prod should be impossible to make, not
//! merely discouraged.
//!
//! The file format is the Go client's, field for field, so that both clients
//! can share one configuration directory.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

/// What an instance may be used for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Role(pub String);

impl Role {
    /// A design node: projects can be read and written.
    pub fn design() -> Role {
        Role(ROLE_DESIGN.into())
    }
    /// An automation node: bundles land here, and the client treats project
    /// objects as read-only.
    pub fn automation() -> Role {
        Role(ROLE_AUTOMATION.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub const ROLE_DESIGN: &str = "design";
pub const ROLE_AUTOMATION: &str = "automation";

fn is_false(b: &bool) -> bool {
    !*b
}

/// One DSS deployment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    /// The short handle used on the command line and in the UI.
    #[serde(default)]
    pub name: String,
    /// The base URL of the instance, without the /public/api suffix.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub role: Role,
    /// Optional in the file. Leaving it out and supplying the key through the
    /// environment instead keeps it off disk; see `api_key_env_var`.
    #[serde(rename = "apiKey", default, skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    /// Disables TLS verification. Some internal deployments sit behind a
    /// certificate the workstation does not trust; this makes that an explicit,
    /// visible opt-in rather than something worked around silently.
    #[serde(rename = "insecureSkipVerify", default, skip_serializing_if = "is_false")]
    pub insecure_skip_verify: bool,
    /// Instance-wide DSS variables whose value the person declared because the
    /// key cannot read them (that is an admin endpoint). Used only for what the
    /// client runs itself, never written back to DSS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<BTreeMap<String, String>>,
}

/// The subset of the secret store this module needs, so that keys can be
/// resolved without a store at all.
pub trait Secrets {
    fn get(&self, name: &str) -> Option<String>;
}

fn from_env(var: &str) -> Option<String> {
    std::env::var(var).ok().filter(|v| !v.is_empty())
}

impl Instance {
    /// The environment variable consulted for the key, e.g. LEGATO_DEV_API_KEY.
    pub fn api_key_env_var(&self) -> String {
        format!("LEGATO_{}_API_KEY", self.name.replace('-', "_").to_uppercase())
    }

    /// The store key holding this instance's API key.
    pub fn secret_name(&self) -> String {
        format!("instance:{}:apiKey", self.name)
    }

    /// The API key and where it came from.
    ///
    /// Precedence is environment, then secret store, then the file. The
    /// environment wins because it is the most explicit and most transient:
    /// someone exporting a key for one run expects it to take effect, and a
    /// stale value saved months earlier should not silently override it.
    pub fn resolve_api_key(&self, store: Option<&dyn Secrets>) -> Result<(String, String)> {
        let env = self.api_key_env_var();
        if let Some(v) = from_env(&env) {
            return Ok((v, format!("${env}")));
        }
        if let Some(v) = store.and_then(|s| s.get(&self.secret_name())) {
            return Ok((v, crate::i18n::tr("local keychain", "trousseau local").into()));
        }
        if !self.api_key.is_empty() {
            return Ok((self.api_key.clone(), crate::i18n::tr("configuration file", "fichier de configuration").into()));
        }
        bail!(
            "{}",
            crate::i18n::tr(
                format!("instance {:?} has no API key: fill it in the settings or export {env}", self.name),
                format!("l'instance {:?} n'a pas de clé d'API : renseignez-la dans les réglages ou exportez {env}", self.name)
            )
        )
    }

    /// Whether project objects may be modified on this instance.
    pub fn writable(&self) -> bool {
        self.role.0 == ROLE_DESIGN
    }
}

/// The settings for the mirror repositories.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitLab {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
}

pub const GITLAB_SECRET_NAME: &str = "gitlab:token";

impl GitLab {
    pub fn resolve_token(&self, store: Option<&dyn Secrets>) -> Result<(String, String)> {
        if let Some(v) = from_env("LEGATO_GITLAB_TOKEN") {
            return Ok((v, "$LEGATO_GITLAB_TOKEN".into()));
        }
        if let Some(v) = store.and_then(|s| s.get(GITLAB_SECRET_NAME)) {
            return Ok((v, crate::i18n::tr("local keychain", "trousseau local").into()));
        }
        if !self.token.is_empty() {
            return Ok((self.token.clone(), crate::i18n::tr("configuration file", "fichier de configuration").into()));
        }
        bail!("{}", crate::i18n::tr("no GitLab token: fill it in the settings or export LEGATO_GITLAB_TOKEN", "aucun jeton GitLab : renseignez-le dans les réglages ou exportez LEGATO_GITLAB_TOKEN"))
    }
}

/// The comparison's preferences.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Compare {
    /// Leaves out the user a scenario runs as, which an automation node sets to
    /// a service account on every scenario it holds.
    #[serde(rename = "ignoreRunAs", default, skip_serializing_if = "is_false")]
    pub ignore_run_as: bool,
}

impl Compare {
    fn is_empty(&self) -> bool {
        !self.ignore_run_as
    }
}

/// How to reach a Snowflake account directly, and which DSS connections it
/// answers for. The token is a programmatic access token; as with API keys it
/// lives in the trousseau, or in LEGATO_SNOWFLAKE_TOKEN.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snowflake {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub warehouse: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub database: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub schema: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
}

pub const SNOWFLAKE_SECRET_NAME: &str = "snowflake:token";

impl Snowflake {
    /// The direct connection is configured to answer for something.
    pub fn enabled(&self) -> bool {
        !self.account.trim().is_empty() && !self.connections.is_empty()
    }

    pub fn resolve_token(&self, store: Option<&dyn Secrets>) -> Result<(String, String)> {
        if let Some(v) = from_env("LEGATO_SNOWFLAKE_TOKEN") {
            return Ok((v, "$LEGATO_SNOWFLAKE_TOKEN".into()));
        }
        if let Some(v) = store.and_then(|s| s.get(SNOWFLAKE_SECRET_NAME)) {
            return Ok((v, crate::i18n::tr("local keychain", "trousseau local").into()));
        }
        if !self.token.is_empty() {
            return Ok((self.token.clone(), crate::i18n::tr("configuration file", "fichier de configuration").into()));
        }
        bail!("{}", crate::i18n::tr("no Snowflake token: fill it in the settings or export LEGATO_SNOWFLAKE_TOKEN", "aucun jeton Snowflake : renseignez-le dans les réglages ou exportez LEGATO_SNOWFLAKE_TOKEN"))
    }

    fn is_empty(&self) -> bool {
        *self == Snowflake::default()
    }
}

/// The values `sql_keywords` and `sql_names` may take, empty included.
pub const SQL_KEYWORD_CASES: [&str; 3] = ["", "upper", "lower"];
/// The values `theme` may take, empty included.
pub const THEMES: [&str; 4] = ["", "light", "dark", "system"];

/// The whole configuration file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub instances: Vec<Instance>,
    #[serde(default)]
    pub gitlab: GitLab,
    /// The instance used when none is named; defaults to the first design one.
    #[serde(rename = "defaultInstance", default, skip_serializing_if = "String::is_empty")]
    pub default_instance: String,
    /// Where per-project git working copies are kept.
    #[serde(rename = "mirrorRoot", default, skip_serializing_if = "String::is_empty")]
    pub mirror_root: String,
    /// Maps a DSS project key to the sandbox project this user works in for it.
    /// Needed because sandboxes are created by an administrator, so their keys
    /// cannot be derived.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sandboxes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Compare::is_empty")]
    pub compare: Compare,
    /// The theme the window opens in: "light", "dark", "system", or empty for
    /// whichever was last chosen with the toggle.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub theme: String,
    /// The interface language: "fr", or empty for English.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// How « Format » writes SQL's words: "upper", "lower", or empty.
    #[serde(rename = "sqlKeywords", default, skip_serializing_if = "String::is_empty")]
    pub sql_keywords: String,
    /// The case column names are shown in throughout the app, and the case the
    /// completion writes them in. The JSON key predates the wider reach and is
    /// kept so that a saved choice survives.
    #[serde(rename = "sqlNames", default, skip_serializing_if = "String::is_empty")]
    pub sql_names: String,
    /// The linter's rules and the formatter's steps switched off, by id. What is
    /// off is stored rather than what is on, so that a rule added later is on
    /// until the person says otherwise.
    #[serde(rename = "sqlLintOff", default, skip_serializing_if = "Vec::is_empty")]
    pub sql_lint_off: Vec<String>,
    #[serde(rename = "sqlFormatOff", default, skip_serializing_if = "Vec::is_empty")]
    pub sql_format_off: Vec<String>,
    #[serde(default, skip_serializing_if = "Snowflake::is_empty")]
    pub snowflake: Snowflake,
}

impl Config {
    /// Looks up an instance by name, the default one when the name is empty.
    pub fn instance(&self, name: &str) -> Result<Instance> {
        let name = if name.is_empty() { self.default_instance.as_str() } else { name };
        if name.is_empty() {
            return self
                .instances
                .iter()
                .find(|i| i.role.0 == ROLE_DESIGN)
                .cloned()
                .ok_or_else(|| anyhow!("no instance named and no design instance configured"));
        }
        self.instances.iter().find(|i| i.name == name).cloned().ok_or_else(|| {
            let names: Vec<&str> = self.instances.iter().map(|i| i.name.as_str()).collect();
            anyhow!("unknown instance {:?} (configured: {})", name, names.join(", "))
        })
    }

    /// Reports every problem rather than only the first, because a first-run
    /// config usually has more than one thing wrong with it.
    pub fn validate(&self) -> Result<()> {
        let mut problems = Vec::new();
        if self.instances.is_empty() {
            problems.push("no instances configured".to_string());
        }
        let mut seen = std::collections::HashSet::new();
        for i in &self.instances {
            if i.name.is_empty() {
                problems.push("an instance has no name".into());
            } else if seen.contains(&i.name) {
                problems.push(format!("duplicate instance name {:?}", i.name));
            }
            seen.insert(i.name.clone());
            if i.url.is_empty() {
                problems.push(format!("instance {:?} has no url", i.name));
            } else if !i.url.starts_with("http://") && !i.url.starts_with("https://") {
                problems.push(format!("instance {:?} url must start with http:// or https://", i.name));
            }
            if i.role.0 != ROLE_DESIGN && i.role.0 != ROLE_AUTOMATION {
                problems.push(format!(
                    "instance {:?} has role {:?}, want {:?} or {:?}",
                    i.name, i.role.0, ROLE_DESIGN, ROLE_AUTOMATION
                ));
            }
        }
        if !self.default_instance.is_empty() && !seen.contains(&self.default_instance) {
            problems.push(format!("defaultInstance {:?} is not a configured instance", self.default_instance));
        }
        if !problems.is_empty() {
            bail!("invalid configuration:\n  - {}", problems.join("\n  - "));
        }
        Ok(())
    }
}

/// The configuration directory, honouring LEGATO_CONFIG_DIR so that tests and
/// side-by-side setups do not touch the real one.
pub fn dir() -> PathBuf {
    if let Some(d) = from_env("LEGATO_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    if cfg!(windows) {
        if let Some(appdata) = from_env("APPDATA") {
            return named(PathBuf::from(appdata));
        }
    }
    if let Some(xdg) = from_env("XDG_CONFIG_HOME") {
        return named(PathBuf::from(xdg));
    }
    match home_dir() {
        Some(home) => named(home.join(".config")),
        None => PathBuf::from("."),
    }
}

/// The app's directory in `base`. The app was called dku until December
/// 2026: its directory is moved over once, keys and settings with it, and
/// kept where it is if the move fails rather than starting empty.
fn named(base: PathBuf) -> PathBuf {
    let (new, old) = (base.join("legato"), base.join("dku"));
    if !new.exists() && old.is_dir() && std::fs::rename(&old, &new).is_err() {
        return old;
    }
    new
}

pub fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    from_env(var).map(PathBuf::from)
}

/// The configuration file's location.
pub fn path() -> PathBuf {
    dir().join("config.json")
}

pub fn default_mirror_root() -> PathBuf {
    dir().join("mirrors")
}

/// Reads and validates the configuration, filling in derived defaults.
pub fn load() -> Result<Config> {
    let path = path();
    let raw = match std::fs::read(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Both remedies are named because they suit different users: the
            // settings window also stores the API key, while `legato init` writes a
            // file that can be edited or version-controlled.
            bail!(
                "{}",
                crate::i18n::tr(
                    format!("no configuration in {} — run `legato settings` to create it in the window, or `legato init` for a file to edit", path.display()),
                    format!("aucune configuration dans {} — lancez `legato settings` pour la créer dans la fenêtre, ou `legato init` pour un fichier à éditer", path.display())
                )
            )
        }
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let mut c: Config = serde_json::from_slice(&raw).with_context(|| format!("parsing {}", path.display()))?;
    // Before validating, so that what is wrong is said in the chosen language.
    crate::i18n::set(&c.language);
    c.validate()?;
    if c.mirror_root.is_empty() {
        c.mirror_root = default_mirror_root().to_string_lossy().into_owned();
    }
    Ok(c)
}

/// Writes `raw` to `path` with owner-only permissions, through a temporary file
/// and a rename, so an interrupted save cannot leave a truncated file behind.
pub fn write_private(path: &std::path::Path, raw: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        f.write_all(raw).with_context(|| format!("writing {}", tmp.display()))?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("replacing {}", path.display()));
    }
    Ok(())
}

fn create_private_dir(dir: &std::path::Path) -> Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir).with_context(|| format!("creating {}", dir.display()))
}

/// Writes the configuration with owner-only permissions, since it may hold API
/// keys and a GitLab token.
pub fn save(c: &Config) -> Result<()> {
    c.validate()?;
    let mut raw = serde_json::to_vec_pretty(c)?;
    raw.push(b'\n');
    write_private(&path(), &raw)
}

/// The configuration written by `legato init`, kept in one place so the
/// documentation and the generated file cannot drift apart.
pub fn example() -> Config {
    let inst = |name: &str, url: &str, role: Role| Instance {
        name: name.into(),
        url: url.into(),
        role,
        ..Default::default()
    };
    Config {
        default_instance: "dev".into(),
        instances: vec![
            inst("dev", "https://dss-dev.example.com", Role::design()),
            inst("int", "https://dss-int.example.com", Role::automation()),
            inst("rec", "https://dss-rec.example.com", Role::automation()),
            inst("prod", "https://dss-prod.example.com", Role::automation()),
        ],
        gitlab: GitLab { url: "https://gitlab.example.com".into(), group: "data".into(), token: String::new() },
        ..Default::default()
    }
}

/// Reads the text the settings panel edits: one `name = value` per line, blank
/// lines and `#` comments ignored. A line that is neither is refused with its
/// number rather than skipped — a variable silently dropped is a query run
/// against the wrong database.
pub fn parse_declared(text: &str) -> Result<Option<BTreeMap<String, String>>> {
    let mut out = BTreeMap::new();
    for (i, line) in text.split('\n').enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            bail!("{}", crate::i18n::tr(format!("line {}: « name = value » expected", i + 1), format!("ligne {} : « nom = valeur » attendu", i + 1)));
        };
        let name = name.trim();
        if name.is_empty() || name.contains([' ', '\t', '$', '{', '}']) {
            bail!("{}", crate::i18n::tr(format!("line {}: « name = value » expected", i + 1), format!("ligne {} : « nom = valeur » attendu", i + 1)));
        }
        out.insert(name.to_string(), value.trim().to_string());
    }
    Ok(if out.is_empty() { None } else { Some(out) })
}

/// `parse_declared`'s inverse, sorted so two reads agree.
pub fn declared_text(vars: &BTreeMap<String, String>) -> String {
    vars.iter().map(|(k, v)| format!("{k} = {v}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_round_trips_and_refuses_a_bad_line() {
        let vars = parse_declared("# c\nb = 2\n\na=1\n").unwrap().unwrap();
        assert_eq!(declared_text(&vars), "a = 1\nb = 2\n");
        let err = parse_declared("a = 1\nnot a pair\n").unwrap_err().to_string();
        assert!(err.contains("ligne 2"), "{err}");
        assert!(parse_declared("${x} = 1").is_err());
        assert_eq!(parse_declared("  \n# only\n").unwrap(), None);
    }

    #[test]
    fn validate_reports_every_problem() {
        let c = Config {
            instances: vec![
                Instance { name: "a".into(), url: "ftp://x".into(), role: Role("x".into()), ..Default::default() },
                Instance { name: "a".into(), url: String::new(), role: Role::design(), ..Default::default() },
            ],
            default_instance: "zz".into(),
            ..Default::default()
        };
        let err = c.validate().unwrap_err().to_string();
        for want in ["duplicate", "no url", "must start", "has role", "defaultInstance"] {
            assert!(err.contains(want), "missing {want} in {err}");
        }
    }

    #[test]
    fn the_file_format_is_the_go_clients() {
        let raw = r#"{"instances":[{"name":"dev","url":"https://x","role":"design","insecureSkipVerify":true}],
            "gitlab":{"url":"","group":""},"sqlLintOff":["r1"],"compare":{"ignoreRunAs":true}}"#;
        let c: Config = serde_json::from_str(raw).unwrap();
        assert!(c.instances[0].insecure_skip_verify);
        assert!(c.compare.ignore_run_as);
        let back = serde_json::to_string(&c).unwrap();
        assert!(!back.contains("snowflake"), "an empty snowflake section is left out: {back}");
        assert!(back.contains("\"sqlLintOff\":[\"r1\"]"));
    }

    #[test]
    fn the_key_variable_is_named_after_the_instance() {
        let i = Instance { name: "pre-prod".into(), ..Default::default() };
        assert_eq!(i.api_key_env_var(), "LEGATO_PRE_PROD_API_KEY");
    }
}
