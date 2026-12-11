//! The native window: egui on the server's own state, called in process.
//!
//! The interface holds a `ui::Server` and asks it what the page asks over
//! HTTP, minus the HTTP and the JSON: the flow arrives as the structures the
//! layout produced. Network work runs on the tokio runtime as a `Task`, whose
//! result is picked up on the next frame; dropping the task — leaving the
//! screen that wanted it — stops the work.

mod blur;
mod camera;
mod canvas;
mod changes;
mod corners;
mod docs;
mod code;
mod codesearch;
mod columns;
mod compare;
mod complete;
mod compose;
mod console;
mod dataset;
mod datadiff;
mod datarows;
mod editor;
mod find;
mod form;
mod flow;
mod fuzzy;
mod highlight;
mod history;
mod home;
mod inspector;
mod jobs;
mod kit;
mod loading;
mod motion;
mod multi;
mod palette;
mod places;
mod projectdiff;
mod recipe_settings;
mod reference;
mod removal;
mod run;
mod sample;
mod scenariodiff;
mod scenariomap;
mod scenarios;
mod schemadiff;
mod settings;
mod settle;
mod shortcuts;
mod slot;
mod snapshot;
mod stale;
mod storage;
mod theme;
mod timing;
mod tour;
mod variables;
mod views;
mod wipe;
mod walk;
mod wave;
mod zone;

use crate::i18n::tr;
use std::future::Future;

