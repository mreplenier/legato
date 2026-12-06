//! Legato: seamless data flows, backed by Git, in a native window. It
//! talks to DSS instances through their public API.
//!
//! By default it opens its native window, which calls DSS in process. `legato
//! flow` runs instead a loopback HTTP server that talks to the DSS public API
//! and serves an embedded frontend, opens it in the default browser, and
//! stops by itself once no page holds it.

// A GUI-subsystem executable on Windows, so that a double-click opens the
// window and no console beside it; started from a terminal, `main` writes
// to that terminal's console.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};
use legato::config::{self, Config, Instance, Secrets};
use legato::dss::projects::DuplicateOptions;
use legato::dss::{self, Client};
use legato::secret::Store;
use legato::i18n::tr;
use legato::{journal, ui};

fn main() {
    #[cfg(windows)]
    // SAFETY: no pointer is passed; without a parent console it fails, and
    // there is nothing to write to anyway.
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    // Errors are reported here rather than by each subcommand so that exit
    // codes and message formatting stay consistent.
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Read once for the language alone, so that the usage and the errors of a
    // command are in the one chosen; a missing or broken file leaves English.
    let _ = config::load();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    // The window wants the main thread, so it is not run inside block_on: the
    // runtime is only entered, for the window's tasks to be spawned on it.
    // A double-click passes no arguments, and the window is what the person
    // clicking wanted; the usage text is for someone who typed a command,
    // and `legato help` still reaches it. `legato settings` opens it on them.
    let native = match args.first().map(String::as_str) {
        None => Some(vec![]),
        Some("native") => Some(args[1..].to_vec()),
        Some("settings") => Some(std::iter::once("-settings".to_string()).chain(args[1..].iter().cloned()).collect()),
        _ => None,
    };
    let done = if let Some(native) = native {
        let _rt = rt.enter();
        cmd_native(&native)
    } else {
        rt.block_on(run(args))
    };
    if let Err(e) = done {
        eprintln!("legato: {e:#}");
        // 2 for a command line that does not parse, as Go's flag package.
        std::process::exit(if e.is::<BadFlag>() { 2 } else { 1 });
    }
}

/// A flag that is unknown or does not parse.
#[derive(Debug)]
struct BadFlag(String);

impl std::fmt::Display for BadFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadFlag {}

async fn run(args: Vec<String>) -> Result<()> {
    let Some((cmd, rest)) = args.split_first() else {
        return cmd_flow(&[]).await;
    };
    match cmd.as_str() {
        "flow" | "ui" => cmd_flow(rest).await,
        "serve" => cmd_serve(rest).await,
        "init" => cmd_init(rest),
        "instances" => cmd_instances(rest),
        "projects" => cmd_projects(rest).await,
        "check" => cmd_check(rest).await,
        "help" | "-h" | "--help" => {
            usage();
            Ok(())
        }
        other => {
            usage();
            bail!("unknown command {other:?}")
        }
    }
}