use eframe::egui::{self, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use kit::Icon;
use tokio::sync::oneshot;

use crate::ui::Server;
use theme::Palette;

/// Work for the interface, running on the runtime.
pub(crate) struct Task<T> {
    rx: oneshot::Receiver<T>,
    handle: tokio::task::JoinHandle<()>,
    got: Option<T>,
}

impl<T: Send + 'static> Task<T> {
    /// Starts `fut`; the window repaints when it is done.
    pub fn spawn(ctx: &egui::Context, fut: impl Future<Output = T> + Send + 'static) -> Task<T> {
        let (tx, rx) = oneshot::channel();
        let ctx = ctx.clone();
        let handle = tokio::spawn(async move {
            let _ = tx.send(fut.await);
            ctx.request_repaint();
        });
        Task { rx, handle, got: None }
    }

    /// The result, once there is one.
    pub fn ready(&mut self) -> Option<&mut T> {
        if self.got.is_none() {
            self.got = self.rx.try_recv().ok();
        }
        self.got.as_mut()
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Where the window opens.
#[derive(Default)]
pub struct Start {
    pub instance: String,
    pub project: String,
    /// An object of the project to land on.
    pub object: String,
    /// The settings open over it (`#settings`).
    pub settings: bool,
}

enum Screen {
    Home(home::Home),
    Flow(flow::FlowView),
}

struct App {
    server: Server,
    palette: Palette,
    screen: Screen,
    snapshot: Option<snapshot::Snapshot>,
    frames: Option<snapshot::Frames>,
    /// Whether an input method is composing (a preedit not empty).
    composing: bool,
    instance_menu: bool,
    jobs: jobs::Jobs,
    /// `toast`: one line at the bottom, for 3.6 s.
    toast: Option<(String, bool, f64)>,
    /// The palette (Ctrl+K).
    finder: palette::PaletteState,
    /// The instance's projects, read when the palette opens on a flow.
    palette_projects: Option<Task<Result<crate::ui::listing::ProjectsResponse, String>>>,
    /// The palette's search in the code (`$`), and a hit's recipe to open
    /// in the editor once the project it is in has landed.
    code: codesearch::CodeSearch,
    edit_on_open: bool,
    /// The instance picked in the menu, for the screen that opens next.
    next_instance: Option<String>,
    /// The listing read when a flow opens, as the page reads it alongside
    /// the flow, and on which instance: the home screen finds it there.
    home_list: Option<(String, Task<Result<crate::ui::listing::ProjectsResponse, String>>)>,
    settings: settings::Settings,
    /// The list of every shortcut (Ctrl+Shift+?, the dock's « ? »).
    shortcuts: shortcuts::Shortcuts,
    /// The top bar's tools island as last drawn: what the settings grow
    /// out of.
    tools: Option<(Rect, Vec<kit::Item<'static>>)>,
    /// The theme the settings say to open in, as last saved.
    start_theme: String,
    /// The theme button's centre as last drawn, where a change of theme
    /// starts its circle; none when the bar has no room for it.
    theme_at: Option<Pos2>,
    wipe: Option<wipe::Wipe>,
    /// How far `theme::warm` has got.
    warmed: usize,
    /// Back and forward (Alt+← / Alt+→, the mouse's side buttons).
    places: places::Places,
    /// The guided tour, while it runs.
    tour: Option<tour::Tour>,
    /// The views island as last drawn, which the tour points at.
    views_at: Option<Rect>,
}

/// The key the web page remembers the last chosen theme under, shared so
/// that both interfaces open the same way.
const THEME_PREF: &str = "legato.theme";

/// Opens the window and returns when it is closed. Must be called on the main
/// thread, inside the runtime's context.
pub fn run(server: Server, start: Start) -> anyhow::Result<()> {
    slot::load(&server);
    #[allow(unused_mut)]
    let mut opts = eframe::NativeOptions {
        viewport: corners::viewport(egui::ViewportBuilder::default().with_title("legato").with_app_id("legato").with_inner_size(snapshot::size()).with_min_inner_size([640.0, 400.0])),
        ..Default::default()
    };
    // Intel's Vulkan driver on Windows crashes in vkCreateDescriptorPool when
    // wgpu asks for its device, and wgpu prefers Vulkan: DX12, the system's
    // own API, is taken instead. WGPU_BACKEND still chooses another.
    #[cfg(windows)]
    if std::env::var_os("WGPU_BACKEND").is_none()
        && let eframe::egui_wgpu::WgpuSetup::CreateNew(new) = &mut opts.wgpu_options.wgpu_setup
    {
        new.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
    }
    eframe::run_native(
        "legato",
        opts,
        Box::new(move |cc| {
            theme::fonts(&cc.egui_ctx);
            blur::install(cc.wgpu_render_state.as_ref());
            corners::install(cc.wgpu_render_state.as_ref());
            kit::install(&cc.egui_ctx);
            let palette = start_palette(&server, &cc.egui_ctx);
            palette.apply(&cc.egui_ctx);
            let mut home_list = None;
            let screen = if start.project.is_empty() {
                Screen::Home(home::Home::new(&server, &cc.egui_ctx, &start.instance, None))
            } else {
                let view = flow::FlowView::new(&server, &cc.egui_ctx, &start.instance, &start.project, &start.object);
                home::remember(&server, &view.instance, &start.project);
                home_list = Some((view.instance.clone(), home::read(&server, &cc.egui_ctx, &view.instance)));
                Screen::Flow(view)
            };
            let mut settings = settings::Settings::default();
            if start.settings {
                settings.open(&server, None, 0.0);
            }
            let start_theme = server.config().theme;
            Ok(Box::new(App { server, palette, screen, snapshot: snapshot::Snapshot::from_env(), frames: snapshot::Frames::from_env(), composing: false, instance_menu: false, next_instance: None, home_list, jobs: Default::default(), toast: None, finder: Default::default(), palette_projects: None, code: Default::default(), edit_on_open: false, settings, shortcuts: Default::default(), tools: None, start_theme, theme_at: None, wipe: None, warmed: 0, places: Default::default(), tour: None, views_at: None }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{} {e}", tr("window:", "fenêtre :")))
}

/// The theme the window opens in, as the settings say: light, dark, the
/// system's, or — the default — whichever the toggle last chose.
fn start_palette(server: &Server, ctx: &egui::Context) -> Palette {
    let dark = match server.config().theme.as_str() {
        "dark" => true,
        "light" => false,
        "system" => ctx.system_theme() == Some(egui::Theme::Dark),
        _ => server.prefs.snapshot().get(THEME_PREF).is_some_and(|t| t == "dark"),
    };
    if dark { theme::DARK } else { theme::LIGHT }
}

/// What a screen asks the window to do next.
pub(crate) enum Go {
    Stay,
    Home,
    /// A project, and the object to land on ("" for none).
    Flow { instance: String, project: String, object: String },
}

impl eframe::App for App {
    /// Under what is drawn, for a window that may be transparent (corners.rs).
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        self.palette.bg.to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(s) = &mut self.snapshot {
            s.input(raw);
        }
        // While a field has the keyboard, egui-winit gives the compositor the
        // caret's place again on every frame that had an event, and GNOME
        // answers each time with an empty preedit — an event: the window
        // painted 60 times a second while nothing moved. Empty outside a
        // composition, it says nothing.
        raw.events.retain(|e| match e {
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                let keep = self.composing || !text.is_empty();
                self.composing = !text.is_empty();
                keep
            }
            egui::Event::Ime(egui::ImeEvent::Commit(_)) => {
                self.composing = false;
                true
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(f) = &mut self.frames {
            f.frame(frame);
        }
        if let Some(s) = &mut self.snapshot {
            s.frame(&ctx);
        }
        // The system's « reduce motion » may have changed while the window was
        // in the background (the page hears it through its media query).
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            kit::read_still();
        }
        if self.wipe.as_mut().is_some_and(|w| w.ready(&ctx)) {
            self.switch_theme(&ctx);
        }
        let p = self.palette;
        let mut go = Go::Stay;
        self.follow_jobs(&ctx);
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg)).show(ui, |ui| {
            let full = ui.max_rect();
            // The band of the top bar moves the window from the gaps between
            // its islands: made first, so that what is drawn over it wins.
            let band = Rect::from_min_size(full.min, vec2(full.width(), kit::TOPBAR_H));
            let bar = ui.interact(band, ui.scope_id().with("band"), Sense::click_and_drag());
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            if bar.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if bar.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            // Ctrl+, anywhere; while the sheet is up it owns the keyboard,
            // so the screen's shortcuts cannot fire behind it.
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma)) {
                self.open_settings(&ctx);
            }
            // Ctrl+Maj+?, ahead of every guard: read from the character, the
            // physical key as a fallback — "?" is Maj+, on AZERTY, Maj+/ on
            // QWERTY. While the list is up it owns Escape, and the keyboard.
            let now = ctx.input(|i| i.time);
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Questionmark) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Slash)) {
                self.shortcuts.toggle(now);
            }
            if self.shortcuts.open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.shortcuts.open = false;
            }
            // A sheet, the list of shortcuts or the palette over it, the
            // screen gets none of the events: Escape closes the palette
            // alone, as on the page.
            let held = if self.settings.open || self.shortcuts.open || self.finder.open { ctx.input_mut(|i| std::mem::take(&mut i.events)) } else { vec![] };
            // Alt and an arrow, the way a browser has them, ahead of the
            // flow's arrows; the mouse's back and forward buttons too.
            if held.is_empty() {
                let by = ctx.input_mut(|i| {
                    let back = i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft) || i.pointer.button_pressed(egui::PointerButton::Extra1);
                    let ahead = i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight) || i.pointer.button_pressed(egui::PointerButton::Extra2);
                    if back { -1 } else if ahead { 1 } else { 0 }
                });
                if by != 0
                    && let Some(place) = self.places.step(by)
                {
                    go = self.restore(place);
                }
            }
            // The build's panel, ahead of the flow's own Escape.
            let typing = ctx.memory(|m| m.focused().is_some());
            if self.jobs.panel.is_some() && matches!(self.screen, Screen::Flow(_)) && held.is_empty() && !typing && !kit::suggesting(&ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.jobs.panel = None;
            }
            let next = match &mut self.screen {
                Screen::Home(h) => h.ui(ui, &self.server, &p),
                Screen::Flow(f) => f.ui(ui, &self.server, &p),
            };
            if let Screen::Flow(f) = &mut self.screen {
                let names = f.names();
                let name = |r: &str| names.get(r).cloned().unwrap_or_else(|| r.to_string());
                let project = f.project.clone();
                let (pick, toast) = self.jobs.job_panel(ui, &self.server, &p, full, f.on_screen(), &project, &name);
                if let Some(t) = toast {
                    self.toast = Some((t, false, ctx.input(|i| i.time)));
                }
                match pick {
                    Some(jobs::Pick::Step(id)) => f.focus(&id),
                    Some(jobs::Pick::Dss(instance, project, id)) => self.open_job(&instance, &project, &id),
                    Some(jobs::Pick::Flow(id)) => {
                        if let Some(j) = self.jobs.list.iter().find(|j| j.id == id) {
                            f.show_job(&self.server, &ctx, j);
                        }
                    }
                    None => {}
                }
            }
            if !held.is_empty() {
                ctx.input_mut(|i| i.events = held);
            }
            if !matches!(next, Go::Stay) {
                go = next;
            }
            if let Screen::Flow(f) = &mut self.screen {
                if let Some(t) = f.toast.take() {
                    self.toast = Some((t, false, ctx.input(|i| i.time)));
                }
                let mut settings = false;
                for ask in f.take_asks() {
                    match ask {
                        flow::Ask::Build { objects, mode } => self.jobs.start(&self.server, &ctx, &f.instance, &f.project, objects, mode),
                        flow::Ask::Settings => settings = true,
                        flow::Ask::Shortcuts => self.shortcuts.toggle(now),
                    }
                }
                if settings {
                    self.open_settings(&ctx);
                }
            }
            let next = self.topbar(ui, full, maximized);
            if !matches!(next, Go::Stay) {
                go = next;
            }
            self.draw_toast(ui, full);
            // Ctrl+K anywhere, or / where nothing is being typed.
            let typing = ctx.memory(|m| m.focused().is_some());
            let free = !self.settings.open && !self.shortcuts.open;
            let (ctrl_k, slash) = ctx.input_mut(|i| (free && i.consume_key(egui::Modifiers::COMMAND, egui::Key::K), free && !typing && i.consume_key(egui::Modifiers::NONE, egui::Key::Slash)));
            // T, on a flow only: the home screen keeps its keys for its search.
            let flow = matches!(self.screen, Screen::Flow(_));
            if flow && free && !typing && ctx.input(|i| i.key_pressed(egui::Key::T) && !i.modifiers.command && !i.modifiers.alt) {
                self.toggle_theme(&ctx);
            }
            if ctrl_k || slash {
                if self.finder.open {
                    self.finder.close(ctx.input(|i| i.time), true);
                } else {
                    self.open_palette(&ctx, "");
                }
            }
            if self.finder.shown() {
                let (kind, q) = self.finder.query();
                let source = self.palette_source(&ctx, kind, &q);
                if let Some(act) = self.finder.ui(ui, &p, full, source) {
                    go = self.palette_act(act, &ctx);
                }
            }
            // `beginTour`: the list makes way for the tour.
            if self.shortcuts.ui(ui, &p, full) {
                self.shortcuts.open = false;
                self.start_tour(&ctx);
            }
            let items = self.tools.as_ref().map(|t| t.1.clone()).unwrap_or_default();
            if let Some(saved) = self.settings.ui(ui, &self.server, &p, full, &items) {
                go = self.settings_saved(&ctx, saved);
            }
            if let Screen::Home(h) = &mut self.screen
                && std::mem::take(&mut h.tour_asked)
            {
                self.start_tour(&ctx);
            }
            self.tour_ui(ui, &p, full);
        });
        resize_edges(&ctx);
        corners::frame(&ctx, frame, &self.palette);
        if let Screen::Flow(f) = &mut self.screen
            && !matches!(go, Go::Stay)
        {
            go = f.hold(&ctx, go);
        }
        match go {
            Go::Stay => {}
            Go::Home => {
                let instance = self.next_instance.take().unwrap_or_else(|| match &self.screen {
                    Screen::Flow(f) => f.instance.clone(),
                    Screen::Home(h) => h.instance.clone(),
                });
                let list = self.home_list.take().filter(|(i, _)| *i == instance).map(|(_, t)| t);
                let mut home = home::Home::new(&self.server, &ctx, &instance, list);
                if matches!(self.screen, Screen::Flow(_)) {
                    home.under = kit::frame_picture(&ctx);
                }
                self.screen = Screen::Home(home);
            }
            Go::Flow { instance, project, object } => {
                home::remember(&self.server, &instance, &project);
                self.home_list = Some((instance.clone(), home::read(&self.server, &ctx, &instance)));
                let mut view = flow::FlowView::new(&self.server, &ctx, &instance, &project, &object);
                view.edit_on_land = std::mem::take(&mut self.edit_on_open);
                // The screen left fades out under what reads the flow: the
                // home screen's mark staying where it was.
                if let Screen::Home(h) = &mut self.screen {
                    view.loader = Some(h.loader(ctx.input(|i| i.time)));
                }
                view.under = kit::frame_picture(&ctx);
                self.screen = Screen::Flow(view);
            }
        }
        let now = ctx.input(|i| i.time);
        match &self.screen {
            Screen::Home(_) => self.places.home(now),
            Screen::Flow(f) => {
                if let Some(object) = f.place() {
                    self.places.flow(now, &f.instance, &f.project, object);
                }
            }
        }
        if self.wipe.as_ref().is_some_and(|w| !w.paint(&ctx)) {
            self.wipe = None;
        }
        blur::idle(&ctx);
        self.warmed = theme::warm(&ctx, self.warmed);
    }
}