fn usage() {
    eprint!(
        "{}",
        tr(
            "Legato — seamless data flows, backed by Git

Usage:
  legato                Opens the native window (as a double-click does)
  legato native [project[/object]]  Opens the native window on a project
  legato flow [project[/object]]  Opens the flow in the browser
  legato settings       Opens the settings (instances, API keys, GitLab)
  legato serve          Starts the local server only
  legato init           Creates a configuration file
  legato instances      Lists the configured instances and their keys' state
  legato projects       Lists the reachable projects
  legato check          Checks API access and duplication rights

Common options:
  -instance <name>      Instance to use (default: defaultInstance)
  -port <n>             Local port (default: 0, picked by the OS)

API keys are entered in the settings; they are kept outside config.json,
encrypted by DPAPI on Windows. Environment variables still win over
everything else:

  LEGATO_<INSTANCE>_API_KEY   API key, to keep it off the disk
  LEGATO_GITLAB_TOKEN         GitLab token
  LEGATO_CONFIG_DIR           Other configuration directory
",
            "Legato — des flux de données fluides, adossés à Git

Usage:
  legato                Ouvre la fenêtre native (comme un double-clic)
  legato native [projet[/objet]]  Ouvre la fenêtre native sur un projet
  legato flow [projet[/objet]]  Ouvre le flow dans le navigateur
  legato settings       Ouvre les réglages (instances, clés d'API, GitLab)
  legato serve          Démarre seulement le serveur local
  legato init           Crée un fichier de configuration
  legato instances      Liste les instances configurées et l'état des clés
  legato projects       Liste les projets accessibles
  legato check          Vérifie l'accès API et les droits de duplication

Options communes:
  -instance <nom>       Instance à utiliser (défaut: defaultInstance)
  -port <n>             Port local (défaut: 0, choisi par l'OS)

Les clés d'API se saisissent dans les réglages ; elles sont conservées hors de
config.json, chiffrées par DPAPI sous Windows. Les variables d'environnement
restent prioritaires sur tout le reste :

  LEGATO_<INSTANCE>_API_KEY   Clé d'API, pour la garder hors du disque
  LEGATO_GITLAB_TOKEN         Jeton GitLab
  LEGATO_CONFIG_DIR           Répertoire de configuration alternatif
"
        )
    );
}

/// Flags as Go's flag package reads them: `-name value`, `-name=value`, one
/// or two dashes, booleans bare; the first argument that is not a flag ends
/// them, and the rest are positional.
struct Flags {
    values: HashMap<String, String>,
    args: Vec<String>,
}

impl Flags {
    fn parse(cmd: &str, args: &[String], strings: &[&str], bools: &[&str]) -> Result<Flags> {
        let mut values = HashMap::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if a == "--" {
                i += 1;
                break;
            }
            let Some(name) = a.strip_prefix("--").or_else(|| a.strip_prefix('-')).filter(|n| !n.is_empty()) else { break };
            let (name, inline) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (name, None),
            };
            if bools.contains(&name) {
                values.insert(name.to_string(), inline.unwrap_or_else(|| "true".into()));
            } else if strings.contains(&name) {
                let v = match inline {
                    Some(v) => v,
                    None => {
                        i += 1;
                        args.get(i).cloned().ok_or_else(|| BadFlag(format!("{cmd}: flag needs an argument: -{name}")))?
                    }
                };
                values.insert(name.to_string(), v);
            } else {
                return Err(BadFlag(format!("{cmd}: flag provided but not defined: -{name}")).into());
            }
            i += 1;
        }
        Ok(Flags { values, args: args[i..].to_vec() })
    }

    fn str(&self, name: &str) -> &str {
        self.values.get(name).map(String::as_str).unwrap_or("")
    }

    fn bool(&self, name: &str) -> bool {
        matches!(self.str(name), "true" | "1" | "t" | "T" | "TRUE" | "True")
    }

    fn port(&self) -> Result<u16> {
        match self.str("port") {
            "" => Ok(0),
            p => p.parse().map_err(|_| BadFlag(format!("invalid value {p:?} for flag -port")).into()),
        }
    }
}

/// The secret store. A failure here is reported but not fatal: the environment
/// variables still work, and refusing to start would leave the user with no way
/// to reach the settings screen that could fix the problem.
fn open_store() -> Option<Store> {
    match Store::open(&config::dir()) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("legato: {}", tr(format!("keychain unreadable ({e:#}) — the keys will have to come from the environment"), format!("trousseau illisible ({e:#}) — les clés devront venir de l'environnement")));
            None
        }
    }
}

/// A DSS client with the full key resolution: environment, then the
/// trousseau, then the config file.
fn new_client(inst: Instance, store: Option<&Store>) -> Result<Client> {
    let (key, _) = inst.resolve_api_key(store.map(|s| s as &dyn Secrets))?;
    Client::with_key(inst, &key, dss::Options::default())
}

/// The configuration, or the example one when none exists, so that a first run
/// opens on the settings panel instead of printing an error the user has to
/// fix by hand before the tool will start at all.
fn load_config_for_ui() -> (Config, bool) {
    match config::load() {
        Ok(cfg) => (cfg, false),
        Err(e) => {
            if config::path().exists() {
                // The file exists but is invalid. Reporting it and continuing
                // with the example is better than either failing outright or
                // silently discarding what the user wrote — the next save
                // replaces the broken file.
                eprintln!("legato: {e:#}");
            }
            let mut fallback = config::example();
            fallback.mirror_root = config::default_mirror_root().to_string_lossy().into_owned();
            (fallback, true)
        }
    }
}

/// Which screen the frontend opens on. The fragment never reaches the server,
/// so it costs nothing on the API side.
///
/// Settings win over a named project: with no usable configuration there is
/// nothing to open the project with, and landing on a failed flow would hide
/// the form that fixes it.
fn start_fragment(target: &str, settings: bool, project: &str, object: &str) -> String {
    if settings {
        return format!("{target}#settings");
    }
    if project.is_empty() {
        return target.to_string();
    }
    // Path escaping rather than query escaping: a space must arrive as %20,
    // which is what decodeURIComponent on the other side expects.
    let mut out = format!("{target}#project={}", dss::escape(project));
    if !object.is_empty() {
        out.push_str(&format!("&object={}", dss::escape(object)));
    }
    out
}