/// What the palette can do, beyond the flow's own.
#[derive(Clone)]
enum PaletteAct {
    Flow(flow::Act),
    /// A code search's hit: its ref, project and name, opened in the editor.
    Code(String, String, String),
    /// What the code search does not cover, said in full.
    Toast(String),
    Project(String),
    Theme,
    Home,
    Settings,
    /// `openShortcuts`.
    Shortcuts,
    /// `beginTour`.
    Tour,
    Prefill(&'static str),
}

impl App {
    fn open_palette(&mut self, ctx: &egui::Context, prefill: &str) {
        self.finder.open(prefill, ctx.input(|i| i.time));
        let instance = match &self.screen {
            Screen::Flow(f) => f.instance.clone(),
            Screen::Home(h) => h.instance.clone(),
        };
        let s = self.server.clone();
        self.palette_projects = Some(Task::spawn(ctx, async move { s.projects(&instance).await.map_err(|e| format!("{e:#}")) }));
    }

    /// `paletteEntries`: the flow's, the window's commands, the projects.
    fn palette_source(&mut self, ctx: &egui::Context, kind: Option<&'static str>, q: &str) -> palette::Source<PaletteAct> {
        use palette::{Entry, Source};
        let instance = match &self.screen {
            Screen::Flow(f) => f.instance.clone(),
            Screen::Home(h) => h.instance.clone(),
        };
        match kind {
            Some("scenario") if !matches!(self.screen, Screen::Flow(_)) => return Source::Notice(tr("Open a project to search for a scenario.", "Ouvrez un projet pour chercher un scénario.").into()),
            // Asked of the server, which would ask it of every recipe of the
            // instance for a one-letter answer nobody wants.
            Some("code") if q.chars().count() < 2 => return Source::Notice(tr("Type at least two characters to search for in the code.", "Tapez au moins deux caractères à chercher dans le code.").into()),
            Some("code") => {
                if let Some(n) = self.code.ask(&self.server, ctx, &instance, q) {
                    return Source::Notice(n);
                }
            }
            Some("column") if !matches!(self.screen, Screen::Flow(_)) => return Source::Notice(tr("Open a project to search for a column.", "Ouvrez un projet pour chercher une colonne.").into()),
            _ => {}
        }
        let mut out: Vec<Entry<PaletteAct>> = vec![];
        let current = match &mut self.screen {
            Screen::Flow(f) => {
                match f.palette_entries(&self.server, kind, q) {
                    Source::Notice(n) => return Source::Notice(n),
                    Source::Entries(es) => out.extend(es.into_iter().map(|e| Entry {
                        kind: e.kind,
                        label: e.label,
                        sub: e.sub,
                        hint: e.hint,
                        weight: e.weight,
                        pinned: e.pinned,
                        action: PaletteAct::Flow(e.action),
                    })),
                }
                let command = |label: &str, hint: &'static str, action| Entry { kind: "command", label: label.into(), sub: String::new(), hint, weight: 1.15, pinned: false, action };
                out.push(command(tr("Search a column…", "Chercher une colonne…"), ":", PaletteAct::Prefill(":")));
                out.push(command(tr("Search a scenario…", "Chercher un scénario…"), "*", PaletteAct::Prefill("*")));
                Some(f.project.clone())
            }
            Screen::Home(_) => None,
        };
        let command = |label: &str, hint: &'static str, action| Entry { kind: "command", label: label.into(), sub: String::new(), hint, weight: 1.15, pinned: false, action };
        // Not gated on a project: the code search covers the instance.
        out.push(Entry {
            sub: tr("in the scripts of the whole instance", "dans les scripts de toute l'instance").into(),
            ..command(tr("Search in the code…", "Chercher dans le code…"), "$", PaletteAct::Prefill("$"))
        });
        out.push(command(tr("Light / dark theme", "Thème clair / sombre"), "T", PaletteAct::Theme));
        out.push(command(tr("Keyboard shortcuts", "Raccourcis clavier"), tr("Ctrl+Shift+?", "Ctrl+Maj+?"), PaletteAct::Shortcuts));
        out.push(Entry {
            sub: tr("the flow, the lineage, the code and the search, on this project", "le flow, le lineage, le code et la recherche, sur ce projet").into(),
            ..command(tr("Guided tour", "Visite guidée"), "", PaletteAct::Tour)
        });
        out.push(command(tr("Settings", "Réglages"), "Ctrl+,", PaletteAct::Settings));
        out.push(command(tr("Home", "Accueil"), tr("Esc", "Échap"), PaletteAct::Home));
        // What the code search found, in the server's order: it matched
        // inside the source, which is not on the row (palette.rs ranks a
        // code row by its weight alone).
        if kind == Some("code")
            && let Some(res) = self.code.result()
        {
            let n = res.hits.len();
            let row = |label: String, sub: String, weight: f32, pinned: bool, action| Entry { kind: "code", label, sub, hint: "", weight, pinned, action };
            for (i, hit) in res.hits.iter().enumerate() {
                // Its spaces run together, as the page's text has them.
                let at = hit.lines.first().map_or(String::new(), |l| format!("{}: {}{}{}", l.n, l.before, l.matched, l.after).split_whitespace().collect::<Vec<_>>().join(" "));
                let sub = if hit.count > 1 { format!("{} {} · {at}", hit.count, tr("times", "fois")) } else { at };
                out.push(row(hit.r#ref.clone(), sub, (n - i) as f32, false, PaletteAct::Code(hit.r#ref.clone(), hit.project.clone(), hit.name.clone())));
            }
            // What the search does not cover, said where the search is.
            if !res.lost.is_empty() {
                let sub = res.lost.iter().take(2).map(|l| format!("{} — {}", l.r#ref, l.reason)).collect::<Vec<_>>().join(" · ");
                let all = res.lost.iter().map(|l| format!("{} : {}", l.r#ref, l.reason)).collect::<Vec<_>>().join("\n");
                out.push(row(format!("{} · {}", tr("What the search does not cover", "Ce que la recherche ne couvre pas"), res.lost.len()), sub, 0.4, false, PaletteAct::Toast(all)));
            }
            let found: Vec<(String, String, String)> = res.hits.iter().map(|h| (h.r#ref.clone(), h.project.clone(), h.name.clone())).collect();
            let light = PaletteAct::Flow(flow::Act::LightCode(res.query.clone(), found, res.matched));
            if res.matched > n {
                out.push(row(
                    tr(format!("{} scripts contain « {q} »", res.matched), format!("{} scripts contiennent « {q} »", res.matched)),
                    tr(format!("the first {n} are listed"), format!("les {n} premières sont listées")),
                    0.5,
                    false,
                    light.clone(),
                ));
            }
            if n > 1 {
                let p = res.progress;
                let sub = if p.done { String::new() } else { tr(format!("incomplete index: {} of {} scripts", p.read, p.total), format!("index incomplet : {} scripts sur {}", p.read, p.total)) };
                out.push(row(
                    tr(format!("Light on the flow the {} scripts that contain « {q} »", res.matched), format!("Allumer sur le flow les {} scripts qui contiennent « {q} »", res.matched)),
                    sub,
                    1.0,
                    true,
                    light,
                ));
            }
        }
        if let Some(Ok(list)) = self.palette_projects.as_mut().and_then(|t| t.ready()) {
            for pr in &list.projects {
                out.push(Entry {
                    kind: "project",
                    label: pr.key.clone(),
                    sub: pr.name.clone(),
                    hint: "",
                    weight: if current.as_deref() == Some(pr.key.as_str()) { 0.5 } else { 0.9 },
                    pinned: false,
                    action: PaletteAct::Project(pr.key.clone()),
                });
            }
        }
        Source::Entries(out)
    }

    fn palette_act(&mut self, act: PaletteAct, ctx: &egui::Context) -> Go {
        match act {
            PaletteAct::Flow(a) => {
                if let Screen::Flow(f) = &mut self.screen {
                    f.act(a, &self.server, ctx);
                }
            }
            PaletteAct::Code(r, project, name) => {
                if let Screen::Flow(f) = &mut self.screen
                    && f.reveal_code(&self.server, ctx, &r, &project, &name)
                {
                    return Go::Stay;
                }
                // In a project not on screen: the window goes there.
                self.edit_on_open = true;
                let instance = match &self.screen {
                    Screen::Flow(f) => f.instance.clone(),
                    Screen::Home(h) => h.instance.clone(),
                };
                return Go::Flow { instance, project, object: name };
            }
            PaletteAct::Toast(text) => self.toast = Some((text, true, ctx.input(|i| i.time))),
            PaletteAct::Project(key) => {
                let instance = match &self.screen {
                    Screen::Flow(f) => f.instance.clone(),
                    Screen::Home(h) => h.instance.clone(),
                };
                return Go::Flow { instance, project: key, object: String::new() };
            }
            PaletteAct::Theme => self.toggle_theme(ctx),
            PaletteAct::Home => return Go::Home,
            PaletteAct::Settings => self.open_settings(ctx),
            PaletteAct::Shortcuts => {
                if !self.shortcuts.open {
                    self.shortcuts.toggle(ctx.input(|i| i.time));
                }
            }
            PaletteAct::Prefill(s) => self.open_palette(ctx, s),
            PaletteAct::Tour => self.start_tour(ctx),
        }
        Go::Stay
    }

    /// `settings.open()`: out of the tools island when it is drawn.
    /// `restorePlace`: the home screen, or the object on the flow already
    /// in; another project, or one still loading, opens on it.
    fn restore(&mut self, place: places::Place) -> Go {
        match place {
            places::Place::Home => match self.screen {
                Screen::Home(_) => Go::Stay,
                Screen::Flow(_) => Go::Home,
            },
            places::Place::Flow { instance, project, object } => {
                if let Screen::Flow(f) = &mut self.screen
                    && f.instance == instance
                    && f.project == project
                    && f.go_place(&object)
                {
                    return Go::Stay;
                }
                Go::Flow { instance, project, object }
            }
        }
    }

    /// `startTour`, where the window is: on the flow on screen, or at the
    /// first step from the landing page.
    fn start_tour(&mut self, ctx: &egui::Context) {
        let flow = match &self.screen {
            Screen::Flow(f) => Some((f.instance.as_str(), f.project.as_str())),
            Screen::Home(_) => None,
        };
        self.tour = Some(tour::Tour::start(&self.server, ctx, flow));
    }

    /// The tour over everything, told what the window shows this frame.
    fn tour_ui(&mut self, ui: &mut egui::Ui, p: &Palette, full: Rect) {
        let Some(t) = &mut self.tour else {
            if let Screen::Flow(f) = &mut self.screen {
                f.signals.clear();
            }
            return;
        };
        let mut spots = vec![];
        let mut shown = vec![];
        if let Some(r) = self.finder.from {
            spots.push(("#search-btn", r));
        }
        if let Some(r) = self.views_at {
            spots.push(("#compare-btn", r));
        }
        if self.finder.open {
            shown.push("#palette");
            spots.extend(self.finder.rect.map(|r| ("#palette .palette-inner", r)));
        }
        let scene = match &mut self.screen {
            Screen::Home(h) => {
                spots.push(("#home-search", h.search_at));
                tour::Scene { home: true, flow: None, spots, shown, signals: vec![], node: None, area: full, full }
            }
            Screen::Flow(f) => {
                if let Some((id, sel)) = t.wants().map(|(id, sel)| (id.to_string(), sel))
                    && t.take_frame()
                {
                    f.tour_frame(&id, sel);
                }
                spots.extend(f.spots.iter().copied());
                shown.extend(f.shown());
                let node = t.wants().and_then(|(id, sel)| f.tour_node(id, sel));
                let flow = f.flow().is_some().then_some((f.instance.as_str(), f.project.as_str()));
                tour::Scene { home: false, flow, spots, shown, signals: std::mem::take(&mut f.signals), node, area: f.tour_area(), full }
            }
        };
        let out = t.ui(ui, &self.server, p, &scene);
        if let Some(e) = out.toast {
            self.toast = Some((e, true, ui.input(|i| i.time)));
        }
        if out.end {
            self.tour = None;
        }
    }

    fn open_settings(&mut self, ctx: &egui::Context) {
        let from = self.tools.as_ref().map(|t| t.0);
        self.settings.open(&self.server, from, ctx.input(|i| i.time));
    }

    /// `onSaved`: a new start theme applies now, an unchanged one leaves a
    /// toggle alone; an instance that lost its key, or was removed, sends
    /// the window home, and the home screen reads its projects again.
    fn settings_saved(&mut self, ctx: &egui::Context, saved: settings::Saved) -> Go {
        if saved.theme != self.start_theme && !saved.theme.is_empty() {
            self.palette = start_palette(&self.server, ctx);
            self.palette.apply(ctx);
        }
        self.start_theme = saved.theme;
        let current = match &self.screen {
            Screen::Flow(f) => f.instance.clone(),
            Screen::Home(h) => h.instance.clone(),
        };
        if !saved.usable.contains(&current) {
            self.next_instance = Some(String::new());
            return Go::Home;
        }
        if matches!(self.screen, Screen::Home(_)) { Go::Home } else { Go::Stay }
    }

    /// `jobURL`: the job in DSS.
    fn open_job(&self, instance: &str, project: &str, id: &str) {
        let Ok(c) = self.server.client(instance) else { return };
        let url = format!("{}/projects/{}/jobs/{}/", c.instance().url.trim_end_matches('/'), crate::dss::escape(project), crate::dss::escape(id));
        if let Err(e) = crate::ui::open_in_browser(&url) {
            crate::journal!("app: browser unreachable: {e:#}");
        }
    }

    /// The builds' news, passed on to whoever it concerns.
    fn follow_jobs(&mut self, ctx: &egui::Context) {
        let names = match &self.screen {
            Screen::Flow(f) => f.names(),
            Screen::Home(_) => Default::default(),
        };
        let name = |_: &str, r: &str| names.get(r).cloned().unwrap_or_else(|| r.to_string());
        for e in self.jobs.tick(&self.server, ctx, name) {
            match e {
                jobs::Event::Toast(text, error) => self.toast = Some((text, error, ctx.input(|i| i.time))),
                jobs::Event::Note { object, text, tone } => {
                    if let Screen::Flow(f) = &mut self.screen {
                        f.build_note(&object, text, tone);
                    }
                }
                jobs::Event::Finished { instance, project } => {
                    if let Screen::Flow(f) = &mut self.screen
                        && f.instance == instance
                        && f.project == project
                        && !f.isolated()
                    {
                        f.reload(&self.server, ctx);
                    }
                }
            }
        }
        if let Screen::Flow(f) = &mut self.screen {
            f.set_building(self.jobs.building(&f.project.clone()));
            let states = f.job_view().and_then(|id| self.jobs.list.iter().find(|j| j.id == id)).and_then(|j| jobs::job_states(j, f.on_screen()?, &f.project));
            f.set_job(states);
        }
    }

    /// « See on the flow » of a build, from its list.
    fn show_job(&mut self, ctx: &egui::Context, id: &str) {
        if let (Screen::Flow(f), Some(j)) = (&mut self.screen, self.jobs.list.iter().find(|j| j.id == id)) {
            f.show_job(&self.server, ctx, j);
        }
    }

    /// `.toast`: centred 22 px from the bottom, gone after 3.6 s.
    fn draw_toast(&mut self, ui: &mut egui::Ui, full: Rect) {
        let Some((text, error, at)) = &self.toast else { return };
        let now = ui.input(|i| i.time);
        if now - at > 3.6 {
            self.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        let p = self.palette;
        let font = theme::sans(13.0, 400);
        let max = (full.width() - 32.0).min(460.0) - 26.0;
        let g = ui.painter().layout(text.clone(), font, p.text, max);
        let size = g.size() + vec2(26.0, 18.0);
        // `toast-in`: up 6 px and in over --dur.
        let shown = kit::progress(ui, now, *at, 0.0, kit::DUR, kit::ease);
        let r = Rect::from_min_size(pos2(full.center().x - size.x / 2.0, full.bottom() - 22.0 - size.y + 6.0 * (1.0 - shown)), size);
        let mut painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("toast")));
        painter.multiply_opacity(shown);
        kit::surface(&painter, r, kit::RADIUS, &p);
        let edge = if *error { p.danger.gamma_multiply(0.38) } else { p.border_strong };
        painter.rect_stroke(r, kit::RADIUS, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        painter.galley(r.min + vec2(13.0, 9.0), g, p.text);
    }

    /// `.topbar`: islands floating over the screen, 10 px from the window's
    /// edges — where you are on the left, the views beside it, the search,
    /// and the counts, the tools and the window's buttons on the right.
    /// Dropped by width as app.css drops them.
    fn topbar(&mut self, ui: &mut egui::Ui, full: Rect, maximized: bool) -> Go {
        use kit::Item;
        let p = self.palette;
        let width = full.width();
        let top = full.top() + 10.0;
        let mut go = Go::Stay;
        let (instance, project, stats) = match &self.screen {
            Screen::Home(h) => (h.instance.clone(), None, vec![]),
            Screen::Flow(f) => (f.instance.clone(), Some(f.project.clone()), f.flow().map(|fl| flow::stats(fl, width)).unwrap_or_default()),
        };

        let widest = self
            .server
            .config()
            .instances
            .iter()
            .map(|i| ui.painter().layout_no_wrap(i.name.clone(), theme::sans(13.0, 400), p.text).size().x)
            .fold(0.0, f32::max);
        // The bar reads as a path: legato / instance / project.
        let mut where_ = vec![Item::Brand(Some("legato")), Item::Select(&instance, widest)];
        if let Some(pr) = &project {
            where_.push(Item::Project(pr));
        }
        let (r, clicked) = kit::island(ui, &p, pos2(full.left() + 10.0, top), &where_);
        match clicked {
            Some(0) => go = Go::Home,
            Some(1) => self.instance_menu = !self.instance_menu,
            _ => {}
        }
        let instance_at = r;
        let mut left = r.right() + 8.0;
        let narrow = width <= 1150.0;
        let mut views = vec![];
        let mut views_at = Rect::NOTHING;
        self.views_at = None;
        if let Screen::Flow(f) = &mut self.screen {
            if !narrow {
                views.extend([
                    Item::Button(Some(Icon::Compare), Some(tr("Compare", "Comparer"))),
                    Item::Button(Some(Icon::Timing), Some(tr("Durations", "Durées"))),
                    Item::Button(Some(Icon::Changes), Some(tr("Changes", "Changements"))),
                ]);
            }
            views.push(Item::Button(Some(Icon::Scenarios), Some(tr("Scenarios", "Scénarios"))));
            // While it is the scenarios' list, the island leaves its place
            // to it, as wide as the list (`.pop-open`).
            views_at = Rect::from_min_size(pos2(left, top), vec2(kit::island_width(ui, &views), kit::ISLAND_H));
            self.views_at = Some(views_at);
            if f.scenarios.island_shown(ui.input(|i| i.time)) && f.views.island_shown(ui.input(|i| i.time)) {
                let busy = f.views.busy().filter(|_| !narrow);
                let (_, clicked) = kit::island_busy(ui, &p, views_at.min, &views, busy);
                match clicked {
                    Some(k) if k == views.len() - 1 => f.scenarios.set_open(true, ui.input(|i| i.time)),
                    Some(k) => {
                        if let Some(t) = f.views.press(k, &self.server, ui.ctx(), &f.instance, &f.project) {
                            self.toast = Some((t, false, ui.input(|i| i.time)));
                        }
                    }
                    None => {}
                }
            }
            left = views_at.left() + f.scenarios.slot(views_at.width(), width).max(f.views.slot(views_at.width(), width)) + 12.0;
        }

        // The right group, from the window's edge inwards.
        let window = [
            Item::Window(Icon::Minimize),
            Item::Window(if maximized { Icon::Restore } else { Icon::Maximize }),
            Item::Window(Icon::Close),
        ];
        let mut right = full.right() - 10.0;
        let w = kit::island_width(ui, &window);
        let (_, clicked) = kit::island(ui, &p, pos2(right - w, top), &window);
        match clicked {
            Some(0) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            Some(1) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized)),
            Some(2) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
        right -= w + 7.0;

        let theme_icon = if p.dark { Icon::Sun } else { Icon::Moon };
        let mut tools: Vec<kit::Item<'static>> = vec![];
        let mut actions = vec![];
        if project.is_some() {
            tools.push(Item::Button(Some(Icon::Fit), None));
            actions.push("fit");
        }
        if width > 1000.0 {
            if project.is_some() {
                tools.extend([Item::Sep, Item::Button(Some(Icon::Refresh), None)]);
                actions.extend(["", "refresh"]);
            }
            tools.extend([Item::Button(Some(theme_icon), None), Item::Button(Some(Icon::Settings), None)]);
            actions.extend(["theme", "settings"]);
        }
        self.tools = None;
        self.theme_at = None;
        if !tools.is_empty() {
            let w = kit::island_width(ui, &tools);
            let at = Rect::from_min_size(pos2(right - w, top), vec2(w, kit::ISLAND_H));
            // While it is the settings sheet, or turning into it, the
            // island leaves its place empty (`.pop-open`).
            let clicked = if self.settings.pop_open(ui.input(|i| i.time)) { None } else { kit::island(ui, &p, at.min, &tools).1 };
            self.tools = Some((at, tools.clone()));
            self.theme_at = actions.iter().position(|a| *a == "theme").map(|i| wipe::centre(ui, at, &tools, i));
            match clicked.map(|i| actions[i]) {
                Some("fit") => {
                    if let Screen::Flow(f) = &mut self.screen {
                        f.fit();
                    }
                }
                Some("refresh") => {
                    if let Screen::Flow(f) = &mut self.screen {
                        f.reload(&self.server, ui.ctx());
                    }
                }
                Some("theme") => self.toggle_theme(ui.ctx()),
                Some("settings") => self.open_settings(ui.ctx()),
                _ => {}
            }
            right -= w + 7.0;
        }
        if !stats.is_empty() {
            let items = [Item::Stats(&stats)];
            let w = kit::island_width(ui, &items);
            kit::island(ui, &p, pos2(right - w, top), &items);
            right -= w + 7.0;
        }

        if let Some(w) = self.jobs.slot_width(ui, &p) {
            let names = match &self.screen {
                Screen::Flow(f) => f.names(),
                Screen::Home(_) => Default::default(),
            };
            let flow = match &self.screen {
                Screen::Flow(f) => f.on_screen().map(|fl| (fl, f.project.as_str())),
                Screen::Home(_) => None,
            };
            match self.jobs.draw_pill(ui, &p, right, top, flow, |_, r| names.get(r).cloned().unwrap_or_else(|| r.to_string())) {
                Some(jobs::Pick::Dss(instance, project, id)) => self.open_job(&instance, &project, &id),
                Some(jobs::Pick::Flow(id)) => self.show_job(ui.ctx(), &id),
                _ => {}
            }
            right -= w + 7.0;
        }
        // `.search-wrap`: as wide as the bar has spare, between 110 and 400,
        // in the middle of it (`.topbar-center`: `justify-content: center`).
        self.finder.from = None;
        if project.is_some() {
            let spare = right - 12.0 + 7.0 - left;
            let w = spare.clamp(110.0, 400.0);
            let at = Rect::from_min_size(pos2(left + ((spare - w) / 2.0).max(0.0), top), vec2(w, kit::ISLAND_H));
            self.finder.from = Some(at);
            // Popped into the palette while it is open.
            if !self.finder.island_hidden(ui.input(|i| i.time)) && search(ui, &p, at) {
                self.open_palette(ui.ctx(), "");
            }
        }

        if let Screen::Flow(f) = &mut self.screen {
            f.scenarios_ui(ui, &self.server, &p, views_at, &views, full);
            f.views_ui(ui, &self.server, &p, views_at, &views, full);
        }

        if self.instance_menu {
            let picked = instance_menu(ui, &p, &self.server, instance_at, &instance);
            match picked {
                Some(Some(name)) => {
                    self.instance_menu = false;
                    if name != instance {
                        go = Go::Home;
                        if let Screen::Home(h) = &mut self.screen {
                            h.instance = name.clone();
                        }
                        self.next_instance = Some(name);
                    }
                }
                Some(None) => self.instance_menu = false,
                None => {}
            }
        }
        go
    }

    /// Switches to the other theme, remembered as the last chosen: as a
    /// circle from the theme button when there is one (`reveal`), a second
    /// change mid-circle starting from the theme it lands on.
    fn toggle_theme(&mut self, ctx: &egui::Context) {
        match self.theme_at {
            // No circle under reduced motion, as on the page.
            Some(_) if kit::still() => self.switch_theme(ctx),
            Some(at) if !self.wipe.as_ref().is_some_and(|w| w.waiting()) => self.wipe = Some(wipe::Wipe::start(ctx, at, self.wipe.take())),
            Some(_) => {}
            None => self.switch_theme(ctx),
        }
    }

    fn switch_theme(&mut self, ctx: &egui::Context) {
        self.palette = if self.palette.dark { theme::LIGHT } else { theme::DARK };
        self.palette.apply(ctx);
        let name = if self.palette.dark { "dark" } else { "light" };
        if let Err(e) = self.server.prefs.set(THEME_PREF, Some(name.into())) {
            crate::journal!("app: theme not kept: {e:#}");
        }
    }
}

/// `.topbar .search`: an island that looks like a field and opens the
/// palette — the one search.
fn search(ui: &mut egui::Ui, p: &Palette, r: Rect) -> bool {
    let resp = ui.interact(r, ui.scope_id().with("search"), Sense::click());
    kit::surface(ui.painter(), r, kit::RADIUS_LG, p);
    ui.painter().rect_stroke(r, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong.gamma_multiply(kit::hover(ui, &resp))), egui::StrokeKind::Inside);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    Icon::Search.paint(ui, pos2(r.left() + 13.0 + 6.5, r.center().y), p.text_faint);
    // The key the machine has: ⌘ where there is one, Ctrl elsewhere.
    let kbd = ui.painter().layout_no_wrap((if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl K" }).into(), theme::sans(11.0, 400), p.text_faint);
    let kr = Rect::from_min_size(pos2(r.right() - 11.0 - kbd.size().x - 8.0, r.center().y - 8.0), vec2(kbd.size().x + 8.0, 16.0));
    let room = kr.left() - 4.0 - (r.left() + 34.0);
    let font = theme::sans(13.0, 400);
    let label = canvas::truncate(tr("Search…", "Rechercher…"), room, |s| ui.painter().layout_no_wrap(s.into(), font.clone(), p.text_faint).size().x);
    ui.painter().text(pos2(r.left() + 34.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, p.text_faint);
    ui.painter().rect(kr, 3.0, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.painter().galley(kr.center() - kbd.size() / 2.0, kbd, p.text_faint);
    resp.clicked()
}

/// The instances, under their select. `Some(None)` when the menu was left.
fn instance_menu(ui: &mut egui::Ui, p: &Palette, server: &Server, under: Rect, current: &str) -> Option<Option<String>> {
    let cfg = server.config();
    let mut picked = None;
    let area = egui::Area::new(ui.scope_id().with("instances")).fixed_pos(pos2(under.left() + 33.0, under.bottom() + 6.0)).order(egui::Order::Foreground);
    let shown = area.show(ui.ctx(), |ui| {
        egui::Frame::new().fill(p.bg_elevated).stroke(Stroke::new(1.0, p.border)).corner_radius(kit::RADIUS).inner_margin(4.0).show(ui, |ui| {
            ui.set_min_width(160.0);
            for inst in &cfg.instances {
                let on = inst.name == current;
                let text = egui::RichText::new(&inst.name).font(theme::sans(13.0, if on { 550 } else { 400 })).color(if on { p.text } else { p.text_dim });
                if ui.add(egui::Button::selectable(on, text).min_size(vec2(152.0, 27.0))).clicked() {
                    picked = Some(Some(inst.name.clone()));
                }
            }
        });
    });
    if picked.is_none() && shown.response.clicked_elsewhere() {
        picked = Some(None);
    }
    picked
}

/// Without the system's frame, the window's edges are ours to make resizable.
fn resize_edges(ctx: &egui::Context) {
    use egui::ResizeDirection as D;
    let (maximized, screen, pos, pressed) = ctx.input(|i| {
        (i.viewport().maximized.unwrap_or(false), i.content_rect(), i.pointer.hover_pos(), i.pointer.primary_pressed())
    });
    let Some(pos) = pos else { return };
    if maximized || !corners::OWN_EDGES {
        return;
    }
    const EDGE: f32 = 5.0;
    let near = |a: f32, b: f32| (a - b).abs() <= EDGE;
    let (l, r, t, b) = (near(pos.x, screen.left()), near(pos.x, screen.right()), near(pos.y, screen.top()), near(pos.y, screen.bottom()));
    let dir = match (l, r, t, b) {
        (true, _, true, _) => D::NorthWest,
        (_, true, true, _) => D::NorthEast,
        (true, _, _, true) => D::SouthWest,
        (_, true, _, true) => D::SouthEast,
        (true, ..) => D::West,
        (_, true, ..) => D::East,
        (_, _, true, _) => D::North,
        (.., true) => D::South,
        _ => return,
    };
    ctx.set_cursor_icon(match dir {
        D::North | D::South => CursorIcon::ResizeVertical,
        D::East | D::West => CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => CursorIcon::ResizeNeSw,
    });
    if pressed {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// A point in flow space seen through a pan and a zoom.
#[derive(Clone, Copy)]
pub(crate) struct View {
    pub offset: Vec2,
    pub zoom: f32,
}

impl View {
    pub fn to_screen(&self, x: f64, y: f64) -> Pos2 {
        pos2(x as f32 * self.zoom + self.offset.x, y as f32 * self.zoom + self.offset.y)
    }

    pub fn to_flow(&self, p: Pos2) -> (f64, f64) {
        (((p.x - self.offset.x) / self.zoom) as f64, ((p.y - self.offset.y) / self.zoom) as f64)
    }
}