fn journal_path() -> PathBuf {
    config::dir().join("legato.log")
}

/// The local server, with the interface state kept between sessions.
fn new_server(cfg: Config) -> Result<ui::Server> {
    let srv = ui::Server::new(cfg, open_store())?;
    if let Some(dir) = cache_dir() {
        srv.keep_histories_in(dir.join("legato").join("history"));
    }
    srv.keep_prefs_in(config::dir().join("ui.json"));
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        srv.export_to(PathBuf::from(home).join("Documents").join("Legato"));
    }
    srv.open_with(ui::open_in_browser);
    Ok(srv)
}

/// The user's cache directory, as Go's os.UserCacheDir finds it.
fn cache_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        var("LocalAppData")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache")))
    }
}

async fn interrupted() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! {
            _ = ctrl_c => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = ctrl_c.await;
    }
}

async fn cmd_serve(args: &[String]) -> Result<()> {
    let flags = Flags::parse("serve", args, &["port"], &[])?;
    journal::divert(&journal_path());
    let (cfg, first_run) = load_config_for_ui();
    let srv = new_server(cfg)?;
    let ln = ui::listen(flags.port()?).await?;
    let url = start_fragment(&format!("http://{}/", ln.local_addr()?), first_run, "", "");
    if first_run {
        println!("{}", tr("No usable configuration: the page will open on the settings.", "Aucune configuration utilisable : la page s'ouvrira sur les réglages."));
    }
    println!("{} {url}", tr("Local server:", "Serveur local :"));
    println!("{}", tr("Ctrl+C to stop.", "Ctrl+C pour arrêter."));
    srv.serve(ln, interrupted()).await
}

/// A browser tab, unlike a window, does not end the process when it closes,
/// and Legato started from its icon has no terminal to Ctrl+C: the server stops
/// by itself once no page holds it. The first wait covers a browser starting
/// cold; the grace after the last page leaves covers a reload.
const FIRST_PAGE_WAIT: Duration = Duration::from_secs(120);
const LAST_PAGE_GRACE: Duration = Duration::from_secs(15);

async fn cmd_flow(args: &[String]) -> Result<()> {
    let flags = Flags::parse("flow", args, &["port", "instance"], &["browser", "chromium", "window", "settings"])?;
    // A project named on the command line opens straight onto its flow, which
    // is what a desktop shortcut per project needs. PROJET/objet lands on one
    // of its objects: what "Copy the Legato link" puts in the clipboard.
    let target = flags.args.first().map(|s| s.trim()).unwrap_or("");
    let (project, object) = target.split_once('/').unwrap_or((target, ""));

    journal::divert(&journal_path());
    let (mut cfg, first_run) = load_config_for_ui();
    let instance = flags.str("instance");
    if !instance.is_empty() {
        cfg.instance(instance)?;
        cfg.default_instance = instance.to_string();
    }
    let srv = new_server(cfg)?;
    let ln = ui::listen(flags.port()?).await?;
    // With no usable configuration, land on the settings panel rather than on
    // an empty flow view with no way to explain itself.
    let url = start_fragment(&format!("http://{}/", ln.local_addr()?), first_run || flags.bool("settings"), project, object);

    let left = srv.abandoned(FIRST_PAGE_WAIT, LAST_PAGE_GRACE);
    let opened = ui::open_in_browser(&url);
    if let Err(e) = &opened {
        eprintln!("legato: {}", tr(format!("cannot open the browser ({e:#})"), format!("impossible d'ouvrir le navigateur ({e:#})")));
        println!("Ouvrez manuellement : {url}");
    }
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn({
        let srv = srv.clone();
        async move { srv.serve(ln, async move { let _ = stop_rx.await; }).await }
    });
    tokio::select! {
        _ = interrupted() => {}
        // Pasting an address by hand can take longer than the wait for a first
        // page, and this was started from a terminal that has Ctrl+C.
        _ = left.wait(), if opened.is_ok() => {
            journal!("legato: no page open any more, stopping the local server");
        }
    }
    let _ = stop_tx.send(());
    serving.await?
}

/// The native window, opened on a project's flow or on the projects. It
/// grows screen by screen until it replaces the page.
fn cmd_native(args: &[String]) -> Result<()> {
    let flags = Flags::parse("native", args, &["instance"], &["settings"])?;
    journal::divert(&journal_path());
    let (mut cfg, first_run) = load_config_for_ui();
    let instance = flags.str("instance");
    if !instance.is_empty() {
        cfg.instance(instance)?;
        cfg.default_instance = instance.to_string();
    }
    let srv = new_server(cfg)?;
    srv.warm();
    // PROJET/objet lands on one of its objects, as `legato flow` does.
    let target = flags.args.first().map(|s| s.trim()).unwrap_or("");
    let (project, object) = target.split_once('/').unwrap_or((target, ""));
    // With no usable configuration, the settings first, as `legato flow`.
    let settings = first_run || flags.bool("settings");
    legato::app::run(srv, legato::app::Start { instance: instance.to_string(), project: project.into(), object: object.into(), settings })
}

fn cmd_init(args: &[String]) -> Result<()> {
    let flags = Flags::parse("init", args, &[], &["force"])?;
    let path = config::path();
    if path.exists() && !flags.bool("force") {
        bail!("{}", tr(format!("{} already exists (use -force to overwrite it)", path.display()), format!("{} existe déjà (utilisez -force pour l'écraser)", path.display())));
    }
    config::save(&config::example())?;
    println!("{} {}\n", tr("Configuration created:", "Configuration créée :"), path.display());
    println!("{}", tr("Edit it to fill in your instances' URLs, then export your keys:", "Éditez-la pour renseigner les URL de vos instances, puis exportez vos clés :"));
    println!("  export LEGATO_DEV_API_KEY=…");
    println!();
    println!(
        "{}",
        tr(
            "Use a personal key rather than a project key: it shows under\nyour name in the Git log and inherits exactly your permissions.",
            "Utilisez une clé personnelle plutôt qu'une clé projet : elle apparaît sous\nvotre nom dans le log Git et hérite exactement de vos permissions."
        )
    );
    Ok(())
}

/// Columns padded as text/tabwriter pads them: two spaces after the widest
/// cell of each column.
fn table(rows: &[Vec<String>]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..cols).map(|c| rows.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0)).collect();
    let mut out = String::new();
    for r in rows {
        for (c, cell) in r.iter().enumerate() {
            out.push_str(cell);
            if c + 1 < r.len() {
                out.push_str(&" ".repeat(widths[c] - cell.chars().count() + 2));
            }
        }
        out.push('\n');
    }
    out
}

fn cmd_instances(args: &[String]) -> Result<()> {
    Flags::parse("instances", args, &[], &[])?;
    let cfg = config::load()?;
    let store = open_store();
    let mut rows = vec![tr(["NAME", "ROLE", "WRITE", "KEY", "URL"], ["NOM", "RÔLE", "ÉCRITURE", "CLÉ", "URL"]).map(String::from).to_vec()];
    for inst in &cfg.instances {
        let key = inst.resolve_api_key(store.as_ref().map(|s| s as &dyn Secrets)).map(|(_, source)| source).unwrap_or_else(|_| tr("missing", "absente").into());
        let mut name = inst.name.clone();
        if name == cfg.default_instance {
            name.push_str(" *");
        }
        let writable = if inst.writable() { tr("yes", "oui") } else { tr("no", "non") };
        rows.push(vec![name, inst.role.as_str().into(), writable.into(), key, inst.url.clone()]);
    }
    print!("{}", table(&rows));
    Ok(())
}

async fn cmd_projects(args: &[String]) -> Result<()> {
    let flags = Flags::parse("projects", args, &["instance"], &[])?;
    let cfg = config::load()?;
    let inst = cfg.instance(flags.str("instance"))?;
    let client = new_client(inst.clone(), open_store().as_ref())?;
    let projects = tokio::select! {
        p = client.list_projects() => p?,
        _ = interrupted() => return Ok(()),
    };
    let mut rows = vec![tr(["KEY", "NAME", "OWNER"], ["CLÉ", "NOM", "PROPRIÉTAIRE"]).map(String::from).to_vec()];
    rows.extend(projects.iter().map(|p| vec![p.key.clone(), p.name.clone(), p.owner_login.clone()]));
    print!("{}", table(&rows));
    println!("\n{}", tr(format!("{} project(s) on {}", projects.len(), inst.name), format!("{} projet(s) sur {}", projects.len(), inst.name)));
    Ok(())
}

/// Answers the two questions that decide which branching model is available,
/// so the answer comes from the instance rather than from guesswork.
async fn cmd_check(args: &[String]) -> Result<()> {
    let flags = Flags::parse("check", args, &["instance", "project"], &[])?;
    let cfg = config::load()?;
    let inst = cfg.instance(flags.str("instance"))?;
    let client = new_client(inst.clone(), open_store().as_ref())?;
    println!("Instance {} ({})", inst.name, inst.url);

    let projects = match client.list_projects().await {
        Ok(p) => p,
        Err(e) => {
            println!("  ✗ {} {e:#}", tr("API access:", "accès API :"));
            return Err(e);
        }
    };
    println!("  ✓ {}", tr(format!("API access: {} readable project(s)", projects.len()), format!("accès API : {} projet(s) lisibles", projects.len())));

    let mut target = flags.str("project").to_string();
    if target.is_empty()
        && let Some(p) = projects.first()
    {
        target = p.key.clone();
    }
    if target.is_empty() {
        return Ok(());
    }
    match client.flow_graph(&target).await {
        Ok(_) => println!("  ✓ {}", tr(format!("reading the flow of {target}"), format!("lecture du flow de {target}"))),
        Err(e) => println!("  ✗ {}", tr(format!("reading the flow of {target}: {e:#}"), format!("lecture du flow de {target} : {e:#}"))),
    }

    // The duplication right is gated on project ADMIN, which is a different
    // permission from the global right to create projects. Probing it with a
    // deliberately invalid target tells which error comes back without
    // creating anything: a 403 means the permission is missing, while a 400
    // means the call was authorised and only the payload was rejected.
    match client.duplicate(&target, &DuplicateOptions::default()).await {
        // Should not happen with an empty target key, but if DSS accepts it
        // the permission is plainly there.
        Ok(_) => println!("  ✓ {}", tr(format!("duplication of {target} allowed"), format!("duplication de {target} autorisée"))),
        Err(e) if dss::is_forbidden(&e) => {
            println!("  ✗ {}", tr(format!("duplication of {target} refused: ADMIN on the project is missing"), format!("duplication de {target} refusée : il manque ADMIN sur le projet")));
            println!("    → {}", tr("without this right, a permanent sandbox project per developer is needed", "sans ce droit, il faut un projet sandbox permanent par développeur"));
        }
        Err(_) => println!(
            "  ✓ {}",
            tr(
                format!("duplication of {target} allowed (the probe request was rejected on its content, not on the rights)"),
                format!("duplication de {target} autorisée (la requête sonde a été rejetée sur le fond, pas sur les droits)")
            )
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fragment is the only channel between the command line and the
    /// opening screen, so its precedence and escaping are worth pinning down.
    #[test]
    fn a_project_and_an_object_land_in_the_fragment_escaped_as_a_path() {
        const BASE: &str = "http://127.0.0.1:5000/";
        let cases = [
            ("nothing named opens the landing page", false, "", "", BASE.to_string()),
            ("a project opens its flow", false, "MYPROJ", "", format!("{BASE}#project=MYPROJ")),
            ("an object lands on its card", false, "MYPROJ", "compute_x", format!("{BASE}#project=MYPROJ&object=compute_x")),
            ("an object without a project is nothing", false, "", "compute_x", BASE.to_string()),
            ("settings win over a project", true, "MYPROJ", "compute_x", format!("{BASE}#settings")),
            ("settings alone", true, "", "", format!("{BASE}#settings")),
            ("a space arrives percent-encoded", false, "MY PROJ", "my obj", format!("{BASE}#project=MY%20PROJ&object=my%20obj")),
        ];
        for (name, settings, project, object, want) in cases {
            assert_eq!(start_fragment(BASE, settings, project, object), want, "{name}");
        }
    }

    /// The window's log goes to the journal, not to the terminal it was
    /// started from.
    #[test]
    fn the_log_goes_to_the_journal() {
        let dir = std::env::temp_dir().join(format!("legato-journal-{}", std::process::id()));
        let path = dir.join("private/legato.log");
        journal::divert(&path);
        journal!("ui: build started");
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("ui: build started"), "{raw}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flags_are_read_as_go_reads_them() {
        let args: Vec<String> = ["-port=8080", "--instance", "dev", "-settings", "P/o"].map(String::from).to_vec();
        let f = Flags::parse("flow", &args, &["port", "instance"], &["settings"]).unwrap();
        assert_eq!(f.port().unwrap(), 8080);
        assert_eq!(f.str("instance"), "dev");
        assert!(f.bool("settings"));
        assert_eq!(f.args, vec!["P/o"]);
        assert!(Flags::parse("flow", &["-nope".into()], &[], &[]).is_err());
    }
}
