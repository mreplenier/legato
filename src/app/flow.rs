//! A project's flow: the canvas under the whole window, the islands of the
//! top bar over it, and the dock along its bottom edge.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::{self, Rect, RichText, Sense, Stroke, pos2, vec2};

use super::canvas::{self, Labels};
use super::inspector;
use super::kit::{self, Icon, TOPBAR_H};
use super::motion::{self, Kind, Morph};
use super::theme::{Palette, sans};
use super::{Go, Task, View};
use crate::ui::Server;
use crate::ui::details::DetailsResponse;
use crate::ui::flow::{ColumnsResponse, FlowResponse};

pub(crate) struct FlowView {
    pub instance: String,
    pub project: String,
    read: Task<Result<Arc<FlowResponse>, String>>,
    /// The flow of the last session, read from disk while DSS is asked.
    kept: Option<Task<Option<Arc<FlowResponse>>>>,
    /// The flow on screen is that one, and the reading is not in yet.
    provisional: bool,
    flow: Option<Arc<FlowResponse>>,
    labels: (Vec<Labels>, Vec<Labels>),
    /// The names given to the lanes' colours, read with each
    /// flow; the lane being renamed, what is typed, and whether its field
    /// still has to take the focus.
    lane_names: HashMap<String, String>,
    lane_edit: Option<(usize, String, bool)>,
    /// Where the view is, and where it is travelling to (camera.rs).
    view: Option<View>,
    cam: Option<super::camera::Travel>,
    selected: Option<usize>,
    hover: Option<usize>,
    /// The proxy under the pointer: a card of its own, which stands for
    /// its object (found like any card).
    hover_proxy: Option<usize>,
    /// The zone under the pointer, and what draws itself (wave.rs).
    hover_zone: Option<usize>,
    waves: super::wave::Waves,
    /// The object to land on once the flow is in, as `legato native P/o` says.
    land_on: String,
    /// The recipe landed on opens in the editor: a code search's hit in a
    /// project not on screen.
    pub edit_on_land: bool,
    /// What the next flow read selects in place of what is selected: a
    /// renamed object, under its new id.
    select_after: Option<String>,
    /// The inspector's heading turned into its field, and the rename it
    /// asked, under way: the old name, the new one.
    insp_rename: Option<(String, bool)>,
    /// The right-click's menu: where, and on which object or zone.
    menu: Option<Menu>,
    renaming: Option<(String, String, Task<Result<(), String>>)>,
    /// The selected recipe's inputs box (inspector.rs), the change written
    /// (its recipe's name and what it said), and the notes the write left,
    /// shown once the flow is read again.
    inputs_edit: inspector::InputsEdit,
    changing: Option<(String, String, Task<Result<crate::ui::recipes::InputsResponse, String>>)>,
    inputs_after: Option<String>,
    /// The palette the labels were cut with: the marks carry its colours.
    labelled_dark: bool,
    /// What the selection depends on and feeds: lit, the rest steps back.
    lineage: Option<HashSet<String>>,
    /// What the inspector says beyond the flow, read once the flow is in.
    details: Option<Task<Result<Option<Arc<DetailsResponse>>, String>>>,
    columns: Option<Task<Result<Arc<ColumnsResponse>, String>>>,
    /// What the window is asked to do, taken each frame.
    asks: Vec<Ask>,
    /// When "All upstream" was armed: it disarms after six seconds.
    armed_at: Option<f64>,
    /// The note under the selection's builds.
    note: Option<(String, inspector::Tone)>,
    /// The objects the window's builds are writing now.
    building: HashSet<String>,
    zone_edit: inspector::ZoneEdit,
    /// A move into a zone on its way, for the object named.
    moving: Option<(String, Task<Result<crate::ui::remove::ZoneMoveResult, String>>)>,
    /// A line for the window to say, taken each frame.
    pub toast: Option<String>,
    /// Until the flow is read, and `DUR` after: what is shown instead.
    pub loader: Option<super::home::Loader>,
    /// The screen this one replaced, as last painted, fading out over `DUR`
    /// from `opened_at`.
    pub under: Vec<egui::epaint::ClippedShape>,
    opened_at: f64,
    /// What the tour is told happened this frame: "fit",
    /// "select", "lineage".
    pub signals: Vec<&'static str>,
    /// What the tour can point at, as last drawn, by the names it gives
    /// them: the seat's panel, the dock's « ? » and its pill.
    pub spots: Vec<(&'static str, Rect)>,
    /// The removal panel, over the inspector while it is open.
    removal: Option<super::removal::RemovalPanel>,
    /// The recipe editor, over the inspector while it is open.
    editor: Option<super::editor::Editor>,
    /// The editor just closed, drawn while the seat morphs away from it.
    gone: Option<super::editor::Editor>,
    /// A dataset's settings in the seat (dataset.rs), and the one leaving.
    dataset: Option<super::dataset::Dataset>,
    gone_ds: Option<super::dataset::Dataset>,
    /// The project's variables in the seat (variables.rs), and leaving it.
    vars: Option<super::variables::Variables>,
    gone_vars: Option<super::variables::Variables>,
    /// The documentation's export (docs.rs): kept for the flow's life,
    /// in the seat while `docs_open`.
    docs: Option<super::docs::Docs>,
    docs_open: bool,
    /// A zone in the inspector's place (zone.rs), and the one leaving it.
    zone: Option<super::zone::ZonePanel>,
    gone_zone: Option<super::zone::ZonePanel>,
    /// A creation in the seat (compose.rs), the one leaving it, and the
    /// object it made, to bring to the middle once the flow is read again.
    compose: Option<super::compose::Compose>,
    gone_cp: Option<super::compose::Compose>,
    center_after: bool,
    /// A recipe read-only beside the seat (reference.rs).
    reference: Option<super::reference::Reference>,
    /// "Edit" on it waits on the editor's question about unsaved code.
    swap_after_leave: bool,
    /// A dataset's column lineage in the canvas's place (columns.rs), and
    /// one being read.
    col_lineage: Option<super::columns::Columns>,
    col_read: Option<(String, LineageRead)>,
    /// The last lineage read, for the reading box: « Columns of … », and
    /// how it ended once it has.
    col_track: Option<(String, Option<Result<(), String>>)>,
    /// What the dock's lens, I or the palette asked, done once the dock is
    /// drawn.
    dock_ask: Option<DockAsk>,
    /// The SQL console (console.rs), and a press of the dock's SQL.
    console: super::console::Console,
    console_click: bool,
    /// The list of where the column lineage stops, open over the dock, and
    /// where the dock's lens starts.
    col_lost: bool,
    lens_at: Option<egui::Pos2>,
    /// What held the seat last frame, and where: a change starts a morph.
    seat: Option<(Form, Rect)>,
    /// The morph under way, and what the seat held before it.
    morph: Option<(Option<Form>, Morph)>,
    /// Where the window was going when the editor asked about its unsaved
    /// code: it goes there once the code is settled.
    after_leave: Option<Go>,
    /// What lights the flow when it is not the selection: the lens's words.
    filter: Option<String>,
    /// The project's scenarios under the top bar (scenarios.rs).
    pub scenarios: super::scenarios::Panel,
    /// A scenario in the seat, the one leaving it, and how many scenarios
    /// and zones were opened: another one is a crossfade.
    scenario: Option<super::scenarios::Scenario>,
    gone_scen: Option<super::scenarios::Scenario>,
    opened: u32,
    /// What lights the flow was asked from a scenario: closing it puts the
    /// flow back.
    scen_lit: bool,
    /// What builds what, painted.
    coverage: Option<HashMap<String, bool>>,
    /// « Durations » and « Changes », and what they paint (views.rs).
    pub views: super::views::Views,
    /// What is lit is framed once the seat has its new width.
    frame_next: bool,
    /// What framing has of the window: under the top bar, short of the panel.
    usable: Rect,
    full: Rect,
    /// A new layout settling from the one before (settle.rs), and the camera
    /// the last frame was painted with.
    settle: Option<super::settle::Settle>,
    painted: Option<View>,
    /// How many objects are shown on their own (`state.isolated`), the whole
    /// flow's last reading to give back, and an isolation on its way.
    isolated: Option<usize>,
    whole: Option<Arc<FlowResponse>>,
    isolating: Option<(Isolating, Task<Result<FlowResponse, String>>)>,
    /// The build the isolated flow is (`state.jobView`): its id and
    /// targets, and how far it has got, read again on every frame.
    job_view: Option<(String, Vec<String>)>,
    job: Option<super::jobs::JobStates>,
    /// What others did in the project since the flow was read (stale.rs),
    /// and what it still reads in the background (loading.rs).
    stale: Option<super::stale::Stale>,
    loading: Option<super::loading::Loading>,
    /// The selection of several in the inspector's place (multi.rs), the
    /// one leaving it, and the box a Maj+glisser is drawing, in flow units.
    multi: Option<super::multi::Multi>,
    gone_multi: Option<super::multi::Multi>,
    /// The removal panel leaving the seat.
    gone_rm: Option<super::removal::RemovalPanel>,
    /// The storage of the selection's datasets in the seat (storage.rs),
    /// and the one leaving it.
    storage: Option<super::storage::StoragePanel>,
    gone_st: Option<super::storage::StoragePanel>,
    marquee: Option<((f64, f64), (f64, f64))>,
    /// Where the arrows stand (walk.rs).
    walk: super::walk::Walk,
}

/// What an isolation lands on: the object selected, at the scale it was
/// read at.
struct Isolating {
    count: usize,
    keep: Option<String>,
    zoom: f32,
    /// A build's: its id and targets, where it stands, and
    /// what the toast says of it.
    job: Option<(String, Vec<String>, Option<super::jobs::JobStates>, String)>,
}

/// What the lens asked.
#[derive(Clone, Copy)]
enum DockAsk {
    Columns,
    LeaveColumns,
    Isolate,
    LeaveIsolation,
    /// The flow read again from DSS.
    Reload,
}

/// What holds the right-hand seat.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Inspector(usize),
    Editor,
    Dataset,
    Variables,
    Docs,
    Compose,
    Removal,
    Storage,
    Scenario(u32),
    Zone(u32),
    Multi,
}

/// What the palette can ask of the flow.
#[derive(Clone)]
pub(crate) enum Act {
    /// F2: the name on screen turned into its field.
    Rename,
    /// V: the project's variables.
    Variables,
    Docs,
    /// N and Maj+N, `compose`: a recipe from the selection, or a dataset.
    Compose(&'static str),
    /// Select an object and bring it to the middle, at full size at least.
    Select(String),
    Build(crate::dss::build::BuildMode),
    /// Alt+B: "All upstream" armed, then run.
    ForcedBuild,
    Zone,
    Remove,
    OpenInDss,
    /// Frame what the selection's lineage lights.
    Lineage,
    /// Show what is lit on its own, or the whole flow back.
    Isolate,
    /// Light what answers a query, of a kind or all.
    Filter(String, Option<&'static str>),
    /// Light the datasets holding a column.
    Column(String),
    Fit,
    Reload,
    /// A scenario into the seat, and the list under the bar.
    Scenario(String),
    Scenarios,
    /// `showTimings()`, `showChanges()`.
    Timings,
    Changes,
    /// Compare with this instance.
    Compare(String),
    /// The SQL console up or down, or up on a dataset's table.
    Console,
    Query(String),
    /// Select what is lit.
    SelectLit,
    ClearSelection,
    /// The storage of the selection's datasets.
    Storage,
    /// What the menu opens on the selected object: its code, beside the
    /// editor, its settings, its first rows, its columns' lineage.
    Edit,
    Beside,
    RecipeSettings,
    DatasetSettings,
    Rows,
    ColumnLineage,
    /// The command that opens the selection.
    CopyLink,
    /// The selected dataset's column names, one a line.
    CopyColumns,
    /// What the code search found, lit on the flow — by
    /// ref, project and name, spelt both ways — of how many in the instance.
    LightCode(String, Vec<(String, String, String)>, usize),
}

/// The menu at a point of the canvas, on an object, a zone (by index)
/// or nothing.
struct Menu {
    at: egui::Pos2,
    node: Option<usize>,
    zone: Option<usize>,
}

/// What an entry of the right-click's menu does, beyond the palette's acts.
enum Pick {
    Act(Act),
    Edit,
    Beside,
    RecipeSettings,
    DatasetSettings,
    Rows,
    Columns,
    /// « Rebuild all upstream… » arms, as the inspector's button does.
    Arm,
    OpenZone(usize),
    /// The zone panel.
    EditZone(usize),
    /// What the zone holds, as the selection.
    SelectZone(usize),
}

/// What the flow asks of the window.
pub(crate) enum Ask {
    /// One job over the objects named.
    Build { objects: Vec<String>, mode: crate::dss::build::BuildMode },
    /// The settings, asked from the console.
    Settings,
    /// The list of every shortcut, from the dock's « ? ».
    Shortcuts,
}

/// `ARM_TIMEOUT`.
const ARM_S: f64 = 6.0;

/// MIN_SCALE, MAX_SCALE.
const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 3.0;

impl FlowView {
    pub fn new(server: &Server, ctx: &egui::Context, instance: &str, project: &str, object: &str) -> FlowView {
        let instance = server.client(instance).map(|c| c.instance().name.clone()).unwrap_or_else(|_| instance.to_string());
        FlowView {
            read: read(server, ctx, &instance, project, false),
            kept: Some(read_kept(server, ctx, &instance, project)),
            provisional: false,
            instance,
            project: project.to_string(),
            flow: None,
            labels: (vec![], vec![]),
            lane_names: HashMap::new(),
            lane_edit: None,
            view: None,
            cam: None,
            hover_zone: None,
            waves: Default::default(),
            selected: None,
            hover: None,
            hover_proxy: None,
            land_on: object.to_string(),
            edit_on_land: false,
            select_after: None,
            insp_rename: None,
            menu: None,
            renaming: None,
            labelled_dark: false,
            lineage: None,
            details: None,
            columns: None,
            asks: vec![],
            armed_at: None,
            note: None,
            building: HashSet::new(),
            zone_edit: Default::default(),
            inputs_edit: Default::default(),
            changing: None,
            inputs_after: None,
            moving: None,
            toast: None,
            signals: vec![],
            spots: vec![],
            removal: None,
            editor: None,
            gone: None,
            dataset: None,
            gone_ds: None,
            vars: None,
            gone_vars: None,
            docs: None,
            docs_open: false,
            zone: None,
            gone_zone: None,
            compose: None,
            gone_cp: None,
            center_after: false,
            reference: None,
            swap_after_leave: false,
            col_lineage: None,
            col_read: None,
            col_track: None,
            dock_ask: None,
            console: super::console::Console::new(server),
            console_click: false,
            col_lost: false,
            lens_at: None,
            seat: None,
            morph: None,
            after_leave: None,
            filter: None,
            scenarios: Default::default(),
            scenario: None,
            gone_scen: None,
            opened: 0,
            scen_lit: false,
            coverage: None,
            views: Default::default(),
            frame_next: false,
            usable: Rect::NOTHING,
            full: Rect::NOTHING,
            settle: None,
            painted: None,
            isolated: None,
            whole: None,
            isolating: None,
            job_view: None,
            job: None,
            stale: None,
            loading: None,
            multi: None,
            gone_multi: None,
            gone_rm: None,
            storage: None,
            gone_st: None,
            marquee: None,
            walk: Default::default(),
            loader: Some(super::home::Loader::new(ctx.input(|i| i.time))),
            under: Vec::new(),
            opened_at: ctx.input(|i| i.time),
        }
    }

    /// Whether a part of the flow is shown on its own: a build ending does
    /// not read the whole flow over it.
    pub fn isolated(&self) -> bool {
        self.isolated.is_some()
    }

    /// What places.rs records of this flow: `None` while it is not in, or
    /// isolated (a cut a bare address could not name); else the object
    /// selected. Nothing selected, or a proxy of another project, is the
    /// project whatever was selected in it: deselecting is no new place.
    pub fn place(&self) -> Option<Option<&str>> {
        let f = self.flow.as_ref().filter(|_| self.isolated.is_none())?;
        Some(self.selected.map(|i| &f.nodes[i]).filter(|n| n.foreign.is_empty()).map(|n| n.id.as_str()))
    }

    /// A place restored on the flow already in: the object selected and
    /// framed, at the scale there is; "" selects nothing. False when the
    /// flow is not one that can (still loading, isolated).
    pub fn go_place(&mut self, object: &str) -> bool {
        let Some(f) = self.flow.clone().filter(|_| self.isolated.is_none()) else { return false };
        if object.is_empty() {
            self.select(None);
        } else if let Some(i) = f.nodes.iter().position(|n| n.id == object) {
            self.select(Some(i));
            if let Some(v) = self.cam.map(|c| c.target).or(self.view) {
                self.center_on(i, v.zoom);
            }
        }
        true
    }

    /// The panels the tour waits on, while they are up.
    pub fn shown(&self) -> Vec<&'static str> {
        let mut out = vec![];
        if self.col_lineage.is_some() {
            out.push("columns");
        }
        if self.editor.is_some() {
            out.push("editor");
        }
        out
    }

    /// The map, where the cards are not drawn.
    fn zone_mode(&self) -> bool {
        let (Some(f), Some(v)) = (&self.flow, self.view) else { return false };
        f.zones.len() >= 2 && (self.lineage.is_none() || self.zone.is_some()) && v.zoom < canvas::ZONE_MAP + canvas::FADE / 2.0
    }

    /// The tour's object: the selection when the step prefers it, else
    /// `id`.
    fn tour_index(&self, id: &str, on_selection: bool) -> Option<usize> {
        let f = self.flow.as_ref()?;
        self.selected.filter(|_| on_selection).or_else(|| f.nodes.iter().position(|n| n.id == id))
    }

    fn screen_rect(&self, i: usize) -> Option<Rect> {
        let (f, v) = (self.flow.as_ref()?, self.view?);
        let n = &f.nodes[i];
        Some(Rect::from_min_size(v.to_screen(n.x, n.y), vec2(n.w as f32, n.h as f32) * v.zoom))
    }

    /// The tour's `target` for an object: its card on screen, none on the
    /// map or under the columns, where no card is drawn.
    pub fn tour_node(&self, id: &str, on_selection: bool) -> Option<Rect> {
        if self.col_lineage.is_some() || self.zone_mode() {
            return None;
        }
        self.screen_rect(self.tour_index(id, on_selection)?).filter(|r| r.intersects(self.full))
    }

    /// Where a card about the flow may go (`area`): the canvas no panel
    /// covers, above the console.
    pub fn tour_area(&self) -> Rect {
        let mut a = self.usable;
        a.max.y -= self.console.inset(self.full);
        a
    }

    /// The tour's `frame`: the step's object brought on screen at a size
    /// its name reads at, when it is not; the selection only when it
    /// cannot even be clicked.
    pub fn tour_frame(&mut self, id: &str, on_selection: bool) {
        if self.col_lineage.is_some() {
            return;
        }
        let (Some(i), Some(v)) = (self.tour_index(id, on_selection), self.view) else { return };
        let Some(r) = self.screen_rect(i) else { return };
        let enough = if self.selected == Some(i) { 40.0 } else { 120.0 };
        if self.tour_area().contains_rect(r) && r.width() >= enough && !self.zone_mode() {
            return;
        }
        // The middle of what no panel covers, not of the room the
        // inspector leaves.
        let (Some(f), zoom) = (&self.flow, v.zoom.max(1.0)) else { return };
        let n = &f.nodes[i];
        let at = vec2((n.x + n.w / 2.0) as f32, (n.y + n.h / 2.0) as f32) * zoom;
        self.go_to(View { offset: self.tour_area().center().to_vec2() - at, zoom });
    }

    pub fn flow(&self) -> Option<&FlowResponse> {
        self.flow.as_deref()
    }

    /// Asks the flow again of DSS, keeping the one on screen until it comes.
    pub fn reload(&mut self, server: &Server, ctx: &egui::Context) {
        self.read = read(server, ctx, &self.instance, &self.project, true);
    }

    /// The flow on screen: the project's, or the part of it isolated.
    pub fn on_screen(&self) -> Option<&FlowResponse> {
        self.flow.as_deref()
    }

    /// A build's step clicked: its object selected, brought to the middle
    /// at a readable scale.
    pub fn focus(&mut self, id: &str) {
        let Some(i) = self.flow.as_ref().and_then(|f| f.nodes.iter().position(|n| n.id == id)) else { return };
        self.select(Some(i));
        if let Some(v) = self.view {
            self.center_on(i, v.zoom.max(0.6));
        }
    }

    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Every object's name by id, for what the builds say.
    pub fn names(&self) -> HashMap<String, String> {
        self.flow.as_ref().map(|f| f.nodes.iter().map(|n| (n.id.clone(), n.name.clone())).collect()).unwrap_or_default()
    }

    /// A build's news about `object`, shown while it is the one selected.
    pub fn build_note(&mut self, object: &str, text: String, tone: inspector::Tone) {
        if let Some(m) = &mut self.multi {
            return m.started(object, tone, text);
        }
        if self.selected.and_then(|i| self.flow.as_ref().map(|f| f.nodes[i].id == object)).unwrap_or(false) {
            self.note = Some((text, tone));
        }
    }

    pub fn set_building(&mut self, ids: HashSet<String>) {
        self.building = ids;
    }

    /// Frames the whole flow again, travelling there.
    pub fn fit(&mut self) {
        let (Some(f), Some(_)) = (&self.flow, self.view) else { return };
        self.signals.push("fit");
        // What the console covers of the bottom is out of the framing.
        let mut framed = self.usable;
        framed.max.y -= self.console.inset(self.full);
        let to = fit_view(f, self.full, framed);
        self.go_to(to);
    }

    /// The view travels to `to` rather than cutting to it.
    fn go_to(&mut self, to: View) {
        match self.view {
            Some(v) => self.cam = Some(super::camera::Travel::new(v, to)),
            None => self.view = Some(to),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette) -> Go {
        let full = ui.max_rect();
        self.spots.clear();
        if let Some(st) = &mut self.stale {
            st.tick(server, ui.ctx(), &self.instance, &self.project);
        }
        if let Some(l) = &mut self.loading {
            // The window's own readings: the scenarios read
            // right after the flow, the lists opened on their answer, a
            // dataset's columns.
            let mut local = vec![];
            if self.scenarios.started() {
                let state = self.scenarios.list().map(|r| r.as_ref().map(|_| ()).map_err(|e| e.clone()));
                local.push(super::loading::Local { id: "scenarios", label: tr("Scenarios", "Scénarios"), state });
            }
            let v = &self.views;
            for (id, label, state) in [("list-Durées", tr("Durations", "Durées"), v.timing.reading()), ("list-Changements", tr("Changes", "Changements"), v.changes.reading()), ("list-Comparaison", tr("Comparison", "Comparaison"), v.diff.reading())] {
                if let Some(state) = state {
                    local.push(super::loading::Local { id, label, state });
                }
            }
            if let Some((label, state)) = &self.col_track {
                local.push(super::loading::Local { id: "column-lineage", label, state: state.clone() });
            }
            if self.provisional {
                local.push(super::loading::Local { id: "flow", label: tr("The flow, read again", "Le flow, relu"), state: None });
            }
            l.tick(server, ui.ctx(), &self.instance, &self.project, &local);
        }
        // The last session's flow, at once, unless the reading is in first:
        // the loading box says it is being read again until it is.
        if let Some(got) = self.kept.as_mut().and_then(|t| t.ready()) {
            let got = got.take();
            self.kept = None;
            if let Some(f) = got.filter(|_| self.flow.is_none()) {
                self.provisional = true;
                self.loading = Some(super::loading::Loading::start(server, ui.ctx(), &self.instance, &self.project));
                self.lane_names = server.lane_names(&self.instance, &self.project);
                self.adopt(ui.ctx(), p, f);
            }
        }
        if let Some(got) = self.read.ready() {
            match got {
                Ok(f) => {
                    if self.whole.as_ref().is_none_or(|old| !Arc::ptr_eq(old, f)) {
                        let f = f.clone();
                        self.provisional = false;
                        // A flow read again keeps what was selected, by id:
                        // a finished build or a reload changes states, not
                        // what one was looking at, which stays where it was
                        // on screen. A whole reading ends an isolation.
                        let kept = self.select_after.take().or_else(|| self.selected.and_then(|i| self.flow.as_ref().map(|old| old.nodes[i].id.clone())));
                        let note = self.note.take();
                        let at = self.anchor();
                        let multi = self.multi.take();
                        self.stale = Some(super::stale::Stale::watch(server, ui.ctx(), &self.instance, &self.project));
                        self.loading = Some(super::loading::Loading::start(server, ui.ctx(), &self.instance, &self.project));
                        self.isolated = None;
                        (self.job_view, self.job) = (None, None);
                        self.whole = Some(f.clone());
                        self.lane_names = server.lane_names(&self.instance, &self.project);
                        self.adopt(ui.ctx(), p, f.clone());
                        let again = kept.and_then(|id| f.nodes.iter().position(|n| n.id == id));
                        self.select(again);
                        // And the selection of several: the next action is
                        // usually on the same set.
                        if let Some(mut m) = multi {
                            let ids: Vec<String> = m.ids.iter().filter(|id| f.nodes.iter().any(|n| &n.id == *id)).cloned().collect();
                            if ids.len() > 1 {
                                m.set(ids, true);
                                self.lineage = Some(m.ids.iter().flat_map(|id| lineage(&f, id)).collect());
                                self.multi = Some(m);
                            }
                        }
                        if let Some(at) = at {
                            self.restore_anchor(at);
                        }
                        if again.is_some() {
                            self.note = note;
                            self.inputs_edit.note = self.inputs_after.take().map(|n| (n, inspector::Tone::Plain));
                        }
                        // What was just created is what one looks at next.
                        if let (Some(i), true, Some(v)) = (again, std::mem::take(&mut self.center_after), self.view) {
                            self.center_on(i, v.zoom);
                        }
                        self.details = Some(read_details(server, ui.ctx(), &self.instance, &self.project));
                        self.columns = Some(read_columns(server, ui.ctx(), &self.instance, &self.project));
                        // Once, a reload keeps them.
                        self.scenarios.load(server, ui.ctx(), &self.instance, &self.project);
                    }
                }
                // A flow that cannot be read again is not shown as if it
                // had been: the last session's is not what DSS holds now.
                Err(e) if self.flow.is_none() || self.provisional => {
                    let e = e.clone();
                    return self.failed(ui, server, p, &e);
                }
                Err(_) => {}
            }
        }
        if let Some((_, task)) = &mut self.isolating
            && let Some(got) = task.ready()
        {
            let got = std::mem::replace(got, Err(String::new()));
            let how = self.isolating.take().unwrap().0;
            match got {
                Ok(f) => self.isolate(ui.ctx(), p, how, Arc::new(f)),
                Err(e) => self.toast = Some(e),
            }
        }
        if let Some(f) = &self.flow
            && self.labelled_dark != p.dark
        {
            self.labels = canvas::labels(ui.ctx(), f, p, self.job_view.is_none());
            self.labelled_dark = p.dark;
        }
        let mut home = Go::Stay;
        // The flow's keys are the flow's only where nothing is being typed.
        let typing = ui.memory(|m| m.focused().is_some());
        let suggesting = kit::suggesting(ui.ctx());
        let (reload, esc, fit, beside, cols, list, iso) = ui.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::R) || i.key_pressed(egui::Key::F5),
                !typing && !suggesting && i.key_pressed(egui::Key::Escape),
                !typing && i.key_pressed(egui::Key::F) && !i.modifiers.any(),
                !typing && i.key_pressed(egui::Key::E) && i.modifiers.shift_only(),
                !typing && i.key_pressed(egui::Key::L) && i.modifiers.shift_only(),
                !typing && i.key_pressed(egui::Key::A) && !i.modifiers.any(),
                !typing && i.key_pressed(egui::Key::I) && !i.modifiers.any(),
            )
        });
        if !typing && ui.input(|i| i.key_pressed(egui::Key::V) && !i.modifiers.any()) {
            self.open_variables(server, ui.ctx());
        }
        // N, the step after what is selected; Maj+N, a table this project
        // does not compute.
        let n = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key: egui::Key::N, pressed: true, modifiers: m, .. } if !typing && !m.command && !m.alt => Some(m.shift),
                _ => None,
            })
        });
        if let Some(shift) = n {
            self.act(Act::Compose(if shift { "dataset" } else { "recipe" }), server, ui.ctx());
        }
        // I, isolating or the way out of it.
        if iso {
            self.act(Act::Isolate, server, ui.ctx());
        }
        if !typing && ui.input(|i| i.key_pressed(egui::Key::F2)) {
            self.rename_selected(server);
        }
        if !typing {
            self.keys(ui, server);
        }
        // A: the scenarios.
        if list {
            self.scenarios.set_open(true, ui.input(|i| i.time));
        }
        // The console: Ctrl+J from anywhere, Q where nothing is typed, and
        // Maj+Q on a Snowflake dataset, its table already in the field.
        let (ctrl_j, shift_q, q) = ui.input_mut(|i| {
            let shift_q = !typing && i.consume_key(egui::Modifiers::SHIFT, egui::Key::Q);
            (i.consume_key(egui::Modifiers::COMMAND, egui::Key::J), shift_q, !typing && i.consume_key(egui::Modifiers::NONE, egui::Key::Q))
        });
        let table = self.selected.and_then(|i| self.flow.as_ref().map(|f| f.nodes[i].clone())).filter(|n| n.kind == "dataset" && n.foreign.is_empty() && n.sub_type == "Snowflake");
        match table {
            Some(n) if shift_q => self.console.query_table(server, ui.ctx(), &self.instance, &self.project, &n.name),
            _ if ctrl_j || q || shift_q => self.console.toggle(server, ui.ctx(), &self.instance, &self.project),
            _ => {}
        }
        // Maj+L, the lineage of the columns rather than of the object.
        if cols && self.col_lineage.is_some() {
            self.leave_columns(ui.ctx());
        } else if cols {
            self.open_columns(server, ui.ctx(), None);
        }
        // Maj+E: the selected recipe beside, else the editor's.
        if beside {
            let node = self.selected.and_then(|i| self.flow.as_ref().map(|f| f.nodes[i].clone())).filter(|n| n.kind == "recipe");
            match (node, &self.editor) {
                (Some(n), _) => self.open_beside(server, ui.ctx(), &n.id, &n.sub_type, &n.foreign),
                (None, Some(ed)) => {
                    let (name, kind) = (ed.name.clone(), ed.recipe_type().to_string());
                    self.open_beside(server, ui.ctx(), &name, &kind, "");
                }
                _ => {}
            }
        }
        if reload {
            self.reload(server, ui.ctx());
        }
        if esc {
            if self.menu.take().is_some() {
            } else if self.console.escape(server, ui.input(|i| i.time)) {
            // The heading's field keeps its Escape.
            } else if self.insp_rename.take().is_some() {
            } else if let Some(ed) = &mut self.editor {
                // The result's sheet is a layer of its own: Escape takes it
                // before the panel.
                if ed.escape(ui.input(|i| i.time)) {
                } else if std::mem::take(&mut self.col_lost) {
                } else if self.col_lineage.is_some() {
                    self.leave_columns(ui.ctx());
                } else if ed.dirty() {
                    ed.ask_leave(ui.ctx(), true);
                } else {
                    self.gone = self.editor.take();
                }
            } else if std::mem::take(&mut self.col_lost) {
            } else if self.col_lineage.is_some() {
                self.leave_columns(ui.ctx());
            } else if let Some(ds) = &mut self.dataset {
                if !ds.escape() {
                    self.gone_ds = self.dataset.take();
                }
            } else if self.vars.is_some() {
                self.gone_vars = self.vars.take();
            } else if self.docs_open {
                self.docs_open = false;
            } else if self.storage.is_some() {
                self.gone_st = self.storage.take();
            } else if self.zone.is_some() {
                self.close_zone();
            } else if self.compose.is_some() {
                self.gone_cp = self.compose.take();
            } else if self.views.escape(ui.input(|i| i.time)) {
            } else if self.scenarios.open {
                self.scenarios.set_open(false, ui.input(|i| i.time));
            } else if self.scenario.is_some() {
                self.close_scenario();
            } else if self.coverage.is_some() {
                self.paint_coverage(false);
            } else if self.isolated.is_some() {
                self.leave_isolation(server, ui.ctx(), p);
            } else if self.multi.is_some() {
                self.set_selection(vec![]);
            } else if self.selected.is_none() && self.filter.is_none() {
                // Painted all the same: the home screen fades in over this
                // frame's picture.
                home = Go::Home;
            } else {
                self.select(None);
                self.lineage = None;
            }
        }
        // Under the columns, F frames what is on screen.
        if fit && let Some(c) = &mut self.col_lineage {
            c.fit(self.usable);
        } else if fit {
            self.fit();
        }
        // Leaving the isolation puts the whole flow back, the selection
        // counted in it: here, before the frame takes its flow, and not
        // halfway through a frame drawing the isolated one.
        if matches!(self.dock_ask, Some(DockAsk::LeaveIsolation)) {
            self.dock_ask = None;
            self.leave_isolation(server, ui.ctx(), p);
        }
        let Some(flow) = self.flow.clone() else {
            ui.painter().rect_filled(full, 0.0, p.bg);
            self.arrival(ui, p, full, false);
            return home;
        };

        let usable = Rect::from_min_max(pos2(full.left(), full.top() + TOPBAR_H), full.max);
        self.usable = usable;
        self.full = full;
        let now = ui.input(|i| i.time);
        let wide = self.editor.as_ref().map_or(0.0, |e| e.wide(now));
        // Any other panel opened in the seat ends a composition
        // .
        if self.editor.is_some() || self.dataset.is_some() || self.vars.is_some() || self.docs_open || self.removal.is_some() || self.scenario.is_some() || self.zone.is_some() {
            self.compose = None;
        }
        if self.editor.is_some() || self.dataset.is_some() || self.vars.is_some() || self.docs_open || self.removal.is_some() || self.compose.is_some() || self.scenario.is_some() || self.zone.is_some() {
            self.gone_st = self.storage.take().or(self.gone_st.take());
        }
        // What the seat's occupant covers, its edges included.
        let seat = if self.editor.is_some() {
            super::editor::Editor::width(full, wide) + 20.0
        } else if self.compose.is_some() {
            super::compose::rect(full).width() + 20.0
        } else if self.dataset.is_some() || self.vars.is_some() || self.docs_open {
            super::dataset::Dataset::rect(full).width() + 20.0
        } else if self.removal.is_some() {
            500.0 + 20.0
        } else if self.storage.is_some() {
            super::storage::StoragePanel::rect(full, 0.0).width() + 20.0
        } else if self.scenario.is_some() {
            self.scenario.as_ref().map_or(0.0, |s| s.rect(full, now).width()) + 20.0
        // The inspector leaves once the column lineage is in, read or still
        // being read: its framing has the whole width (slotWidth is 0 there).
        } else if (self.selected.is_some() || self.zone.is_some() || self.multi.is_some()) && self.col_lineage.is_none() && self.col_read.is_none() {
            inspector::WIDTH + 20.0
        } else {
            0.0
        };
        // The reference after it.
        let beside = self.reference.as_mut().map_or(0.0, |r| r.rect(ui, full, seat, now).width() + 10.0);
        let covered = if seat > 0.0 || beside > 0.0 { seat.max(10.0) + beside } else { 0.0 };
        if covered > 0.0 {
            self.usable.set_right(full.right() - covered - 10.0);
        }
        if std::mem::take(&mut self.frame_next) {
            self.frame_lit(&flow);
        }
        // Landing on an object selects it, lineage and all, in the framing
        // the whole project has: what it is part of is the point.
        if !self.land_on.is_empty() {
            let i = flow.nodes.iter().position(|n| n.id == self.land_on);
            self.land_on.clear();
            self.select(i);
            if std::mem::take(&mut self.edit_on_land)
                && let Some(n) = i.map(|i| flow.nodes[i].clone()).filter(|n| n.kind == "recipe")
            {
                self.run_pick(server, ui.ctx(), &flow, &n, Pick::Edit);
            }
        }
        if self.view.is_none() {
            // What the console covers of the bottom is out of the framing.
            let mut framed = usable;
            framed.max.y -= self.console.inset(full);
            let view = fit_view(&flow, full, framed);
            self.view = Some(view);
            // An object landed on travels to the middle of what the
            // inspector leaves, at the scale the whole project was framed at.
            if let Some(i) = self.selected {
                self.center_on(i, view.zoom);
            }
        }
        // The camera, around the middle of what is in sight. A layout
        // settling takes the camera where it was going, and travels itself.
        if self.settle.is_some()
            && let Some(c) = self.cam.take()
        {
            self.view = Some(c.target);
        }
        if let Some(c) = &mut self.cam {
            let mid = pos2(full.center().x, usable.top() + (usable.height() - self.console.inset(full)) / 2.0);
            let (v, more) = c.step(now, mid);
            self.view = Some(v);
            if more {
                ui.ctx().request_repaint();
            } else {
                self.cam = None;
            }
        }

        // The canvas runs under the islands; the band they float in moves the
        // window, so the canvas answers from under it.
        let resp = ui.interact(usable, ui.scope_id().with("canvas"), Sense::click_and_drag());
        // A hand on the flow takes it from the camera, mid-travel or not.
        if resp.is_pointer_button_down_on() || resp.hover_pos().is_some() && ui.input(|i| i.smooth_scroll_delta.y != 0.0 || i.zoom_delta() != 1.0) {
            self.cam = None;
        }
        let view = self.view.as_mut().unwrap();
        // Maj held draws a box instead of moving the flow (below).
        let shift = ui.input(|i| i.modifiers.shift);
        if resp.dragged() && self.marquee.is_none() && !(shift && resp.drag_started()) {
            view.offset += resp.drag_delta();
        }
        if let Some(at) = resp.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (scroll * 0.0015).exp();
            if factor != 1.0 {
                zoom_at(view, factor, at);
            }
        }
        let view = *view;
        let at = |pos: egui::Pos2| {
            let (x, y) = view.to_flow(pos);
            flow.nodes.iter().position(|n| x >= n.x && x <= n.x + n.w && y >= n.y && y <= n.y + n.h)
        };
        // On the map, the pointer is over zones rather than objects
        // (the map: less than half the flow shown) — never while a
        // lineage is lit, which is always drawn on the flow.
        let zone_mode = flow.zones.len() >= 2 && (self.lineage.is_none() || self.zone.is_some()) && view.zoom < canvas::ZONE_MAP + canvas::FADE / 2.0;
        // A proxy under no card: its object answers the click, the menu,
        // the double click; the walk stands on the proxy itself.
        let at_proxy = |pos: egui::Pos2| {
            let (x, y) = view.to_flow(pos);
            flow.proxies.iter().rposition(|n| x >= n.x && x <= n.x + n.w && y >= n.y && y <= n.y + n.h)
        };
        let real = |k: usize| flow.nodes.iter().position(|n| n.id == flow.proxies[k].of);
        let proxy_at = |pos: egui::Pos2| if at(pos).is_some() { None } else { at_proxy(pos).filter(|&k| real(k).is_some()) };
        let at = |pos: egui::Pos2| at(pos).or_else(|| proxy_at(pos).and_then(real));
        self.hover_proxy = resp.hover_pos().and_then(proxy_at).filter(|_| !zone_mode);
        self.hover = resp.hover_pos().and_then(at).filter(|_| !zone_mode && self.hover_proxy.is_none());
        // A zone is picked out at every zoom, by its box or, in
        // the flow, by the band its title is drawn in.
        let zone_at = |pos: egui::Pos2| {
            let (x, y) = view.to_flow(pos);
            let title = if zone_mode { 0.0 } else { 15.0f64.max(11.0 / view.zoom as f64) * 1.5 };
            flow.zones.iter().rposition(|z| x >= z.x && x <= z.x + z.w && y >= z.y - title && y <= z.y + z.h)
        };
        // What a click there would pick, said by its border;
        // the hand only on the map and on a title.
        self.hover_zone = resp.hover_pos().filter(|_| self.hover.is_none() && self.hover_proxy.is_none() && !resp.dragged()).and_then(zone_at);
        let on_zone = self.hover_zone.zip(resp.hover_pos()).is_some_and(|(i, pos)| zone_mode || view.to_flow(pos).1 < flow.zones[i].y);
        // A Maj+glisser is a Maj+clic over many cards: what the box touches
        // joins what is about to be deleted, or the selection — on the map,
        // the zones it touches join the zones selected (`zonemarquee`).
        if resp.drag_started() && shift && let Some(o) = ui.input(|i| i.pointer.press_origin()) {
            self.marquee = Some((view.to_flow(o), view.to_flow(o)));
        }
        if let (Some(m), Some(at)) = (&mut self.marquee, resp.interact_pointer_pos()) {
            m.1 = view.to_flow(at);
        }
        if resp.drag_stopped() && zone_mode && let Some(((x0, y0), (x1, y1))) = self.marquee.take() {
            let (x0, x1, y0, y1) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
            let mut ids = self.zone.as_ref().map_or(vec![], |p| p.ids.clone());
            for z in flow.zones.iter().filter(|z| z.x <= x1 && z.x + z.w >= x0 && z.y <= y1 && z.y + z.h >= y0) {
                if !ids.contains(&z.id) {
                    ids.push(z.id.clone());
                }
            }
            self.open_zone_panel(&flow, &ids, true);
        }
        if resp.drag_stopped() && let Some(m) = self.marquee.take() {
            let mut ids = super::multi::boxed(&flow, m);
            if !ids.is_empty() {
                ids.retain(|id| self.removal.is_none() && self.storage.is_none() || flow.nodes.iter().any(|n| &n.id == id && n.foreign.is_empty()));
                match (&mut self.removal, &mut self.storage) {
                    (Some(r), _) => r.add(server, ui.ctx(), &self.instance, &self.project, &ids),
                    (None, Some(st)) => st.add(server, ui.ctx(), &self.instance, &self.project, &ids),
                    (None, None) => {
                        let mut all = self.current_selection();
                        all.extend(ids.into_iter().filter(|id| !all.contains(id)).collect::<Vec<_>>());
                        self.set_selection(all);
                    }
                }
            }
        }
        if self.marquee.is_some() {
            ui.ctx().request_repaint();
        }
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let hit = at(pos).filter(|_| !zone_mode);
            let picked = shift && hit.is_some_and(|i| self.pick(server, ui.ctx(), &flow.nodes[i]));
            // A zone is picked out at every zoom, by its box or,
            // in the flow, by the band its title is drawn in.
            let zone = zone_at(pos).filter(|_| hit.is_none()).map(|i| &flow.zones[i]);
            match zone {
                _ if picked => {}
                // `zonepick`: Shift adds the zone to the others, or removes it.
                Some(z) if shift => {
                    let mut ids = self.zone.as_ref().map_or(vec![], |p| p.ids.clone());
                    match ids.iter().position(|id| *id == z.id) {
                        Some(k) => drop(ids.remove(k)),
                        None => ids.push(z.id.clone()),
                    }
                    self.open_zone_panel(&flow, &ids, true);
                }
                Some(z) => self.open_zone_panel(&flow, std::slice::from_ref(&z.id), true),
                None => {
                    self.close_zone();
                    // The storage panel is about that set, and goes with it.
                    self.gone_st = self.storage.take().or(self.gone_st.take());
                    self.select(hit);
                    if hit.is_some() {
                        self.walk.stand = proxy_at(pos);
                    }
                }
            }
        }
        // `dblclick`: on the map the zone opens, framed, or the whole project
        // comes back; a card comes to the middle, at reading size at least.
        if resp.double_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            // A lane's header is renamed in place.
            if let Some((i, _)) = super::canvas::lane_at(ui.ctx(), pos) {
                let given = flow.lanes.get(i).and_then(|l| self.lane_names.get(&l.color.to_lowercase())).cloned();
                self.lane_edit = Some((i, given.unwrap_or_default(), true));
            } else {
                match (zone_mode, at(pos), zone_at(pos)) {
                    (true, _, Some(z)) => self.open_zone(&flow.zones[z]),
                    (false, Some(i), _) => self.center_on(i, view.zoom.max(1.0)),
                    _ => self.fit(),
                }
            }
        }
        // The right-click selects nothing: the menu is a question. The zone
        // under the pointer when there is no card, on the map and on the
        // empty part of a box.
        if resp.secondary_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let node = at(pos).filter(|_| !zone_mode);
            let (x, y) = view.to_flow(pos);
            let zone = if node.is_some() || flow.zones.len() < 2 { None } else { flow.zones.iter().position(|z| x >= z.x && x <= z.x + z.w && y >= z.y && y <= z.y + z.h) };
            self.menu = Some(Menu { at: pos, node, zone });
        }
        // The card stays hovered until the menu lets it go.
        if let Some(i) = self.menu.as_ref().and_then(|m| m.node) {
            self.hover = Some(i);
        }
        if self.hover.is_some() || self.hover_proxy.is_some() || on_zone {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        self.menu_ui(ui, server, p, &flow, zone_mode);

        self.poll_columns(server, ui.ctx(), self.usable);
        let doomed = self.removal.as_mut().and_then(|r| r.doomed());
        let going: HashSet<String> = doomed.as_ref().map(|d| d.going.iter().cloned().collect()).unwrap_or_default();
        let breaking: HashSet<String> = doomed.as_ref().map(|d| d.breaking.iter().cloned().collect()).unwrap_or_default();
        let painter = ui.painter_at(full);
        // The composer's proposal, framed the first time it can be drawn.
        if let Some(around) = self.compose.as_mut().and_then(|c| c.ghosts(&flow)) {
            self.frame_ghosts(around);
        }
        let ghosts = self.compose.as_ref().and_then(|c| c.shown());
        // While a new layout settles, its frame is what is painted, through
        // the camera on its way to the window's.
        let shown = match self.settle.as_mut().map(|s| s.step(now, view)) {
            Some(Some(v)) => {
                ui.ctx().request_repaint();
                v
            }
            Some(None) => {
                self.settle = None;
                view
            }
            None => view,
        };
        self.painted = Some(shown);
        // What draws itself: the lineage asked about the selection, the
        // selection of several or the zone in the panel — else what the card
        // or the zone under the pointer previews.
        let origins: Vec<String> = match (&self.zone, &self.multi, self.selected) {
            (Some(z), ..) => z.ids.iter().flat_map(|id| super::zone::members(&flow, id)).map(|n| n.id.clone()).collect(),
            (_, Some(m), _) => m.ids.clone(),
            (_, _, Some(i)) => vec![flow.nodes[i].id.clone()],
            _ => vec![],
        };
        // The proxy the selection was made on, the wave's start.
        let stand = self.walk.stand.filter(|_| self.zone.is_none() && self.multi.is_none() && self.selected.is_some());
        // A build on screen owns the foreground: nothing previews over it.
        let preview = match (zone_mode, self.hover, self.hover_zone) {
            _ if self.job_view.is_some() => None,
            (false, Some(i), _) => Some(super::wave::Preview::Card(i)),
            (false, None, _) => self.hover_proxy.map(super::wave::Preview::Proxy),
            (true, _, Some(z)) => Some(super::wave::Preview::Zone(z)),
            _ => None,
        };
        let (wave, preview) = self.waves.update(&flow, self.lineage.as_ref(), &origins, self.zone.is_some(), stand, preview, zone_mode, now);
        let (frame, labels, fades) = match &self.settle {
            Some(s) => (&s.flow, &s.labels, Some(&s.fades)),
            None => (&*flow, &self.labels, None),
        };
        let scene = canvas::Scene {
            flow: frame,
            labels: &labels.0,
            proxy_labels: &labels.1,
            view: shown,
            rect: full,
            selected: self.selected,
            multi: self.multi.as_ref().map_or(&[], |m| &m.ids),
            hover: self.hover,
            hover_proxy: self.hover_proxy,
            matches: self.lineage.as_ref(),
            zone_sel: self.zone.as_ref().map_or(&[], |z| &z.ids),
            building: &self.building,
            going: &going,
            breaking: &breaking,
            coverage: self.coverage.as_ref(),
            heat: self.views.heat(),
            diff: self.views.diff(),
            fades,
            grown: ghosts.and_then(|g| g.grown.as_ref()).map(|(id, r)| (id.as_str(), *r)),
            hover_zone: self.hover_zone,
            zone_mode,
            wave,
            preview,
            job: self.job.as_ref(),
            lane_names: &self.lane_names,
            lane_edit: self.lane_edit.as_ref().map(|e| e.0),
        };
        let mut col_ask = None;
        match &mut self.col_lineage {
            Some(c) => {
                col_ask = c.ui(ui, p, full, self.usable, &self.lane_names, |pt, a| {
                    let mut pt = pt.clone();
                    pt.multiply_opacity(a);
                    canvas::paint(&pt, p, &scene);
                });
            }
            None => {
                canvas::paint(&painter, p, &scene);
                // Drawn with the cards, as they fade in from the map.
                if let Some(g) = ghosts {
                    let amount = if frame.zones.len() < 2 || scene.matches.is_some() { 1.0 } else { ((shown.zoom - canvas::ZONE_MAP) / canvas::FADE).clamp(0.0, 1.0) };
                    super::compose::paint_ghosts(&painter, p, shown, g, (amount * 2.0 - 1.0).clamp(0.0, 1.0));
                }
                if let Some(m) = self.marquee {
                    super::multi::paint_marquee(&painter, p, shown, m);
                }
            }
        }
        match col_ask {
            Some(super::columns::Ask::Refocus(id)) => self.open_columns(server, ui.ctx(), Some(id)),
            Some(super::columns::Ask::Closed) => self.col_lineage = None,
            None => {}
        }
        self.lane_field(ui, p, server, &flow);
        // What a panel on the right covers of the dock's row.
        self.dock(ui, p, &flow, full, (covered - 10.0).max(0.0));
        if self.col_lost
            && let (Some(c), Some(at)) = (&mut self.col_lineage, self.lens_at)
            && c.lost_ui(ui, p, at, full, self.usable)
        {
            self.col_lost = false;
        }
        if self.col_lineage.is_none() {
            self.col_lost = false;
        }
        match self.dock_ask.take() {
            Some(DockAsk::Columns) => self.open_columns(server, ui.ctx(), None),
            Some(DockAsk::LeaveColumns) => self.leave_columns(ui.ctx()),
            Some(DockAsk::Isolate) => self.enter_isolation(server, ui.ctx()),
            Some(DockAsk::LeaveIsolation) => {
                self.dock_ask = Some(DockAsk::LeaveIsolation);
                ui.ctx().request_repaint();
            }
            Some(DockAsk::Reload) => self.reload(server, ui.ctx()),
            None => {}
        }

        // What the inspector says beyond the flow, for the panel and for its
        // picture while the seat morphs.
        let details = self.details.as_mut().and_then(|t| t.ready());
        let details_error = match &details {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        let details = match details {
            Some(Ok(Some(d))) => Some(d.clone()),
            _ => None,
        };
        let columns = match self.columns.as_mut().and_then(|t| t.ready()) {
            Some(Ok(c)) => Some(c.clone()),
            _ => None,
        };
        // `buildability`: as the server would refuse it.
        let unbuildable = server.client(&self.instance).ok().and_then(|c| crate::ui::flow::unbuildable(c.instance()));
        let writable = server.client(&self.instance).is_ok_and(|c| c.instance().writable());
        let case = server.config().sql_names;
        let note = self.note.clone();
        let extra = |armed: bool, hide_head: bool| inspector::Extra {
            details: details.as_deref(),
            columns: columns.as_deref(),
            details_error: details_error.as_deref(),
            unbuildable: unbuildable.as_deref(),
            armed,
            note: note.as_ref().map(|(t, tone)| (t.as_str(), *tone)),
            hide_head,
            writable,
            case: &case,
        };

        // The seat: what holds it now, and a morph when that changed.
        let now = ui.input(|i| i.time);
        let form = if self.editor.is_some() {
            Some(Form::Editor)
        } else if self.dataset.is_some() {
            Some(Form::Dataset)
        } else if self.vars.is_some() {
            Some(Form::Variables)
        } else if self.docs_open {
            Some(Form::Docs)
        } else if self.compose.is_some() {
            Some(Form::Compose)
        } else if self.removal.is_some() {
            Some(Form::Removal)
        } else if self.storage.is_some() {
            Some(Form::Storage)
        } else if self.scenario.is_some() {
            Some(Form::Scenario(self.opened))
        } else if let Some(z) = &self.zone {
            Some(Form::Zone(z.serial))
        } else if self.multi.is_some() && self.col_lineage.is_none() {
            Some(Form::Multi)
        } else {
            // The inspector describes a flow object out of sight under the
            // columns; the selection stays, so leaving is a return.
            self.selected.filter(|_| self.col_lineage.is_none()).map(Form::Inspector)
        };
        let to = match form {
            Some(Form::Editor) => super::editor::Editor::rect(full, wide),
            Some(Form::Inspector(_) | Form::Zone(_) | Form::Multi) => inspector::rect(full),
            Some(Form::Dataset) => super::dataset::Dataset::rect(full),
            Some(Form::Variables) => super::variables::Variables::rect(full),
            Some(Form::Docs) => super::docs::Docs::rect(full),
            Some(Form::Compose) => super::compose::rect(full),
            Some(Form::Removal) => super::removal::RemovalPanel::rect(full, self.removal.as_ref().map_or(0.0, |r| r.height)),
            Some(Form::Storage) => super::storage::StoragePanel::rect(full, self.storage.as_ref().map_or(0.0, |s| s.height)),
            Some(Form::Scenario(_)) => self.scenario.as_ref().map_or(Rect::NOTHING, |s| s.rect(full, now)),
            _ => self.seat.map_or(Rect::NOTHING, |s| s.1),
        };
        let was = self.seat.map(|s| s.0);
        if form != was {
            let kind = match (was, form) {
                (None, None) => None,
                (None, Some(_)) => Some(Kind::Open),
                (Some(_), None) => Some(Kind::Close),
                (Some(Form::Inspector(_) | Form::Zone(_) | Form::Multi), Some(Form::Inspector(_) | Form::Zone(_) | Form::Multi)) | (Some(Form::Scenario(_)), Some(Form::Scenario(_))) => Some(Kind::Swap),
                _ => Some(Kind::Shape),
            };
            self.morph = kind.map(|k| (was, Morph::new(k, self.seat.map_or(to, |s| s.1), now)));
        }
        self.seat = form.map(|f| (f, to));
        match form {
            Some(Form::Inspector(_)) => self.spots.push(("inspector", to)),
            Some(Form::Editor) => self.spots.push(("editor", to)),
            _ => {}
        }
        if self.morph.as_ref().is_some_and(|(_, m)| m.done(now)) {
            self.morph = None;
        }
        if self.morph.is_none() {
            self.gone = None;
            self.gone_ds = None;
            self.gone_vars = None;
            self.gone_zone = None;
            self.gone_cp = None;
            self.gone_scen = None;
            self.gone_multi = None;
            self.gone_rm = None;
            self.gone_st = None;
        }
        let scenarios = self.scenarios.list().cloned();
        let shape = self.morph.as_ref().is_some_and(|(_, m)| m.kind == Kind::Shape);
        let look = self.morph.as_ref().map_or(motion::STILL, |(_, m)| m.new_look(ui, to));
        if let Some((from, m)) = &self.morph {
            if let Some(b) = m.boxed(ui, to) {
                kit::surface(&ui.painter_at(full), b, kit::RADIUS_LG, p);
            }
            // The panel leaving, under the one arriving.
            let old = m.old(ui, to);
            ui.push_id("seat-old", |ui| {
                let pic = motion::begin(ui, old);
                match from {
                    Some(Form::Inspector(i)) if *i < flow.nodes.len() => {
                        inspector::ui(ui, p, &flow, &flow.nodes[*i], &extra(false, shape), &mut Default::default(), &mut Default::default(), None, full);
                    }
                    Some(Form::Editor) => {
                        if let Some(ed) = &mut self.gone {
                            ed.hide_head = shape;
                            ed.ui(ui, server, p, &self.instance, &self.project, full);
                        }
                    }
                    Some(Form::Dataset) => {
                        if let Some(ds) = &mut self.gone_ds {
                            ds.hide_head = shape;
                            ds.ui(ui, server, p, &self.instance, full);
                        }
                    }
                    Some(Form::Variables) => {
                        if let Some(v) = &mut self.gone_vars {
                            v.hide_head = shape;
                            v.ui(ui, server, p, &self.instance, full);
                        }
                    }
                    Some(Form::Docs) => {
                        if let Some(d) = &mut self.docs {
                            d.hide_head = shape;
                            d.ui(ui, server, p, &self.instance, full);
                        }
                    }
                    Some(Form::Compose) => {
                        if let Some(c) = &mut self.gone_cp {
                            c.hide_head = shape;
                            c.ui(ui, server, p, &self.instance, &flow, full);
                        }
                    }
                    Some(Form::Scenario(_)) => {
                        if let Some(sc) = &mut self.gone_scen {
                            sc.hide_head = shape;
                            sc.ui(ui, server, p, full, scenarios.as_ref(), &self.instance);
                        }
                    }
                    Some(Form::Zone(_)) => {
                        if let Some(z) = &mut self.gone_zone {
                            z.hide_head = shape;
                            z.ui(ui, server, p, &flow, &self.instance, &self.project, full);
                        }
                    }
                    Some(Form::Removal) => {
                        if let Some(r) = &mut self.gone_rm {
                            r.hide_head = shape;
                            r.ui(ui, server, p, &self.instance, &self.project, full);
                        }
                    }
                    Some(Form::Storage) => {
                        if let Some(st) = &mut self.gone_st {
                            st.hide_head = shape;
                            st.ui(ui, server, p, &self.instance, &self.project, full);
                        }
                    }
                    // Kept under a panel opened from it, gone otherwise.
                    Some(Form::Multi) => {
                        if let Some(m) = self.gone_multi.as_mut().or(self.multi.as_mut()) {
                            m.hide_head = shape;
                            m.ui(ui, server, p, &flow, &self.instance, &self.project, full);
                        }
                    }
                    _ => {}
                }
                motion::end(ui, pic);
            });
        }

        let pic = motion::begin(ui, look);
        if let Some(ed) = &mut self.editor {
            ed.hide_head = shape;
            match ed.ui(ui, server, p, &self.instance, &self.project, full) {
                // Asks first while there is unsaved code.
                Some(super::editor::Ask::Close) if ed.dirty() => ed.ask_leave(ui.ctx(), true),
                Some(super::editor::Ask::Close) => self.gone = self.editor.take(),
                Some(super::editor::Ask::Left) => {
                    if std::mem::take(&mut self.swap_after_leave) {
                        self.swap(server, ui.ctx(), true);
                    } else {
                        self.gone = self.editor.take();
                    }
                    if let Some(go) = self.after_leave.take() {
                        return go;
                    }
                }
                Some(super::editor::Ask::Stayed) => {
                    self.after_leave = None;
                    self.swap_after_leave = false;
                }
                Some(super::editor::Ask::Columns) if self.col_lineage.is_some() => self.leave_columns(ui.ctx()),
                Some(super::editor::Ask::Columns) => self.open_columns(server, ui.ctx(), None),
                Some(super::editor::Ask::KeepBeside) => {
                    let (name, kind) = (ed.name.clone(), ed.recipe_type().to_string());
                    self.open_beside(server, ui.ctx(), &name, &kind, "");
                }
                Some(super::editor::Ask::OpenInDss) => {
                    if let (Some(n), Ok(c)) = (flow.nodes.iter().find(|n| n.id == ed.name || n.name == ed.name), server.client(&self.instance))
                        && let Err(e) = crate::ui::open_in_browser(&dss_url(&c.instance().url, &self.project, n))
                    {
                        crate::journal!("app: browser unreachable: {e:#}");
                    }
                }
                Some(super::editor::Ask::Renamed { was, now }) => {
                    self.toast = Some(tr(format!("{was} renamed to {now}"), format!("{was} renommée en {now}")));
                    self.select_after = Some(now);
                    self.reload(server, ui.ctx());
                }
                None => {}
            }
        } else if let Some(ds) = &mut self.dataset {
            ds.hide_head = shape;
            match ds.ui(ui, server, p, &self.instance, full) {
                Some(super::dataset::Ask::Close) => self.gone_ds = self.dataset.take(),
                // The connection is what a card is drawn from.
                Some(super::dataset::Ask::Saved) => self.reload(server, ui.ctx()),
                Some(super::dataset::Ask::Renamed { was, now }) => {
                    self.toast = Some(tr(format!("{was} renamed to {now}"), format!("{was} renommé en {now}")));
                    self.select_after = Some(now);
                    self.reload(server, ui.ctx());
                }
                None => {}
            }
        } else if let Some(v) = &mut self.vars {
            v.hide_head = shape;
            match v.ui(ui, server, p, &self.instance, full) {
                Some(super::variables::Ask::Close) => self.gone_vars = self.vars.take(),
                None => {}
            }
        } else if self.docs_open
            && let Some(d) = &mut self.docs
        {
            d.hide_head = shape;
            match d.ui(ui, server, p, &self.instance, full) {
                Some(super::docs::Ask::Close) => self.docs_open = false,
                None => {}
            }
        } else if let Some(c) = &mut self.compose {
            c.hide_head = shape;
            match c.ui(ui, server, p, &self.instance, &flow, full) {
                Some(super::compose::Ask::Close) => self.gone_cp = self.compose.take(),
                // Said, then the flow read again with what was
                // made selected and brought to the middle.
                Some(super::compose::Ask::Created(r)) => {
                    self.toast = Some(if r.reused {
                        tr(format!("{} created, it writes {}", r.recipe, r.name), format!("{} créé, il écrit {}", r.recipe, r.name))
                    } else if !r.recipe.is_empty() {
                        tr(format!("{} and {} created", r.name, r.recipe), format!("{} et {} créés", r.name, r.recipe))
                    } else if !r.schema_note.is_empty() {
                        format!("{} {}", r.name, r.schema_note)
                    } else if r.columns > 0 {
                        tr(format!("{} created · {} columns read from the table", r.name, r.columns), format!("{} créé · {} colonnes lues dans la table", r.name, r.columns))
                    } else {
                        tr(format!("{} created", r.name), format!("{} créé", r.name))
                    });
                    self.compose = None;
                    self.select_after = Some(r.name);
                    self.center_after = true;
                    self.reload(server, ui.ctx());
                }
                None => {}
            }
        } else if let Some(panel) = &mut self.removal {
            panel.hide_head = shape;
            match panel.ui(ui, server, p, &self.instance, &self.project, full) {
                Some(super::removal::Ask::Close) => self.gone_rm = self.removal.take(),
                Some(super::removal::Ask::Removed(r)) => {
                    let n = r.deleted.len();
                    let s = if n > 1 { "s" } else { "" };
                    self.toast = Some(tr(format!("{n} object{s} deleted{}", if r.drop_data { ", tables included" } else { "" }), format!("{n} objet{s} supprimé{s}{}", if r.drop_data { ", tables comprises" } else { "" })));
                    self.removal = None;
                    self.select(None);
                    self.reload(server, ui.ctx());
                }
                None => {}
            }
        } else if let Some(st) = &mut self.storage {
            st.hide_head = shape;
            match st.ui(ui, server, p, &self.instance, &self.project, full) {
                Some(super::storage::Ask::Close) => self.gone_st = self.storage.take(),
                // Said, the flow read again; the panel stays
                // only to say what did not go.
                Some(super::storage::Ask::Applied { done, complete }) => {
                    self.toast = Some({ let s = if done > 1 { "s" } else { "" }; tr(format!("Storage changed for {done} dataset{s}"), format!("Stockage modifié pour {done} dataset{s}")) });
                    if complete {
                        self.gone_st = self.storage.take();
                    }
                    self.reload(server, ui.ctx());
                }
                None => {}
            }
        } else if let Some(sc) = &mut self.scenario {
            sc.hide_head = shape;
            let asked = sc.ui(ui, server, p, full, scenarios.as_ref(), &self.instance);
            if let Some(a) = asked {
                self.scenario_ask(server, ui.ctx(), a);
            }
        } else if let Some(z) = &mut self.zone {
            z.hide_head = shape;
            match z.ui(ui, server, p, &flow, &self.instance, &self.project, full) {
                Some(super::zone::Ask::Close) => self.close_zone(),
                // A name or a colour is drawn on the flow, and a longer name
                // widens the box: read again, the panel on the same zone.
                Some(super::zone::Ask::Saved(name)) => {
                    let n = z.ids.iter().filter(|id| !id.is_empty()).count();
                    if n > 1 {
                        self.toast = Some(tr(format!("{n} zones recoloured"), format!("{n} zones recolorées")));
                    } else if let Some(name) = name {
                        self.toast = Some(tr(format!("Zone {name} saved"), format!("Zone {name} enregistrée")));
                    }
                    self.reload(server, ui.ctx());
                }
                Some(super::zone::Ask::Deleted(got)) => {
                    self.toast = Some(match got {
                        Ok(names) if names.len() > 1 => tr(format!("{} zones deleted — their objects are in the default zone", names.len()), format!("{} zones supprimées — leurs objets sont dans la zone par défaut", names.len())),
                        Ok(names) => {
                            let n = names.first().map_or("", |n| n.as_str());
                            tr(format!("Zone {n} deleted — its objects are in the default zone"), format!("Zone {n} supprimée — ses objets sont dans la zone par défaut"))
                        }
                        Err(e) => e,
                    });
                    self.close_zone();
                    self.reload(server, ui.ctx());
                }
                Some(super::zone::Ask::Select(ids)) => {
                    self.close_zone();
                    self.set_selection(ids);
                }
                Some(super::zone::Ask::Change(ids)) => self.open_zone_panel(&flow, &ids, false),
                None => {}
            }
        } else if let Some(m) = self.multi.as_mut().filter(|_| self.col_lineage.is_none()) {
            m.hide_head = shape;
            match m.ui(ui, server, p, &flow, &self.instance, &self.project, full) {
                Some(super::multi::Ask::Close) => self.set_selection(vec![]),
                Some(super::multi::Ask::Change(ids)) => self.set_selection(ids),
                Some(super::multi::Ask::Focus(id)) => {
                    if let (Some(i), Some(v)) = (flow.nodes.iter().position(|n| n.id == id), self.view) {
                        self.center_on(i, v.zoom.max(1.0));
                    }
                }
                Some(super::multi::Ask::Build(mode, objects)) => self.asks.push(Ask::Build { objects, mode }),
                Some(super::multi::Ask::Compose) => self.open_compose(server, ui.ctx(), "recipe"),
                Some(super::multi::Ask::Storage) => self.act(Act::Storage, server, ui.ctx()),
                Some(super::multi::Ask::Delete(ids)) => self.open_removal(server, ui.ctx(), ids),
                // A zone change moves every zone's layout: read again, the
                // selection carried across.
                Some(super::multi::Ask::Moved(got)) => {
                    if let Some(r) = got {
                        let n = r.moved.len();
                        let s = if n > 1 { "s" } else { "" };
                        let zone = if !r.name.is_empty() { r.name.clone() } else { flow.zones.iter().find(|z| z.id == r.zone && !z.name.is_empty()).map_or(r.zone.clone(), |z| z.name.clone()) };
                        self.toast = Some(tr(format!("{n} object{s} moved to {zone}"), format!("{n} objet{s} déplacé{s} vers {zone}")));
                    }
                    self.reload(server, ui.ctx());
                }
                None => {}
            }
        } else if let Some(i) = self.selected.filter(|_| self.col_lineage.is_none()) {
            if self.armed_at.is_some_and(|at| now - at > ARM_S) {
                self.armed_at = None;
            }
            if self.armed_at.is_some() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
            // A move to a zone answered: said, and the flow read again.
            if let Some((name, task)) = &mut self.moving
                && let Some(got) = task.ready()
            {
                match got {
                    Ok(r) => {
                        let zone = if !r.name.is_empty() {
                            r.name.clone()
                        } else {
                            flow.zones.iter().find(|z| z.id == r.zone).map_or(r.zone.clone(), |z| z.name.clone())
                        };
                        self.toast = Some(tr(format!("{name} moved to {zone}"), format!("{name} déplacé vers {zone}")));
                        self.zone_edit = Default::default();
                    }
                    Err(e) => self.zone_edit.note = Some((e.clone(), true)),
                }
                self.moving = None;
                self.reload(server, ui.ctx());
            }
            // A change of inputs answered: said, the flow read again, then what
            // the write left to do.
            if let Some((name, what, task)) = &mut self.changing
                && let Some(got) = task.ready()
            {
                match got {
                    Ok(r) => {
                        self.toast = Some(format!("{name} : {what}"));
                        self.inputs_after = Some(r.notes.join(" ")).filter(|n| !n.is_empty());
                        self.inputs_edit.note = None;
                        self.reload(server, ui.ctx());
                    }
                    Err(e) => self.inputs_edit.note = Some((e.clone(), inspector::Tone::Failed)),
                }
                self.changing = None;
            }
            // A rename answered: said, and the flow read again with the
            // selection on the new id — every link named the old one.
            if let Some((was, now, task)) = &mut self.renaming
                && let Some(got) = task.ready()
            {
                self.toast = Some(match got {
                    Ok(()) => tr(format!("{was} renamed to {now}"), format!("{was} renommé en {now}")),
                    Err(e) => tr(format!("Rename refused: {e}"), format!("Renommage refusé : {e}")),
                });
                if got.is_ok() {
                    self.select_after = Some(now.clone());
                    self.renaming = None;
                    self.reload(server, ui.ctx());
                } else {
                    self.renaming = None;
                }
            }
            let renamable = self.renamable(server, &flow.nodes[i]) && self.renaming.is_none();
            if !renamable {
                self.insp_rename = None;
            }
            let rename = renamable.then_some(&mut self.insp_rename);
            match inspector::ui(ui, p, &flow, &flow.nodes[i], &extra(self.armed_at.is_some(), shape), &mut self.zone_edit, &mut self.inputs_edit, rename, full) {
                Some(inspector::Ask::Rename(to)) => {
                    let n = &flow.nodes[i];
                    let (s, inst, proj, name, kind, t) = (server.clone(), self.instance.clone(), self.project.clone(), n.name.clone(), n.kind.clone(), to.clone());
                    let task = Task::spawn(ui.ctx(), async move {
                        let client = s.client(&inst).map_err(|e| format!("{e:#}"))?;
                        if kind == "recipe" {
                            s.rename_recipe(&client, &proj, &name, &t).await.map_err(|e| crate::ui::dss_message(&e))
                        } else {
                            s.rename_dataset(&client, &proj, &name, &t).await.map(|_| ()).map_err(|e| e.error)
                        }
                    });
                    self.renaming = Some((n.name.clone(), to, task));
                }
                Some(inspector::Ask::MoveZone { zone, new_zone }) => {
                    self.zone_edit.note = Some((tr("Moving…", "Déplacement…").into(), false));
                    let (s, inst, proj, id) = (server.clone(), self.instance.clone(), self.project.clone(), flow.nodes[i].id.clone());
                    let task = Task::spawn(ui.ctx(), async move {
                        let client = s.client(&inst).map_err(|e| format!("{e:#}"))?;
                        s.move_to_zone(&client, &proj, &zone, &new_zone, &[id]).await.map_err(|e| format!("{e:#}"))
                    });
                    self.moving = Some((flow.nodes[i].name.clone(), task));
                }
                Some(inspector::Ask::Inputs { add, remove }) => {
                    let n = &flow.nodes[i];
                    let what = if add.is_empty() { tr(format!("{} removed from the inputs", remove.join(", ")), format!("{} retiré des entrées", remove.join(", "))) } else { tr(format!("{} added to the inputs", add.join(", ")), format!("{} ajouté aux entrées", add.join(", "))) };
                    self.inputs_edit.note = Some((tr("Saving…", "Enregistrement…").into(), inspector::Tone::Running));
                    let (s, inst, proj, id) = (server.clone(), self.instance.clone(), self.project.clone(), n.id.clone());
                    let task = Task::spawn(ui.ctx(), async move {
                        let client = s.client(&inst).map_err(|e| format!("{e:#}"))?;
                        s.change_inputs(&client, &proj, &id, &add, &remove).await.map_err(|e| e.error)
                    });
                    self.changing = Some((n.name.clone(), what, task));
                }
                Some(inspector::Ask::CopyColumns(names, count)) => self.copy_columns(ui.ctx(), &names, count),
                Some(inspector::Ask::Focus(id)) => {
                    if let (Some(k), Some(v)) = (flow.nodes.iter().position(|n| n.id == id), self.view) {
                        self.center_on(k, v.zoom.max(1.0));
                    }
                }
                Some(inspector::Ask::EditZone) => {
                    let zone = flow.nodes[i].zone.clone();
                    self.open_zone_panel(&flow, &[zone], false);
                }
                Some(inspector::Ask::Close) => self.select(None),
                Some(inspector::Ask::Arm) => self.armed_at = Some(now),
                Some(inspector::Ask::Settings) => {
                    let n = &flow.nodes[i];
                    let project = if n.foreign.is_empty() { self.project.clone() } else { n.foreign.clone() };
                    let name = n.id.strip_prefix(&format!("{project}.")).unwrap_or(&n.id).to_string();
                    self.dataset = Some(super::dataset::Dataset::open(server, ui.ctx(), &self.instance, &project, &name, &n.sub_type));
                }
                Some(inspector::Ask::Edit) => {
                    self.editor = Some(super::editor::Editor::open(server, ui.ctx(), &self.instance, &self.project, &flow.nodes[i].id));
                }
                Some(inspector::Ask::Remove) => {
                    self.removal = Some(super::removal::RemovalPanel::open(server, ui.ctx(), &self.instance, &self.project, vec![flow.nodes[i].id.clone()]));
                }
                Some(inspector::Ask::OpenInDss) => {
                    if let Ok(c) = server.client(&self.instance)
                        && let Err(e) = crate::ui::open_in_browser(&dss_url(&c.instance().url, &self.project, &flow.nodes[i]))
                    {
                        crate::journal!("app: browser unreachable: {e:#}");
                    }
                }
                Some(inspector::Ask::Build(mode)) => self.run_build(server, &flow.nodes[i], mode),
                None => {}
            }
        }
        motion::end(ui, pic);
        // Above the seat, as it is laid after it.
        if let Some(r) = &mut self.reference {
            match r.ui(ui, server, p, full, seat, &self.project) {
                Some(super::reference::Ask::Close) => self.reference = None,
                Some(super::reference::Ask::Swap) => self.swap(server, ui.ctx(), false),
                None => {}
            }
        }
        // The console, over the canvas and short of the slot on the right.
        if std::mem::take(&mut self.console_click) {
            self.console.toggle(server, ui.ctx(), &self.instance, &self.project);
        }
        match self.console.ui(ui, server, p, full, covered, &self.instance, &self.project) {
            Some(super::console::Ask::Settings) => self.asks.push(Ask::Settings),
            None => {}
        }
        // The badge and the name, travelling over both.
        if let Some((from, m)) = &self.morph
            && shape
        {
            let painter = ui.painter_at(full);
            let head = |f: Form, ed: Option<&super::editor::Editor>, ds: Option<&super::dataset::Dataset>, va: Option<&super::variables::Variables>, dc: Option<&super::docs::Docs>, zo: Option<&super::zone::ZonePanel>, cp: Option<&super::compose::Compose>, sc: Option<&mut super::scenarios::Scenario>, mu: Option<&super::multi::Multi>, rm: Option<&super::removal::RemovalPanel>, st: Option<&super::storage::StoragePanel>| match f {
                Form::Zone(_) => zo.map(|z| z.head(&painter, p, full)),
                Form::Multi => mu.map(|m| m.head(&painter, p, full)),
                Form::Inspector(i) => flow.nodes.get(i).map(|n| inspector::head(&painter, p, n, full)),
                Form::Editor => ed.map(|e| e.head(&painter, p, full)),
                Form::Dataset => ds.map(|d| d.head(&painter, p, full)),
                Form::Variables => va.map(|v| v.head(&painter, p, full)),
                Form::Docs => dc.map(|d| d.head(&painter, p, full)),
                Form::Compose => cp.map(|c| c.head(&painter, p, full)),
                Form::Scenario(_) => sc.map(|s| s.head(&painter, p, full)),
                Form::Removal => rm.map(|r| r.head(&painter, p, full)),
                Form::Storage => st.map(|s| s.head(&painter, p, full)),
            };
            let old = from.and_then(|f| head(f, self.gone.as_ref(), self.gone_ds.as_ref(), self.gone_vars.as_ref(), self.docs.as_ref(), self.gone_zone.as_ref(), self.gone_cp.as_ref(), self.gone_scen.as_mut(), self.gone_multi.as_ref().or(self.multi.as_ref()), self.gone_rm.as_ref(), self.gone_st.as_ref()));
            let new = form.and_then(|f| head(f, self.editor.as_ref(), self.dataset.as_ref(), self.vars.as_ref(), self.docs.as_ref(), self.zone.as_ref(), self.compose.as_ref(), self.scenario.as_mut(), self.multi.as_ref(), self.removal.as_ref(), self.storage.as_ref()));
            if let (Some(a), Some(b)) = (old, new) {
                m.heads(ui, &a, &b);
            }
        }
        self.arrival(ui, p, full, true);
        home
    }

    /// The zoom, the shortcuts, the console, and the key to
    /// the cards' colours, in a row along the bottom.
    fn dock(&mut self, ui: &mut egui::Ui, p: &Palette, flow: &FlowResponse, full: Rect, covered: f32) {
        let painter = ui.painter_at(full);
        let font = sans(12.0, 500);
        let width = |s: &str, f: &egui::FontId| ui.painter().layout_no_wrap(s.into(), f.clone(), p.text_dim).size().x;

        // The key: the states the cards carry, and the one this window adds.
        use super::views::Key;
        let mut items: Vec<Key> = [
            ("out_of_date", tr("Out of date", "Périmé"), p.warn, false),
            ("failed", tr("Build failed", "Build en échec"), p.danger, false),
            ("empty", tr("Never built", "Jamais construit"), p.text_faint, true),
        ]
        .into_iter()
        .filter(|(s, ..)| flow.nodes.iter().any(|n| n.state == *s))
        .map(|(_, l, c, h)| if h { Key::Ring(l, c) } else { Key::Dot(l, c) })
        .collect();
        if !items.is_empty() {
            items.push(Key::Dot(tr("Building", "En construction"), p.accent));
        }
        // `COVERAGE_LEGEND`, in the states' place while the flow is painted;
        // then a painted view's.
        if self.coverage.is_some() {
            items = vec![Key::Dot(tr("Built by an active scenario", "Construit par un scénario actif"), p.ok), Key::Dot(tr("Built by none", "Construit par aucun"), p.warn)];
        } else if let Some(keys) = self.views.legend(p) {
            items = keys;
        } else if let Some(j) = self.job.as_ref().filter(|_| self.job_view.is_some()) {
            // `JOB_LEGEND`, the steps the build has: in that view nothing on
            // the canvas says whether an object is up to date.
            use super::jobs::Step;
            items = [(Step::Running, tr("Being written", "En cours d'écriture"), p.accent), (Step::Done, tr("Built", "Construit"), p.ok), (Step::Failed, tr("Failed", "En échec"), p.danger), (Step::Waiting, tr("Not built yet", "Pas encore construit"), p.text_faint)]
                .into_iter()
                .filter(|(s, ..)| j.seen.contains(s))
                .map(|(s, l, c)| if s == Step::Waiting { Key::Ring(l, c) } else { Key::Dot(l, c) })
                .collect();
        }
        let key_font = sans(12.0, 400);
        let key_widths: Vec<f32> = items
            .iter()
            .map(|k| match k {
                Key::Word(l) => width(l, &key_font),
                Key::Ramp => 78.0,
                Key::Dot(l, _) | Key::Ring(l, _) => 7.0 + 5.0 + width(l, &key_font),
            })
            .collect();
        // The lens: what is lit and what can be done with it.
        let lens: Vec<(String, f32)> = match self.selected {
            _ if self.col_lineage.is_some() => {
                // The columns' lens, which takes the flow back.
                let c = self.col_lineage.as_ref().unwrap();
                let name = flow.nodes.iter().find(|n| n.id == c.dataset).map_or(c.dataset.as_str(), |n| n.name.as_str());
                let text = format!("{} · {name} · {}", tr("Columns", "Colonnes"), c.data.summary);
                let mut v = vec![(text.clone(), (10.0 + width(&text, &font) + 7.0 + 9.0 + 10.0).max(124.0 - 2.0))];
                if let Some(lost) = c.lost_label() {
                    v.push((lost.clone(), 10.0 + width(&lost, &font) + 10.0));
                }
                v
            }
            _ if self.job_view.is_some() => {
                // A build is named by its targets, and left by its cross.
                let targets: Vec<&str> = self.job_view.as_ref().map_or(vec![], |(_, t)| {
                    t.iter().map(|r| flow.nodes.iter().find(|n| &n.id == r).filter(|n| !n.name.is_empty()).map_or(r.as_str(), |n| n.name.as_str())).collect()
                });
                let text = format!("Build · {}", targets.join(", "));
                let mut v = vec![(text.clone(), (10.0 + width(&text, &font) + 7.0 + 9.0 + 10.0).max(124.0 - 2.0))];
                if self.selected.map(|i| &flow.nodes[i]).is_some_and(|n| n.kind == "dataset" && n.foreign.is_empty()) {
                    v.push((tr("Columns", "Colonnes").into(), 10.0 + width(tr("Columns", "Colonnes"), &font) + 10.0));
                }
                v
            }
            _ if self.isolated.is_some() => {
                // The isolated set is the frame, and a lineage lit inside it
                // what dims part of that frame: the lens names both.
                let mut text = tr(format!("Isolated · {} objects", self.isolated.unwrap_or(0)), format!("Isolé · {} objets", self.isolated.unwrap_or(0)));
                let node = self.selected.map(|i| &flow.nodes[i]);
                if let Some(n) = node {
                    text += &format!(" · {} {}", tr("lineage of", "lineage de"), if n.name.is_empty() { &n.id } else { &n.name });
                } else if let Some(m) = self.multi.as_ref().filter(|_| self.lineage.is_some()) {
                    text += &tr(format!(" · lineage of {} objects", m.ids.len()), format!(" · lineage de {} objets", m.ids.len()));
                }
                let mut v = vec![(text.clone(), (10.0 + width(&text, &font) + 7.0 + 9.0 + 10.0).max(124.0 - 2.0))];
                if node.is_some_and(|n| n.kind == "dataset" && n.foreign.is_empty()) {
                    v.push((tr("Columns", "Colonnes").into(), 10.0 + width(tr("Columns", "Colonnes"), &font) + 10.0));
                }
                v
            }
            // So is a selection's of several.
            None if self.multi.is_some() && self.lineage.is_some() => {
                let text = format!("Lineage · {} {}", self.multi.as_ref().map_or(0, |m| m.ids.len()), tr("objects", "objets"));
                vec![(text.clone(), (10.0 + width(&text, &font) + 10.0).max(124.0 - 2.0)), (tr("Isolate", "Isoler").into(), 10.0 + width(tr("Isolate", "Isoler"), &font) + 10.0)]
            }
            // A zone's lineage is its answer, dismissed with the zone.
            None if self.zone.is_some() && self.lineage.is_some() => {
                let text = match self.zone.as_ref().map(|z| (z.ids.len(), z.name())) {
                    Some((1, name)) => format!("Lineage · zone {name}"),
                    Some((_, n_zones)) => format!("Lineage · {n_zones}"),
                    None => String::new(),
                };
                vec![(text.clone(), (10.0 + width(&text, &font) + 10.0).max(124.0 - 2.0)), (tr("Isolate", "Isoler").into(), 10.0 + width(tr("Isolate", "Isoler"), &font) + 10.0)]
            }
            // What a filter lit wins over the selection it leaves in place.
            _ if self.filter.is_some() => {
                // A filter's lens may be cleared: its text, then a cross.
                let text = self.filter.clone().unwrap_or_default();
                let mut v = vec![(text.clone(), (10.0 + width(&text, &font) + 7.0 + 9.0 + 10.0).max(124.0 - 2.0))];
                if self.lineage.as_ref().is_some_and(|l| l.len() >= 2) {
                    v.push((tr("Isolate", "Isoler").into(), 10.0 + width(tr("Isolate", "Isoler"), &font) + 10.0));
                }
                if self.selected.map(|i| &flow.nodes[i]).is_some_and(|n| n.kind == "dataset" && n.foreign.is_empty()) {
                    v.push((tr("Columns", "Colonnes").into(), 10.0 + width(tr("Columns", "Colonnes"), &font) + 10.0));
                }
                v
            }
            None => vec![],
            Some(i) => {
                let n = &flow.nodes[i];
                let text = format!("Lineage · {}", if n.name.is_empty() { &n.id } else { &n.name });
                let mut v = vec![(text.clone(), (10.0 + width(&text, &font) + 10.0).max(124.0 - 2.0))];
                v.push((tr("Isolate", "Isoler").into(), 10.0 + width(tr("Isolate", "Isoler"), &font) + 10.0));
                if n.kind == "dataset" && n.foreign.is_empty() {
                    v.push((tr("Columns", "Colonnes").into(), 10.0 + width(tr("Columns", "Colonnes"), &font) + 10.0));
                }
                v
            }
        };

        // A row that wraps, as far as the panel on the right,
        // and grows upwards from the bottom edge. The lens is one item.
        let mut widths = vec![2.0 + 24.0 + 1.0 + 42.0 + 1.0 + 24.0 + 2.0, 10.0 + width("?", &font) + 10.0, 10.0 + 13.0 + 6.0 + width("SQL", &font) + 10.0];
        // The loading box, then the stale flow's, after the console's: there only
        // while there is something to say.
        let reading = self.loading.as_mut().and_then(|l| l.label(ui.input(|i| i.time)));
        let reading_at = widths.len();
        if let Some(t) = &reading {
            widths.push(9.0 + 13.0 + 7.0 + width(t, &font) + 10.0);
        }
        let stale = self.stale.as_ref().and_then(|s| s.text());
        let stale_at = widths.len();
        if let Some(t) = &stale {
            widths.push(10.0 + 13.0 + 6.0 + width(t, &font) + 10.0);
        }
        let legend_at = widths.len();
        if !items.is_empty() {
            widths.push(11.0 * 2.0 + key_widths.iter().sum::<f32>() + 13.0 * (items.len() - 1) as f32);
        }
        // A painted view, cleared from here, before the rest.
        let pill = self.views.pill().map(|t| {
            let w = (10.0 + width(&t, &font) + 7.0 + 9.0 + 10.0).max(124.0 - 2.0);
            (t, w)
        });
        let group = pill.iter().chain(&lens);
        let lens_w: f32 = group.clone().map(|(_, w)| w + 2.0).sum::<f32>() + 8.0 * (group.count().max(1) - 1) as f32;
        let max_right = full.right() - 10.0 - covered;
        let mut rows: Vec<Vec<f32>> = vec![vec![]];
        let mut x = full.left() + 10.0;
        for w in widths.iter().map(|w| w + 2.0).chain((!lens.is_empty() || pill.is_some()).then_some(lens_w)) {
            if x + w > max_right && !rows.last().unwrap().is_empty() {
                rows.push(vec![]);
                x = full.left() + 10.0;
            }
            rows.last_mut().unwrap().push(x);
            x += w + 8.0;
        }
        let mut places = vec![];
        for (k, row) in rows.iter().enumerate() {
            let y = full.bottom() - 10.0 - 30.0 - (rows.len() - 1 - k) as f32 * (30.0 + 8.0);
            places.extend(row.iter().map(|&x| pos2(x, y)));
        }
        let mut places = places.into_iter();
        // Every box has a 1 px border on each side around what it holds.
        let boxed = |w: f32, at: egui::Pos2| {
            let r = Rect::from_min_size(at, vec2(w + 2.0, 30.0));
            kit::dock_box(&painter, r, p);
            r
        };
        let mut next = || places.next().unwrap_or(pos2(full.left() + 10.0, full.bottom() - 40.0));

        // − 27% +.
        let zoom = boxed(widths[0], next());
        let minus = Rect::from_min_size(pos2(zoom.left() + 1.0 + 2.0, zoom.center().y - 12.0), vec2(24.0, 24.0));
        let level = Rect::from_min_size(pos2(minus.right() + 1.0, zoom.top()), vec2(42.0, 30.0));
        let plus = Rect::from_min_size(pos2(level.right() + 1.0, minus.top()), vec2(24.0, 24.0));
        let center = pos2(full.center().x, full.top() + TOPBAR_H + (full.height() - TOPBAR_H) / 2.0);
        // `zoomBy(0.8)`, `zoomBy(1.25)`.
        for (r, glyph, factor) in [(minus, "−", 0.8), (plus, "+", 1.25)] {
            let b = ui.interact(r, ui.scope_id().with(glyph), Sense::click());
            // An icon button.
            let h = kit::hover(ui, &b);
            ui.painter().rect_filled(r, kit::RADIUS_SM, p.bg_hover.gamma_multiply(h));
            if b.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, sans(14.0, 400), kit::mix(p.text_dim, p.text, h));
            // Under the columns, their camera: the flow is out of sight. On
            // the flow a step travels, counted from where the last one was
            // going, around the middle of what is in sight.
            match &mut self.col_lineage {
                Some(c) if b.clicked() => zoom_at(&mut c.view, factor, center),
                None if b.clicked() => {
                    if let Some(mut v) = self.cam.map(|c| c.target).or(self.view) {
                        let mid = pos2(self.usable.center().x, self.usable.top() + (self.usable.height() - self.console.inset(full)) / 2.0);
                        zoom_at(&mut v, factor, mid);
                        self.go_to(v);
                    }
                }
                _ => {}
            }
        }
        let zoom = self.col_lineage.as_ref().map(|c| c.view.zoom).or(self.view.map(|v| v.zoom));
        let pct = format!("{}%", (zoom.unwrap_or(1.0) * 100.0).round());
        ui.painter().text(level.center(), egui::Align2::CENTER_CENTER, pct, sans(12.0, 400), p.text_dim);

        // `?` and `SQL`, the dock's buttons.
        let q = boxed(widths[1], next());
        let sql = boxed(widths[2], next());
        self.spots.push(("shortcuts", q));
        let qr = ui.interact(q, ui.scope_id().with("shortcuts"), Sense::click());
        let h = dock_hover(ui, p, q, &qr);
        if qr.clicked() {
            self.asks.push(Ask::Shortcuts);
        }
        ui.painter().text(q.center(), egui::Align2::CENTER_CENTER, "?", font.clone(), kit::mix(p.text_dim, p.text, h));
        let sr = ui.interact(sql, ui.scope_id().with("console"), Sense::click());
        // Pressed while the console is up: the accent, its
        // border at 45 %, the hover in the accent's wash.
        let pressed = kit::fade(ui, ui.scope_id().with("console-pressed"), self.console.open);
        let hover = kit::hover(ui, &sr);
        ui.painter().rect_filled(sql.shrink(1.0), kit::RADIUS - 1.0, kit::mix(p.bg_hover, p.accent_soft, pressed).gamma_multiply(hover));
        if pressed > 0.0 {
            let edge = kit::mix(p.border, kit::mix(p.bg_panel, p.accent, 0.45), pressed);
            ui.painter().rect_stroke(sql, kit::RADIUS, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        }
        if sr.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let c = kit::mix(kit::mix(p.text_dim, p.text, hover), kit::mix(p.accent, kit::accent_hover(p), hover), pressed);
        self.console_click |= sr.clicked();
        Icon::Console.paint(ui, pos2(sql.left() + 11.0 + 6.5, sql.center().y), c);
        ui.painter().text(pos2(sql.left() + 11.0 + 13.0 + 6.0, sql.center().y), egui::Align2::LEFT_CENTER, "SQL", font.clone(), c);

        if let (Some(t), Some(l)) = (&reading, &mut self.loading) {
            let r = boxed(widths[reading_at], next());
            l.button(ui, p, r, t);
            l.pop(ui, p, r, &self.project);
        }
        // It asks for a decision rather than offers one.
        if let Some(t) = &stale {
            let r = boxed(widths[stale_at], next());
            let resp = ui.interact(r, ui.scope_id().with("stale"), Sense::click());
            dock_hover(ui, p, r, &resp);
            ui.painter().rect_stroke(r, kit::RADIUS, Stroke::new(1.0, kit::mix(p.bg_panel, p.warn, 0.45)), egui::StrokeKind::Inside);
            Icon::Stale.paint(ui, pos2(r.left() + 11.0 + 6.5, r.center().y), p.warn);
            ui.painter().text(pos2(r.left() + 11.0 + 13.0 + 6.0, r.center().y), egui::Align2::LEFT_CENTER, t, font.clone(), p.warn);
            let tip = self.stale.as_ref().map_or(String::new(), |s| s.tip());
            if resp.on_hover_text(tip).clicked() {
                self.stale = None;
                self.dock_ask = Some(DockAsk::Reload);
            }
        }
        if !items.is_empty() {
            let legend = boxed(widths[legend_at], next());
            let mut lx = legend.left() + 1.0 + 11.0;
            for (k, w) in items.iter().zip(key_widths) {
                let dot = pos2(lx + 3.5, legend.center().y);
                let (l, at) = match k {
                    Key::Word(l) => (*l, lx),
                    Key::Ramp => {
                        let r = Rect::from_min_size(pos2(lx, legend.center().y - 3.0), vec2(78.0, 6.0));
                        // Rounded at 3 px: a disc at each end.
                        super::views::ramp(&painter, p, r.shrink2(vec2(3.0, 0.0)), 1.0);
                        painter.circle_filled(pos2(r.left() + 3.0, r.center().y), 3.0, p.ok);
                        painter.circle_filled(pos2(r.right() - 3.0, r.center().y), 3.0, p.danger);
                        lx += w + 13.0;
                        continue;
                    }
                    Key::Ring(l, c) => {
                        painter.circle_stroke(dot, 2.8, Stroke::new(1.4, *c));
                        (*l, lx + 12.0)
                    }
                    Key::Dot(l, c) => {
                        painter.circle_filled(dot, 3.5, *c);
                        (*l, lx + 12.0)
                    }
                };
                painter.text(pos2(at, legend.center().y), egui::Align2::LEFT_CENTER, l, key_font.clone(), p.text_dim);
                lx += w + 13.0;
            }
        }

        // The selection's lineage is said, not offered: nothing to click.
        if lens.is_empty() && pill.is_none() {
            return;
        }
        let mut at = next();
        self.lens_at = Some(at);
        if let Some((t, w)) = &pill {
            let r = boxed(*w, at);
            at.x += w + 2.0 + 8.0;
            if kit::lens_lit(ui, &painter, p, r, ui.scope_id().with("view-pill"), t) {
                self.views.clear(ui.input(|i| i.time));
            }
        }
        for (k, (t, w)) in lens.iter().enumerate() {
            let r = boxed(*w, at);
            at.x += w + 2.0 + 8.0;
            if k == 0 {
                self.spots.push(("lineage-pill", r));
                if (self.selected.is_none() && self.zone.is_none() && self.multi.is_none()) || self.col_lineage.is_some() || self.isolated.is_some() || self.filter.is_some() {
                    // Clearing what the filter lit.
                    let clicked = kit::lens_lit(ui, &painter, p, r, ui.scope_id().with("lens"), t);
                    if clicked && self.col_lineage.is_some() {
                        self.dock_ask = Some(DockAsk::LeaveColumns);
                    } else if clicked && self.isolated.is_some() {
                        self.dock_ask = Some(DockAsk::LeaveIsolation);
                    } else if clicked {
                        // The lineage back to what is selected.
                        self.filter = None;
                        self.lineage = self.selected.filter(|_| self.job_view.is_none()).map(|i| lineage(flow, &flow.nodes[i].id));
                        self.scen_lit = false;
                    }
                    continue;
                }
                painter.text(pos2(r.left() + 11.0, r.center().y), egui::Align2::LEFT_CENTER, t, font.clone(), p.accent);
                continue;
            }
            let resp = ui.interact(r, ui.scope_id().with(t), Sense::click());
            let h = dock_hover(ui, p, r, &resp);
            if resp.clicked() && t == tr("Columns", "Colonnes") {
                self.dock_ask = Some(DockAsk::Columns);
            }
            if resp.clicked() && t == tr("Isolate", "Isoler") {
                self.dock_ask = Some(DockAsk::Isolate);
            }
            // The columns lost, in the amber of a reading that stopped.
            if self.col_lineage.is_some() {
                painter.text(pos2(r.left() + 11.0, r.center().y), egui::Align2::LEFT_CENTER, t, font.clone(), p.warn);
                if resp.clicked() {
                    self.col_lost = !self.col_lost;
                }
                continue;
            }
            painter.text(pos2(r.left() + 11.0, r.center().y), egui::Align2::LEFT_CENTER, t, font.clone(), kit::mix(p.text_dim, p.text, h));
        }
    }

    /// What the palette offers about this flow, as far as
    /// the native window can do it.
    /// Leaving the flow waits on the editor's question while
    /// it holds unsaved code. Answers where to go now.
    /// The screen left and the loader, over the flow once it is `read`:
    /// both fade out.
    fn arrival(&mut self, ui: &mut egui::Ui, p: &Palette, full: Rect, read: bool) {
        let now = ui.input(|i| i.time);
        if !self.under.is_empty() {
            let a = 1.0 - kit::progress(ui, now, self.opened_at, 0.0, kit::dur(), kit::ease);
            let mut painter = ui.painter().clone();
            painter.multiply_opacity(a);
            for c in &self.under {
                painter.with_clip_rect(c.clip_rect).add(c.shape.clone());
            }
            if a <= 0.0 {
                self.under = Vec::new();
            }
        }
        if let Some(l) = &mut self.loader {
            let area = Rect::from_min_max(pos2(full.left(), full.top() + TOPBAR_H), full.max);
            if !l.ui(ui, p, area, &tr(format!("Loading {}…", self.project), format!("Chargement de {}…", self.project)), read) {
                self.loader = None;
            }
        }
    }

    pub fn hold(&mut self, ctx: &egui::Context, go: Go) -> Go {
        match &mut self.editor {
            Some(ed) if ed.dirty() => {
                ed.ask_leave(ctx, true);
                self.after_leave = Some(go);
                Go::Stay
            }
            _ => go,
        }
    }

    pub fn palette_entries(&mut self, server: &Server, kind: Option<&str>, q: &str) -> super::palette::Source<Act> {
        use super::palette::{Entry, Source};
        use crate::dss::build::BuildMode;
        let Some(flow) = self.flow.clone() else { return Source::Entries(vec![]) };
        if kind == Some("column") && self.columns.as_mut().and_then(|t| t.ready()).is_none() {
            return Source::Notice(tr("Reading the schemas…", "Lecture des schémas…").into());
        }
        // Read right after the flow: this covers the seconds before it lands.
        let scenarios = self.scenarios.list().cloned();
        if kind == Some("scenario") {
            match &scenarios {
                None => return Source::Notice(tr("Reading the scenarios…", "Lecture des scénarios…").into()),
                Some(Err(e)) => return Source::Notice(tr(format!("Unreadable scenarios: {e}"), format!("Scénarios illisibles : {e}"))),
                Some(Ok(l)) if l.scenarios.is_empty() && l.lost.is_empty() => return Source::Notice(tr("This project has no scenario: nothing runs there on its own.", "Ce projet n'a aucun scénario : rien n'y tourne tout seul.").into()),
                _ => {}
            }
        }
        let mut out: Vec<Entry<Act>> = vec![];
        let mut add = |label: &str, hint: &'static str, action: Act, sub: &str| {
            out.push(Entry { kind: "command", label: label.into(), sub: sub.into(), hint, weight: 1.15, pinned: false, action });
        };
        // The same for a selection of several, which is then what
        // "selected" means.
        if let Some(m) = &self.multi {
            let sub = tr(format!("{} objects selected", m.ids.len()), format!("{} objets sélectionnés", m.ids.len()));
            add(tr("Build what is missing…", "Construire ce qui manque…"), "⇧B", Act::Build(BuildMode::Missing), &sub);
            add(tr("Change zone…", "Changer de zone…"), "", Act::Zone, &sub);
            add(tr("Delete the selection…", "Supprimer la sélection…"), tr("Del", "Suppr"), Act::Remove, &sub);
            add(tr("Clear the selection", "Vider la sélection"), tr("Esc", "Échap"), Act::ClearSelection, &sub);
        }
        if let Some(i) = self.selected {
            let n = &flow.nodes[i];
            if server.client(&self.instance).ok().and_then(|c| crate::ui::flow::unbuildable(c.instance())).is_none() {
                add(tr("Build this object", "Construire cet objet"), "B", Act::Build(BuildMode::Only), &n.name);
                add(tr("Build what is missing", "Construire ce qui manque"), "⇧B", Act::Build(BuildMode::Missing), &n.name);
                add(tr("Rebuild all upstream…", "Tout reconstruire en amont…"), "⌥B", Act::Build(BuildMode::All), &n.name);
            }
            if n.kind == "recipe" {
                add(tr("Edit the code", "Éditer le code"), "E", Act::Edit, &n.name);
                add(tr("Open beside the editor", "Ouvrir à côté de l'éditeur"), "⇧E", Act::Beside, &n.name);
                add(tr("Script settings", "Réglages du script"), "S", Act::RecipeSettings, &n.name);
            }
            if n.kind == "dataset" && n.foreign.is_empty() {
                add(tr("Dataset settings", "Réglages du dataset"), "S", Act::DatasetSettings, &n.name);
                add(tr("First rows", "Premières lignes"), "D", Act::Rows, &n.name);
                add(tr("Copy the columns", "Copier les colonnes"), "", Act::CopyColumns, tr("their names, one per line", "leurs noms, un par ligne"));
                if n.sub_type == "Snowflake" {
                    add(tr("Query in the SQL console", "Interroger dans la console SQL"), "", Act::Query(n.name.clone()), &n.name);
                }
                add(tr("New script from here", "Nouveau script à partir d'ici"), "N", Act::Compose("recipe"), &n.name);
            }
            if n.foreign.is_empty() && (n.kind == "recipe" || n.kind == "dataset") {
                add(tr("Rename…", "Renommer…"), "F2", Act::Rename, &n.name);
            }
            if n.foreign.is_empty() {
                add(tr("Copy the legato link", "Copier le lien legato"), "", Act::CopyLink, tr("the command that opens this object", "la commande qui ouvre cet objet"));
                add(tr("Change zone…", "Changer de zone…"), "", Act::Zone, &n.name);
                add(tr("Delete…", "Supprimer…"), tr("Del", "Suppr"), Act::Remove, &n.name);
            }
            add(tr("Frame the lineage", "Cadrer le lineage"), "L", Act::Lineage, &n.name);
            add(tr("Isolate the lineage", "Isoler le lineage"), "I", Act::Isolate, &n.name);
            if n.kind == "dataset" && n.foreign.is_empty() {
                add(tr("Column lineage", "Lineage des colonnes"), "⇧L", Act::ColumnLineage, &n.name);
            }
            add(tr("Open in DSS", "Ouvrir dans DSS"), "", Act::OpenInDss, &n.name);
        }
        add(tr("New dataset", "Nouveau dataset"), "⇧N", Act::Compose("dataset"), "");
        if let Some(lit) = self.lineage.as_ref().filter(|l| l.len() > 1) {
            add(tr("Select the lit objects", "Sélectionner les objets allumés"), "", Act::SelectLit, &format!("{} {}", lit.len(), tr("objects", "objets")));
        }
        if self.multi.is_some() {
            add(tr("Change the selection's storage", "Changer le stockage de la sélection"), "S", Act::Storage, "");
        }
        add(tr("Refresh the flow", "Rafraîchir le flow"), "R", Act::Reload, "");
        add(tr("Fit to screen", "Ajuster à l'écran"), "F", Act::Fit, "");
        add(tr("Project variables", "Variables du projet"), "V", Act::Variables, "");
        add(tr("Project documentation", "Documentation du projet"), "", Act::Docs, tr("export as an HTML page, Markdown or SVG", "exporter en page HTML, en Markdown ou en SVG"));
        add(tr("Project scenarios", "Scénarios du projet"), "A", Act::Scenarios, "");
        add(tr("Build durations", "Durées de build"), "", Act::Timings, "");
        add(tr("Recent changes", "Changements récents"), "H", Act::Changes, "");
        let cfg = server.config();
        for inst in server.comparable(&self.instance) {
            let url = cfg.instances.iter().find(|i| i.name == inst).map_or("", |i| i.url.as_str());
            add(&tr(format!("Compare with {inst}"), format!("Comparer à {inst}")), "", Act::Compare(inst.clone()), url);
        }
        add(tr("SQL console", "Console SQL"), "Q", Act::Console, tr("write a query and send it to Snowflake", "écrire une requête et l'envoyer à Snowflake"));
        // Their id in the sub-title, and their state: « inactive » is searched.
        if let Some(Ok(l)) = &scenarios {
            for s in &l.scenarios {
                let mut bits = vec![];
                if s.id != s.name {
                    bits.push(s.id.clone());
                }
                if !s.active {
                    bits.push(tr("inactive", "inactif").into());
                }
                bits.push(s.triggers.first().map_or(tr("no trigger", "sans déclencheur").into(), |t| if t.summary.is_empty() { t.r#type.clone() } else { t.summary.clone() }));
                if !s.builds.is_empty() {
                    bits.push(format!("{} {}", s.builds.len(), tr("object(s)", "objet(s)")));
                }
                let label = if s.name.is_empty() { s.id.clone() } else { s.name.clone() };
                out.push(Entry { kind: "scenario", label, sub: bits.join(" · "), hint: "", weight: if s.active { 1.0 } else { 0.8 }, pinned: false, action: Act::Scenario(s.id.clone()) });
            }
            for lost in &l.lost {
                out.push(Entry { kind: "scenario", label: lost.r#ref.clone(), sub: lost.reason.clone(), hint: "", weight: 0.7, pinned: false, action: Act::Scenario(lost.r#ref.clone()) });
            }
        }
        for n in &flow.nodes {
            let what = if !n.operation.is_empty() { &n.operation } else if !n.sub_type.is_empty() { &n.sub_type } else { &n.kind };
            out.push(Entry {
                kind: if n.kind == "recipe" { "recipe" } else { "dataset" },
                label: n.id.clone(),
                sub: format!("{what}{}", if n.foreign.is_empty() { "" } else { tr(" · from another project", " · d'un autre projet") }),
                hint: "",
                weight: 1.0,
                pinned: false,
                action: Act::Select(n.id.clone()),
            });
        }
        if !q.is_empty() && matches!(kind, None | Some("dataset") | Some("recipe")) {
            let count = filter_nodes(&flow, q, kind).len();
            if count > 1 {
                out.push(Entry {
                    kind: "command",
                    label: tr(format!("Light everything that answers « {q} »"), format!("Allumer tout ce qui répond à « {q} »")),
                    sub: format!("{count} {}", tr("objects", "objets")),
                    hint: "",
                    weight: 1.0,
                    pinned: true,
                    action: Act::Filter(q.to_string(), kind.and_then(|k| super::palette::KINDS.iter().find(|x| x.0 == k).map(|x| x.0))),
                });
            }
        }
        if kind == Some("column")
            && let Some(Ok(index)) = self.columns.as_mut().and_then(|t| t.ready())
        {
            let mut seen: Vec<(String, Vec<String>)> = vec![];
            for d in &index.datasets {
                for c in &d.columns {
                    if c.name.is_empty() {
                        continue;
                    }
                    match seen.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&c.name)) {
                        Some((_, ins)) => ins.push(d.name.clone()),
                        None => seen.push((c.name.clone(), vec![d.name.clone()])),
                    }
                }
            }
            let case = server.config().sql_names;
            for (name, ins) in seen {
                let sub = if ins.len() == 1 { ins[0].clone() } else { format!("{} datasets", ins.len()) };
                out.push(Entry { kind: "column", label: super::sample::col_name(&name, &case), sub, hint: "", weight: 1.0, pinned: false, action: Act::Column(name) });
            }
        }
        Source::Entries(out)
    }

    /// Column names to the clipboard, said in a toast.
    fn copy_columns(&mut self, ctx: &egui::Context, names: &str, count: usize) {
        ctx.copy_text(names.to_string());
        self.toast = Some(tr(format!("{count} column{s} copied", s = if count > 1 { "s" } else { "" }), format!("{count} colonne{s} copiée{s}", s = if count > 1 { "s" } else { "" })));
    }

    /// A code search's hit, by its ref
    /// or, in its own project, by its name, selected where it is and opened
    /// in the editor. False when this flow does not hold it.
    pub fn reveal_code(&mut self, server: &Server, ctx: &egui::Context, r: &str, project: &str, name: &str) -> bool {
        let Some(flow) = self.flow.clone() else { return false };
        let found = flow.nodes.iter().position(|n| n.id == r).or_else(|| (project == self.project).then(|| flow.nodes.iter().position(|n| n.id == name)).flatten());
        let Some(i) = found else { return false };
        self.select(Some(i));
        if let Some(v) = self.view {
            self.center_on(i, v.zoom);
        }
        let n = flow.nodes[i].clone();
        if n.kind == "recipe" {
            self.run_pick(server, ctx, &flow, &n, Pick::Edit);
        }
        true
    }

    /// Carries out what the palette chose.
    pub fn act(&mut self, act: Act, server: &Server, ctx: &egui::Context) {
        let Some(flow) = self.flow.clone() else { return };
        match act {
            Act::Edit | Act::Beside | Act::RecipeSettings | Act::DatasetSettings | Act::Rows | Act::ColumnLineage => {
                let Some(n) = self.selected.map(|i| flow.nodes[i].clone()) else { return };
                let pick = match act {
                    Act::Edit => Pick::Edit,
                    Act::Beside => Pick::Beside,
                    Act::RecipeSettings => Pick::RecipeSettings,
                    Act::DatasetSettings => Pick::DatasetSettings,
                    Act::Rows => Pick::Rows,
                    _ => Pick::Columns,
                };
                self.run_pick(server, ctx, &flow, &n, pick);
            }
            Act::CopyLink => {
                let Some(n) = self.selected.map(|i| &flow.nodes[i]) else { return };
                let other = if self.instance == server.config().default_instance { String::new() } else { format!(" -instance {}", self.instance) };
                let link = format!("legato flow{other} {}/{}", self.project, n.id);
                ctx.copy_text(link.clone());
                self.toast = Some(tr(format!("Copied: {link}"), format!("Copié : {link}")));
            }
            Act::CopyColumns => {
                let Some(n) = self.selected.map(|i| &flow.nodes[i]) else { return };
                let case = server.config().sql_names;
                match self.columns.as_mut().and_then(|t| t.ready()) {
                    Some(Ok(index)) => match inspector::column_list(index, n, &case) {
                        Some((names, count)) => self.copy_columns(ctx, &names, count),
                        None => self.toast = Some(tr(format!("The schema of {} is unknown: nothing to copy.", n.name), format!("Le schéma de {} est inconnu : rien à copier.", n.name))),
                    },
                    _ => self.toast = Some(tr("Reading the schemas…", "Lecture des schémas…").into()),
                }
            }
            Act::LightCode(query, found, matched) => {
                // Named the instance's way, PROJECTKEY.name, where a project's
                // own flow names its objects without the prefix.
                let has = |id: &str| flow.nodes.iter().any(|n| n.id == id);
                let hits: HashSet<String> = found
                    .iter()
                    .filter_map(|(r, project, name)| if has(r) { Some(r.clone()) } else { (*project == self.project && has(name)).then(|| name.clone()) })
                    .collect();
                self.filter = Some(format!("« {query} » · {} {}", hits.len(), tr("objects", "objets")));
                if hits.len() < matched {
                    // The rest are in projects this flow does not hold.
                    self.toast = Some(tr(format!("{} lit here of {matched} in the instance — the instance view shows them all.", hits.len()), format!("{} allumées ici sur {matched} dans l'instance — la vue instance les montre toutes.", hits.len())));
                }
                self.lineage = Some(hits);
                self.frame_lit(&flow);
            }
            Act::Select(id) => {
                let i = flow.nodes.iter().position(|n| n.id == id);
                self.select(i);
                // At full size at least.
                if let (Some(i), Some(v)) = (i, self.view) {
                    self.center_on(i, v.zoom.clamp(1.0, MAX_ZOOM));
                }
            }
            // A selection of several arms first, whatever the mode.
            Act::Build(mode) => {
                if let Some(m) = &mut self.multi {
                    if let Some(super::multi::Ask::Build(mode, objects)) = m.press_build(mode, &flow, ctx.input(|i| i.time)) {
                        self.asks.push(Ask::Build { objects, mode });
                    }
                } else if let Some(i) = self.selected {
                    self.run_build(server, &flow.nodes[i], mode);
                } else {
                    self.toast = Some(tr("Select an object to build.", "Sélectionnez un objet à construire.").into());
                }
            }
            // Armed where its button is, run on a
            // second press.
            Act::ForcedBuild => {
                use crate::dss::build::BuildMode;
                let now = ctx.input(|i| i.time);
                if let Some(m) = &mut self.multi {
                    if let Some(super::multi::Ask::Build(mode, objects)) = m.press_build(BuildMode::All, &flow, now) {
                        self.asks.push(Ask::Build { objects, mode });
                    }
                    return;
                }
                let Some(i) = self.selected else {
                    self.toast = Some(tr("Select an object to build.", "Sélectionnez un objet à construire.").into());
                    return;
                };
                let n = &flow.nodes[i];
                if let Some(why) = buildability(server, &self.instance, n) {
                    self.toast = Some(why);
                    return;
                }
                // The button has to be on screen for the armed state to mean
                // anything: the panels over the inspector go.
                if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
                    self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
                    return;
                }
                self.gone = self.editor.take().or(self.gone.take());
                self.gone_ds = self.dataset.take().or(self.gone_ds.take());
                self.gone_vars = self.vars.take().or(self.gone_vars.take());
                self.docs_open = false;
                if self.armed_at.is_some() {
                    self.run_build(server, &flow.nodes[i], BuildMode::All);
                } else {
                    self.armed_at = Some(now);
                    self.toast = Some(tr(format!("Alt+B again to rebuild all upstream of {}", n.name), format!("Alt+B à nouveau pour tout reconstruire en amont de {}", n.name)));
                }
            }
            Act::Zone => match &mut self.multi {
                Some(m) => m.focus_zone(),
                None => self.zone_edit.menu = true,
            },
            Act::Remove => {
                if let Some(m) = &self.multi {
                    let local = m.ids.iter().filter(|id| flow.nodes.iter().any(|n| &n.id == *id && n.foreign.is_empty())).cloned().collect();
                    self.open_removal(server, ctx, local);
                } else if let Some(i) = self.selected {
                    // The panels of the seat make way.
                    if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
                        self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
                        return;
                    }
                    self.gone = self.editor.take().or(self.gone.take());
                    self.compose = None;
                    self.open_removal(server, ctx, vec![flow.nodes[i].id.clone()]);
                } else {
                    self.toast = Some(tr("Select an object to delete.", "Sélectionnez un objet à supprimer.").into());
                }
            }
            Act::OpenInDss => {
                if let (Some(i), Ok(c)) = (self.selected, server.client(&self.instance))
                    && let Err(e) = crate::ui::open_in_browser(&dss_url(&c.instance().url, &self.project, &flow.nodes[i]))
                {
                    crate::journal!("app: browser unreachable: {e:#}");
                }
            }
            Act::Lineage => {
                self.frame_lit(&flow);
                self.signals.push("lineage");
                if let (Some(m), Some(lit)) = (&self.multi, &self.lineage) {
                    self.toast = Some(tr(format!("{} object(s) upstream and downstream of the {} selected", lit.len() - m.ids.len(), m.ids.len()), format!("{} objet(s) en amont et en aval des {} sélectionnés", lit.len() - m.ids.len(), m.ids.len())));
                } else if let (Some(i), Some(lit)) = (self.selected, &self.lineage) {
                    self.toast = Some(tr(format!("{} object(s) upstream and downstream of {}", lit.len().saturating_sub(1), flow.nodes[i].name), format!("{} objet(s) en amont et en aval de {}", lit.len().saturating_sub(1), flow.nodes[i].name)));
                }
            }
            // What is lit — a filter, a lineage, a scenario's objects — taken
            // as the selection.
            Act::SelectLit => {
                let lit: Vec<String> = flow.nodes.iter().filter(|n| self.lineage.as_ref().is_some_and(|l| l.contains(&n.id))).map(|n| n.id.clone()).collect();
                if lit.len() < 2 {
                    self.toast = Some(tr("First light at least two objects — a filter, a lineage, a scenario.", "Allumez d'abord au moins deux objets — un filtre, un lineage, un scénario.").into());
                } else {
                    self.toast = Some(tr(format!("{} objects selected", lit.len()), format!("{} objets sélectionnés", lit.len())));
                    self.set_selection(lit);
                }
            }
            Act::ClearSelection => self.set_selection(vec![]),
            Act::Storage => {
                let datasets: Vec<String> = self.multi.as_ref().map_or(vec![], |m| m.ids.iter().filter(|id| flow.nodes.iter().any(|n| &n.id == *id && n.kind == "dataset" && n.foreign.is_empty())).cloned().collect());
                if !datasets.is_empty() {
                    self.dataset = None;
                    self.vars = None;
                    self.docs_open = false;
                    self.storage = Some(super::storage::StoragePanel::open(server, ctx, &self.instance, &self.project, datasets));
                }
            }
            Act::Rename => self.rename_selected(server),
            Act::Variables => self.open_variables(server, ctx),
            Act::Docs => self.open_docs(server),
            Act::Compose(kind) => self.open_compose(server, ctx, kind),
            // Done where the palette is at hand, once the dock is drawn.
            Act::Isolate => self.dock_ask = Some(if self.isolated.is_some() { DockAsk::LeaveIsolation } else { DockAsk::Isolate }),
            Act::Filter(q, kind) => {
                let hits = filter_nodes(&flow, &q, kind);
                self.filter = Some(format!("« {q} » · {} {}", hits.len(), tr("objects", "objets")));
                self.lineage = Some(hits);
                self.frame_lit(&flow);
            }
            Act::Column(name) => {
                let hits: HashSet<String> = match self.columns.as_mut().and_then(|t| t.ready()) {
                    Some(Ok(index)) => index
                        .datasets
                        .iter()
                        .filter(|d| d.columns.iter().any(|c| c.name.eq_ignore_ascii_case(&name)))
                        .filter_map(|d| flow.nodes.iter().find(|n| n.name == d.name).map(|n| n.id.clone()))
                        .collect(),
                    _ => HashSet::new(),
                };
                self.select(None);
                self.filter = Some(format!("{} {} · {} datasets", tr("Column", "Colonne"), super::sample::col_name(&name, &server.config().sql_names), hits.len()));
                self.lineage = Some(hits);
                self.frame_lit(&flow);
            }
            Act::Fit => self.fit(),
            Act::Reload => self.reload(server, ctx),
            Act::Scenario(id) => self.open_scenario(server, ctx, &id, vec![], 0.0),
            Act::Scenarios => self.scenarios.set_open(true, ctx.input(|i| i.time)),
            Act::Timings | Act::Changes => {
                let k = if matches!(act, Act::Timings) { 1 } else { 2 };
                if !self.views.is_open(k) {
                    self.views.press(k, server, ctx, &self.instance, &self.project);
                }
            }
            Act::Compare(against) => self.views.compare(server, ctx, &self.instance, &self.project, &against),
            Act::Console => self.console.toggle(server, ctx, &self.instance, &self.project),
            Act::Query(name) => self.console.query_table(server, ctx, &self.instance, &self.project, &name),
        }
    }

    /// The list under the bar, from the island at `island`: what a click in
    /// it asks, and a press outside it, which puts it away.
    pub fn scenarios_ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, island: Rect, items: &[kit::Item], full: Rect) {
        let (asked, outside) = self.scenarios.ui(ui, p, island, items, full, self.seat.map(|s| s.1));
        if outside {
            self.scenarios.set_open(false, ui.input(|i| i.time));
        }
        if let Some(a) = asked {
            self.scenario_ask(server, ui.ctx(), a);
        }
    }

    /// « Durations » and « Changes » under the bar, and what a click in
    /// them asks.
    pub fn views_ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, island: Rect, items: &[kit::Item], full: Rect) {
        use super::views::Ask;
        let ctx = ui.ctx().clone();
        let (asked, picked) = self.views.ui(ui, p, island, items, full);
        if let Some(against) = picked {
            self.views.compare(server, &ctx, &self.instance, &self.project, &against);
        }
        let Some(a) = asked else { return };
        let at = |id: &str| self.flow.as_ref().and_then(|f| f.nodes.iter().position(|n| n.id == id));
        match a {
            Ask::Pick(r) => {
                if let (Some(i), Some(v)) = (at(&r), self.view) {
                    self.select(Some(i));
                    self.center_on(i, v.zoom);
                }
            }
            // The chain lit as a lineage is: a route through the project.
            Ask::Critical(chain) => {
                self.select(None);
                self.filter = Some(tr(format!("Longest path · {} objects", chain.len()), format!("Chemin le plus long · {} objets", chain.len())));
                self.lineage = Some(chain.into_iter().collect());
                self.scen_lit = false;
            }
            Ask::History(r) => {
                let Some(i) = at(&r) else { return };
                self.select(Some(i));
                let n = self.flow.as_ref().unwrap().nodes[i].clone();
                // History is the third view of both panels.
                if n.kind == "recipe" {
                    let mut ed = super::editor::Editor::open(server, &ctx, &self.instance, &self.project, &n.id);
                    ed.open_on = Some(2);
                    self.editor = Some(ed);
                } else {
                    let name = n.id.strip_prefix(&format!("{}.", self.project)).unwrap_or(&n.id).to_string();
                    let mut ds = super::dataset::Dataset::open(server, &ctx, &self.instance, &self.project, &name, &n.sub_type);
                    ds.open_on = Some(2);
                    self.dataset = Some(ds);
                }
            }
            Ask::Scenario { id, history } => {
                self.open_scenario(server, &ctx, &id, vec![], 0.0);
                if history {
                    self.scenario = self.scenario.take().map(|s| s.on_history());
                }
            }
            Ask::ScenarioDiff { id, against } => {
                self.open_scenario(server, &ctx, &id, vec![], 0.0);
                self.scenario = self.scenario.take().map(|s| s.on_diff(&against));
            }
        }
    }

    fn scenario_ask(&mut self, server: &Server, ctx: &egui::Context, a: super::scenarios::Ask) {
        use super::scenarios::{Ask, Lit};
        match a {
            // Open *then* light: lighting frames the flow, and framing before
            // the seat is there put half of it behind the panel.
            Ask::Open { id, light } => {
                self.open_scenario(server, ctx, &id, vec![], 0.0);
                let found = self.scenarios.list().and_then(|l| l.as_ref().ok()).and_then(|l| l.scenarios.iter().find(|s| s.id == id)).map(|s| (if s.name.is_empty() { id.clone() } else { s.name.clone() }, s.builds.clone()));
                if light && let Some((name, refs)) = found {
                    self.light(Lit::Scenario(name), refs);
                }
            }
            Ask::Light(lit, refs) => self.light(lit, refs),
            Ask::Coverage(on) => self.paint_coverage(on),
            Ask::Close => self.close_scenario(),
            Ask::Follow(id) => {
                let trail = match &mut self.scenario {
                    Some(sc) => {
                        let mut t = std::mem::take(&mut sc.trail);
                        t.push((sc.id.clone(), sc.name(), sc.scroll));
                        t
                    }
                    None => vec![],
                };
                self.open_scenario(server, ctx, &id, trail, 0.0);
            }
            Ask::Back => {
                let Some(sc) = &mut self.scenario else { return };
                let mut trail = std::mem::take(&mut sc.trail);
                if let Some((id, _, scroll)) = trail.pop() {
                    self.open_scenario(server, ctx, &id, trail, scroll);
                }
            }
            Ask::OpenInDss => {
                if let (Some(sc), Ok(c)) = (&self.scenario, server.client(&self.instance))
                    && let Err(e) = crate::ui::open_in_browser(&super::scenarios::dss_url(&c.instance().url, &self.project, &sc.id))
                {
                    crate::journal!("app: browser unreachable: {e:#}");
                }
            }
            Ask::Map(id) => self.scenarios.open_map(&id, ctx.input(|i| i.time)),
        }
    }

    /// The scenario in the seat, in the place of whatever
    /// held it — the flow's selection included.
    fn open_scenario(&mut self, server: &Server, ctx: &egui::Context, id: &str, trail: Vec<(String, String, f32)>, scroll: f32) {
        if let Some(ed) = &mut self.editor {
            if ed.dirty() {
                ed.ask_leave(ctx, true);
                return;
            }
            self.gone = self.editor.take();
        }
        self.gone_ds = self.dataset.take().or(self.gone_ds.take());
        self.gone_rm = self.removal.take();
        self.select(None);
        self.gone_scen = self.scenario.take();
        self.opened += 1;
        self.scenario = Some(super::scenarios::Scenario::open(server, ctx, &self.instance, &self.project, id, trail, scroll));
    }

    /// The scenario closed, and what it lit with it.
    fn close_scenario(&mut self) {
        self.gone_scen = self.scenario.take();
        if std::mem::take(&mut self.scen_lit) {
            self.filter = None;
            self.lineage = None;
        }
    }

    /// What a scenario, one of its steps or the coverage
    /// names, lit like a lineage; what is in another project is said.
    fn light(&mut self, lit: super::scenarios::Lit, refs: Vec<String>) {
        use super::scenarios::Lit;
        let Some(flow) = self.flow.clone() else { return };
        let hits: HashSet<String> = refs.iter().filter(|r| flow.nodes.iter().any(|n| &n.id == *r)).cloned().collect();
        let n = hits.len();
        let objets = format!("{n} {}{}", tr("object", "objet"), if n > 1 { "s" } else { "" });
        if n < refs.len() {
            self.toast = Some(tr(format!("{n} lit here of {}: the rest is in other projects.", refs.len()), format!("{n} allumés ici sur {} : le reste est dans d'autres projets.", refs.len())));
        }
        // The selection steps aside: the lens says what is lit.
        self.select(None);
        self.filter = Some(match lit {
            Lit::Orphans => format!("{} · {objets}", tr("No scenario", "Aucun scénario")),
            Lit::Step(name) => format!("{name} · {objets}"),
            Lit::Scenario(name) => format!("{} {name} · {objets}", tr("Scenario", "Scénario")),
        });
        // Nothing to light is no lens on the cards.
        self.lineage = (!hits.is_empty()).then_some(hits);
        self.scen_lit = true;
        self.frame_next = true;
    }

    /// Green for what an active scenario builds, amber for
    /// what nothing does while a recipe writes it.
    fn paint_coverage(&mut self, on: bool) {
        self.scenarios.painting = on;
        self.coverage = None;
        if !on {
            return;
        }
        if let Some(Ok(l)) = self.scenarios.list() {
            let mut states: HashMap<String, bool> = l.coverage.by_object.keys().map(|r| (r.clone(), true)).collect();
            states.extend(l.coverage.orphans.iter().map(|r| (r.clone(), false)));
            self.coverage = Some(states);
        }
    }

    /// The right-click's menu on screen, and the entry picked run.
    fn menu_ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, flow: &FlowResponse, zone_mode: bool) {
        let Some((at, node, zone)) = self.menu.as_ref().map(|m| (m.at, m.node, m.zone)) else { return };
        let (entries, picks): (Vec<kit::Entry>, Vec<_>) = self.menu_items(server, flow, node, zone, zone_mode).into_iter().unzip();
        let Some(picked) = kit::menu(ui, p, ui.scope_id().with("flow-menu"), at, &entries) else { return };
        self.menu = None;
        let Some((on, pick)) = picked.and_then(|i| picks.into_iter().nth(i)).flatten() else { return };
        // An entry about the object selects its card first — only those.
        if on && node.is_some() && self.selected != node {
            self.select(node);
        }
        let ctx = ui.ctx().clone();
        let Some(n) = node.map(|i| flow.nodes[i].clone()) else {
            match pick {
                Pick::Act(a) => self.act(a, server, &ctx),
                Pick::OpenZone(z) => self.open_zone(&flow.zones[z]),
                Pick::EditZone(z) => self.open_zone_panel(flow, std::slice::from_ref(&flow.zones[z].id), true),
                Pick::SelectZone(z) => self.set_selection(super::zone::members(flow, &flow.zones[z].id).map(|n| n.id.clone()).collect()),
                _ => {}
            }
            return;
        };
        self.run_pick(server, &ctx, flow, &n, pick);
    }

    /// An entry about object `n` carried out: the menu's, and the keys that
    /// do what it does.
    fn run_pick(&mut self, server: &Server, ctx: &egui::Context, flow: &FlowResponse, n: &crate::ui::flow::FlowNode, pick: Pick) {
        let ctx = ctx.clone();
        // A panel opened over the editor would close it: not over code
        // that is not saved yet.
        let seat = matches!(pick, Pick::Edit | Pick::RecipeSettings | Pick::DatasetSettings | Pick::Rows);
        if seat && self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
            self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
            return;
        }
        match pick {
            Pick::Act(a) => self.act(a, server, &ctx),
            Pick::Edit | Pick::RecipeSettings => {
                let mut ed = super::editor::Editor::open(server, &ctx, &self.instance, &self.project, &n.id);
                ed.open_on = matches!(pick, Pick::RecipeSettings).then_some(1);
                self.dataset = None;
                self.vars = None;
                self.docs_open = false;
                self.editor = Some(ed);
            }
            Pick::DatasetSettings | Pick::Rows => {
                let project = if n.foreign.is_empty() { self.project.clone() } else { n.foreign.clone() };
                let name = n.id.strip_prefix(&format!("{project}.")).unwrap_or(&n.id).to_string();
                let mut ds = super::dataset::Dataset::open(server, &ctx, &self.instance, &project, &name, &n.sub_type);
                ds.open_on = matches!(pick, Pick::Rows).then_some(1);
                self.editor = None;
                self.vars = None;
                self.docs_open = false;
                self.dataset = Some(ds);
            }
            Pick::Beside => self.open_beside(server, &ctx, &n.id, &n.sub_type, &n.foreign),
            Pick::Columns => self.open_columns(server, &ctx, Some(n.id.clone())),
            Pick::Arm => self.armed_at = Some(ctx.input(|i| i.time)),
            Pick::OpenZone(z) => self.open_zone(&flow.zones[z]),
            Pick::EditZone(z) => self.open_zone_panel(flow, std::slice::from_ref(&flow.zones[z].id), true),
            Pick::SelectZone(_) => {}
        }
    }

    /// What can be done to the object, the zone or the canvas
    /// under the pointer, each entry with what it does and whether it acts
    /// on the selection.
    fn menu_items(&mut self, server: &Server, flow: &FlowResponse, node: Option<usize>, zone: Option<usize>, zone_mode: bool) -> Vec<(kit::Entry, Option<(bool, Pick)>)> {
        use kit::Entry;
        let item = |label: &str, hint: &str| Entry::Item { label: label.into(), hint: hint.into(), disabled: false };
        let new_ones = |out: &mut Vec<(Entry, Option<(bool, Pick)>)>| {
            out.push((item(tr("New script", "Nouveau script"), "N"), Some((false, Pick::Act(Act::Compose("recipe"))))));
            out.push((item(tr("New dataset", "Nouveau dataset"), "⇧N"), Some((false, Pick::Act(Act::Compose("dataset"))))));
        };
        let mut out: Vec<(Entry, Option<(bool, Pick)>)> = vec![];
        // On a card of the selection of several, the menu is about the
        // selection: the card is how it was reached.
        if let (Some(i), Some(m)) = (node, &self.multi)
            && m.ids.contains(&flow.nodes[i].id)
        {
            let n = m.ids.len();
            let datasets = m.ids.iter().filter(|id| flow.nodes.iter().any(|x| &x.id == *id && x.kind == "dataset" && x.foreign.is_empty())).count();
            out.push((Entry::Head(tr(format!("{n} objects selected"), format!("{n} objets sélectionnés"))), None));
            if datasets > 0 {
                let label = if datasets > 1 { tr(format!("New script on these {datasets} datasets"), format!("Nouveau script sur ces {datasets} datasets")) } else { tr("New script on this dataset", "Nouveau script sur ce dataset").into() };
                out.push((item(&label, "N"), Some((false, Pick::Act(Act::Compose("recipe"))))));
            }
            out.push((item(tr("Build what is missing…", "Construire ce qui manque…"), "⇧B"), Some((false, Pick::Act(Act::Build(crate::dss::build::BuildMode::Missing))))));
            out.push((item(tr("Change zone…", "Changer de zone…"), ""), Some((false, Pick::Act(Act::Zone)))));
            out.push((item(tr("Clear the selection", "Vider la sélection"), tr("Esc", "Échap")), Some((false, Pick::Act(Act::ClearSelection)))));
            out.push((Entry::Sep, None));
            out.push((Entry::Danger { label: tr(format!("Delete the {n}…"), format!("Supprimer les {n}…")), hint: tr("Del", "Suppr").into() }, Some((false, Pick::Act(Act::Remove)))));
            return out;
        }
        if let Some(i) = node {
            let n = &flow.nodes[i];
            let local = n.foreign.is_empty();
            let read_only = server.client(&self.instance).ok().and_then(|c| crate::ui::flow::unbuildable(c.instance())).is_some();
            let can_build = !read_only && local && matches!(n.kind.as_str(), "recipe" | "dataset" | "managed_folder" | "saved_model" | "model_evaluation_store");
            let build = |label: &str, hint: &str| Entry::Item { label: label.into(), hint: hint.into(), disabled: !can_build };
            out.push((Entry::Head(n.name.clone()), None));
            out.push((item(tr("Frame the lineage", "Cadrer le lineage"), "L"), Some((true, Pick::Act(Act::Lineage)))));
            out.push((item(tr("Isolate the lineage", "Isoler le lineage"), "I"), Some((true, Pick::Act(Act::Isolate)))));
            if n.kind == "dataset" && local {
                out.push((item(tr("Column lineage", "Lineage des colonnes"), "⇧L"), Some((true, Pick::Columns))));
            }
            out.push((Entry::Sep, None));
            out.push((build(tr("Build this object", "Construire cet objet"), "B"), Some((true, Pick::Act(Act::Build(crate::dss::build::BuildMode::Only))))));
            out.push((build(tr("Build what is missing", "Construire ce qui manque"), "⇧B"), Some((true, Pick::Act(Act::Build(crate::dss::build::BuildMode::Missing))))));
            out.push((build(tr("Rebuild all upstream…", "Tout reconstruire en amont…"), "⌥B"), Some((true, Pick::Arm))));
            out.push((Entry::Sep, None));
            if n.kind == "recipe" {
                out.push((item(tr("Edit the code", "Éditer le code"), "E"), Some((true, Pick::Edit))));
                out.push((item(tr("Open beside", "Ouvrir à côté"), "⇧E"), Some((false, Pick::Beside))));
                out.push((item(tr("Script settings", "Réglages du script"), "S"), Some((true, Pick::RecipeSettings))));
            }
            if n.kind == "dataset" && local {
                out.push((item(tr("Dataset settings", "Réglages du dataset"), "S"), Some((true, Pick::DatasetSettings))));
                out.push((item(tr("First rows", "Premières lignes"), "D"), Some((true, Pick::Rows))));
                if n.sub_type == "Snowflake" {
                    out.push((item(tr("Query…", "Interroger…"), "⇧Q"), Some((false, Pick::Act(Act::Query(n.name.clone()))))));
                }
                out.push((item(tr("New script from here", "Nouveau script à partir d'ici"), "N"), Some((true, Pick::Act(Act::Compose("recipe"))))));
            }
            if local && (n.kind == "recipe" || n.kind == "dataset") {
                out.push((item(tr("Rename…", "Renommer…"), "F2"), Some((true, Pick::Act(Act::Rename)))));
            }
            if local {
                out.push((item(tr("Change zone…", "Changer de zone…"), ""), Some((true, Pick::Act(Act::Zone)))));
            }
            // One entry, not a list: the panel shows the others.
            let first = self.scenarios.list().and_then(|l| l.as_ref().ok()).and_then(|l| l.coverage.by_object.get(&n.id)).and_then(|v| v.first().cloned());
            if let Some(id) = first {
                out.push((item(&tr(format!("See scenario {id}"), format!("Voir le scénario {id}")), ""), Some((false, Pick::Act(Act::Scenario(id))))));
            }
            if local {
                out.push((Entry::Sep, None));
                out.push((Entry::Danger { label: tr("Delete…", "Supprimer…").into(), hint: tr("Del", "Suppr").into() }, Some((true, Pick::Act(Act::Remove)))));
            }
        } else if let Some(z) = zone {
            let zone = &flow.zones[z];
            out.push((Entry::Head(if zone.name.is_empty() { tr("Default zone", "Zone par défaut").into() } else { zone.name.clone() }), None));
            out.push((Entry::Item { label: tr("Edit the zone…", "Modifier la zone…").into(), hint: String::new(), disabled: zone.id.is_empty() }, Some((false, Pick::EditZone(z)))));
            out.push((item(tr("Select its objects", "Sélectionner ses objets"), ""), Some((false, Pick::SelectZone(z)))));
            out.push((item(tr("Open the zone", "Ouvrir la zone"), ""), Some((false, Pick::OpenZone(z)))));
            out.push((item(tr("See the whole project", "Voir tout le projet"), "F"), Some((false, Pick::Act(Act::Fit)))));
            if !zone_mode {
                out.push((Entry::Sep, None));
                new_ones(&mut out);
            }
        } else {
            new_ones(&mut out);
            out.push((Entry::Sep, None));
            out.push((item(tr("Fit the view", "Ajuster la vue"), "F"), Some((false, Pick::Act(Act::Fit)))));
            out.push((item(tr("Refresh the flow", "Rafraîchir le flow"), "R"), Some((false, Pick::Act(Act::Reload)))));
            out.push((item(tr("Project variables", "Variables du projet"), "V"), Some((false, Pick::Act(Act::Variables)))));
            out.push((item(tr("Project documentation", "Documentation du projet"), ""), Some((false, Pick::Act(Act::Docs)))));
        }
        out
    }

    /// The zone's box framed with 64 px around it, no closer
    /// than where the map gives way to the flow.
    fn open_zone(&mut self, z: &crate::layout::ZoneBox) {
        let room = self.usable;
        let zoom = ((room.width() - 128.0) / z.w as f32).min((room.height() - 128.0) / z.h as f32).clamp(canvas::ZONE_MAP + canvas::FADE, MAX_ZOOM);
        let center = vec2((z.x + z.w / 2.0) as f32, (z.y + z.h / 2.0) as f32) * zoom;
        self.go_to(View { offset: room.center().to_vec2() - center, zoom });
    }

    /// The variables in the seat, the panel there
    /// closed — but not over code that is not saved yet.
    fn open_variables(&mut self, server: &Server, ctx: &egui::Context) {
        if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
            self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
            return;
        }
        self.editor = None;
        self.dataset = None;
        if self.scenario.is_some() {
            self.close_scenario();
        }
        self.close_zone();
        self.docs_open = false;
        self.vars = Some(super::variables::Variables::open(server, ctx, &self.instance, &self.project));
    }

    /// The export of the documentation in the seat, the
    /// panel there closed — but not over code that is not saved yet.
    fn open_docs(&mut self, server: &Server) {
        if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
            self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
            return;
        }
        self.editor = None;
        self.dataset = None;
        self.vars = None;
        self.compose = None;
        self.gone_rm = self.removal.take();
        self.gone_st = self.storage.take();
        if self.scenario.is_some() {
            self.close_scenario();
        }
        self.close_zone();
        self.docs.get_or_insert_with(|| super::docs::Docs::new(server, &self.project));
        self.docs_open = true;
    }

    /// `compose`: the composer in the seat, on the selection, the other
    /// panels closed — but not over code that is not saved yet.
    fn open_compose(&mut self, server: &Server, ctx: &egui::Context, kind: &'static str) {
        let Some(flow) = self.flow.clone() else { return };
        if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
            self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
            return;
        }
        self.editor = None;
        self.dataset = None;
        self.vars = None;
        self.docs_open = false;
        if self.scenario.is_some() {
            self.close_scenario();
        }
        self.close_zone();
        // A selection of several composes from all its datasets at once.
        let ids = self.current_selection();
        let from: Vec<_> = ids.iter().filter_map(|id| flow.nodes.iter().find(|n| &n.id == id)).collect();
        self.compose = Some(super::compose::Compose::open(server, ctx, &self.instance, &flow, kind, &from));
    }

    /// The proposal and what it reads brought into view, 80 px
    /// in, no closer than 1:1 or the zoom on screen — and nothing moves when
    /// it is all in sight already.
    fn frame_ghosts(&mut self, a: [f64; 4]) {
        let (room, Some(v)) = (self.usable.shrink(80.0), self.view) else { return };
        let (w, h) = ((a[2] - a[0]) as f32, (a[3] - a[1]) as f32);
        let zoom = (room.width() / w).min(room.height() / h).min(v.zoom.max(1.0)).clamp(MIN_ZOOM, MAX_ZOOM);
        if room.contains(v.to_screen(a[0], a[1])) && room.contains(v.to_screen(a[2], a[3])) && zoom <= v.zoom {
            return;
        }
        self.go_to(View { offset: room.center().to_vec2() - vec2(a[0] as f32 + w / 2.0, a[1] as f32 + h / 2.0) * zoom, zoom });
    }

    /// `renamable`: an object of this project, a recipe or a dataset, on an
    /// instance that may be written, outside an isolation.
    fn renamable(&self, server: &Server, n: &crate::ui::flow::FlowNode) -> bool {
        n.foreign.is_empty() && (n.kind == "recipe" || n.kind == "dataset") && self.isolated.is_none() && server.client(&self.instance).is_ok_and(|c| c.instance().writable())
    }

    /// The editor's title, the dataset panel's, else the
    /// inspector's — or why it cannot be.
    fn rename_selected(&mut self, server: &Server) {
        if let Some(ed) = &mut self.editor {
            return ed.start_rename();
        }
        if let Some(ds) = &mut self.dataset {
            return ds.start_rename();
        }
        let Some(n) = self.selected.and_then(|i| self.flow.as_ref().map(|f| f.nodes[i].clone())) else { return };
        if !self.renamable(server, &n) {
            self.toast = Some(if n.foreign.is_empty() { tr(format!("{} cannot be renamed here.", n.name), format!("{} ne peut pas être renommé ici.", n.name)) } else { tr(format!("{} belongs to project {}: rename it from there.", n.name, n.foreign), format!("{} appartient au projet {} : à renommer depuis là.", n.name, n.foreign)) });
            return;
        }
        if self.insp_rename.is_none() {
            self.insp_rename = Some((n.name.clone(), true));
        }
    }

    /// The field over the header of the lane being renamed.
    /// Enter or leaving it keeps what is typed, Escape gives up, and an empty
    /// name gives the lane back its default; the flow is laid out again,
    /// since a lane is as wide as its name.
    fn lane_field(&mut self, ui: &mut egui::Ui, p: &Palette, server: &Server, flow: &FlowResponse) {
        let Some((i, text, first)) = &mut self.lane_edit else { return };
        let (Some(lane), Some(head)) = (flow.lanes.get(*i), canvas::lane_hit(ui.ctx(), *i)) else {
            self.lane_edit = None;
            return;
        };
        let id = ui.make_persistent_id("lane-input");
        // Once the double-click that opened it is over: the field would give
        // its focus back to that click's release.
        if *first && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            *first = false;
            ui.memory_mut(|m| m.request_focus(id));
        }
        // 260 by 28 at the name's place, in the header's mono.
        let r = Rect::from_min_size(pos2(head.left() + 14.0 - 6.0, head.top()), vec2(260.0, 28.0));
        let default = canvas::lane_label(&HashMap::new(), &lane.name, lane.index, &lane.color);
        let painter = ui.painter().clone();
        let resp = kit::input(ui, &painter, p, r, id, text, &default, super::theme::mono(canvas::LANE_FONT, 500), vec2(9.0, 0.0), true, None);
        if !resp.lost_focus() {
            return;
        }
        let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
        let name = text.trim().to_string();
        self.lane_edit = None;
        let color = lane.color.to_lowercase();
        if !keep || self.lane_names.get(&color).map_or(name.is_empty(), |given| *given == name) {
            return;
        }
        let key = format!("lane:{}/{}/{color}", self.instance, self.project);
        if let Err(e) = server.prefs.set(&key, (!name.is_empty()).then(|| name.clone())) {
            crate::journal!("ui: keeping lane name {key:?}: {e:#}");
        }
        if name.is_empty() {
            self.lane_names.remove(&color);
        } else {
            self.lane_names.insert(color, name);
        }
        self.read = read(server, ui.ctx(), &self.instance, &self.project, false);
    }

    /// What is lit, framed with 80 px around it.
    fn frame_lit(&mut self, flow: &FlowResponse) {
        let Some(lit) = &self.lineage else { return };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for n in flow.nodes.iter().filter(|n| lit.contains(&n.id)) {
            x0 = x0.min(n.x);
            y0 = y0.min(n.y);
            x1 = x1.max(n.x + n.w);
            y1 = y1.max(n.y + n.h);
        }
        let (w, h) = ((x1 - x0) as f32, (y1 - y0) as f32);
        if !(w > 0.0 && h > 0.0) {
            return;
        }
        let room = self.usable;
        let zoom = ((room.width() - 160.0) / w).min((room.height() - 160.0) / h).clamp(MIN_ZOOM, MAX_ZOOM);
        let center = vec2(x0 as f32 + w / 2.0, y0 as f32 + h / 2.0) * zoom;
        self.go_to(View { offset: room.center().to_vec2() - center, zoom });
    }

    /// Selecting an object asks what it depends on and what depends on it,
    /// both ways, for as long as it stays selected.
    /// The dataset asked for, the one
    /// selected, or — from a recipe, selected or in the editor — what it
    /// writes, whose lineage reaches back through it to its inputs.
    fn open_columns(&mut self, server: &Server, ctx: &egui::Context, dataset: Option<String>) {
        let Some(flow) = self.flow.clone() else { return };
        let by_id = |id: &str| flow.nodes.iter().find(|n| n.id == id);
        let mut node = match &dataset {
            Some(id) => by_id(id),
            None => self.selected.map(|i| &flow.nodes[i]),
        };
        if dataset.is_none()
            && node.is_none_or(|n| n.kind != "dataset")
            && let Some(ed) = &self.editor
        {
            node = by_id(&ed.name).or(node);
        }
        if let Some(n) = node.filter(|n| n.kind == "recipe") {
            let outputs: Vec<_> = flow.edges.iter().filter(|e| e.from == n.id).filter_map(|e| by_id(&e.to)).filter(|o| o.kind == "dataset").collect();
            match outputs.len() {
                0 => {
                    self.toast = Some(tr(format!("{} writes no dataset of this project: no columns to follow.", n.name), format!("{} n'écrit aucun dataset de ce projet : pas de colonnes à suivre.", n.name)));
                    return;
                }
                1 => {}
                k => self.toast = Some(tr(format!("{} writes {k} datasets: columns of {}.", n.name, outputs[0].name), format!("{} écrit {k} datasets : colonnes de {}.", n.name, outputs[0].name))),
            }
            node = Some(outputs[0]);
        }
        let Some(n) = node.filter(|n| n.kind == "dataset") else {
            self.toast = Some(tr("Select a dataset to see its columns.", "Sélectionnez un dataset pour en voir les colonnes.").into());
            return;
        };
        if !n.foreign.is_empty() {
            self.toast = Some(tr(format!("{} belongs to project {}: its columns are read from that project.", n.name, n.foreign), format!("{} appartient au projet {} : ses colonnes se lisent depuis ce projet-là.", n.name, n.foreign)));
            return;
        }
        let (s, i, p, d) = (server.clone(), self.instance.clone(), self.project.clone(), n.id.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.column_lineage(&client, &p, &d).await.map_err(|e| format!("{e:#}"))
        });
        self.col_read = Some((n.id.clone(), task));
        self.col_track = Some((format!("{} {}", tr("Columns of", "Colonnes de"), n.name), None));
    }

    /// The lineage read: said when there is nothing to draw, drawn otherwise
    /// — from the flow the first time, from the lineage before after that.
    fn poll_columns(&mut self, server: &Server, ctx: &egui::Context, usable: Rect) {
        let Some((dataset, task)) = &mut self.col_read else { return };
        let Some(got) = task.ready() else { return };
        let (dataset, got) = (dataset.clone(), std::mem::replace(got, Err(String::new())));
        self.col_read = None;
        let data = match got {
            Ok(Ok(d)) => d,
            Ok(Err(why)) | Err(why) => {
                if let Some(t) = &mut self.col_track {
                    t.1 = Some(Err(why.clone()));
                }
                self.toast = Some(why);
                return;
            }
        };
        if let Some(t) = &mut self.col_track {
            t.1 = Some(Ok(()));
        }
        // Nothing to start from — no declared schema — is said, not drawn as
        // a table with no rows.
        if !data.reason.is_empty() && data.links.is_empty() {
            self.toast = Some(data.reason.clone());
            return;
        }
        if !data.partial.is_empty() {
            self.toast = Some(data.partial.clone());
        }
        let case = server.config().sql_names;
        match &mut self.col_lineage {
            Some(c) if !c.closing() => c.update(ctx, data, &dataset, usable),
            _ => {
                let (Some(view), Some(flow)) = (self.view, &self.flow) else { return };
                self.col_lineage = Some(super::columns::Columns::open(ctx, data, &dataset, view, cards(flow, view), usable, &case));
            }
        }
    }

    /// Every table back into its card.
    fn leave_columns(&mut self, ctx: &egui::Context) {
        let (Some(c), Some(view), Some(flow)) = (&mut self.col_lineage, self.view, &self.flow) else { return };
        if !c.closing() {
            c.close(ctx, view, cards(flow, view));
        }
    }

    /// A recipe of this flow, or of the project it is from.
    fn open_beside(&mut self, server: &Server, ctx: &egui::Context, id: &str, kind: &str, foreign: &str) {
        let project = if foreign.is_empty() { self.project.clone() } else { foreign.to_string() };
        let name = id.strip_prefix(&format!("{project}.")).unwrap_or(id);
        let was = self.reference.take();
        self.reference = Some(super::reference::Reference::open(server, ctx, &self.instance, &project, name, kind, was));
    }

    /// The recipe beside into the editor, and what the
    /// editor had beside in its place; unsaved code is asked about first,
    /// unless `asked` already.
    fn swap(&mut self, server: &Server, ctx: &egui::Context, asked: bool) {
        let Some(r) = &self.reference else { return };
        let node = (r.instance == self.instance && r.project == self.project)
            .then(|| self.flow.as_ref().and_then(|f| f.nodes.iter().find(|n| n.id == r.name && n.kind == "recipe").cloned()))
            .flatten();
        let Some(node) = node else {
            self.toast = Some(tr(format!("{} is not in the flow shown: open its project to edit it.", r.name), format!("{} n'est pas dans le flow affiché : ouvrez son projet pour l'éditer.", r.name)));
            return;
        };
        if let Some(ed) = &mut self.editor
            && ed.dirty()
            && !asked
        {
            ed.ask_leave(ctx, true);
            self.swap_after_leave = true;
            return;
        }
        match self.editor.take() {
            Some(ed) if ed.name != node.id => {
                let kind = ed.recipe_type().to_string();
                self.open_beside(server, ctx, &ed.name, &kind, "");
            }
            Some(_) => {}
            None => self.reference = None,
        }
        self.editor = Some(super::editor::Editor::open(server, ctx, &self.instance, &self.project, &node.id));
    }

    /// Object `i` in the middle of what the inspector it opens
    /// leaves of the window, at `zoom`.
    fn center_on(&mut self, i: usize, zoom: f32) {
        let Some(flow) = &self.flow else { return };
        let n = &flow.nodes[i];
        self.center_box((n.x, n.y, n.w, n.h), zoom);
    }

    /// Centring on any box of the flow: a proxy, a zone.
    fn center_box(&mut self, (x, y, w, h): (f64, f64, f64, f64), zoom: f32) {
        let mut room = Rect::from_min_max(pos2(self.full.left(), self.full.top() + TOPBAR_H), self.full.max);
        room.set_right(inspector::rect(self.full).left() - 10.0);
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let at = vec2((x + w / 2.0) as f32, (y + h / 2.0) as f32) * zoom;
        self.go_to(View { offset: room.center().to_vec2() - at, zoom });
    }

    /// A new flow with `morph`: `f` in place of the flow on screen, settling
    /// from it — from where its cards are, mid-way through a settle too.
    fn adopt(&mut self, ctx: &egui::Context, p: &Palette, f: Arc<FlowResponse>) {
        if let (Some(old), Some(cam)) = (&self.flow, self.painted) {
            let (before, fades) = match &self.settle {
                Some(s) => (&s.flow, Some(&s.fades)),
                None => (&**old, None),
            };
            let now = ctx.input(|i| i.time);
            // No tween under reduced motion (`this.motion` in setData).
            self.settle = if kit::still() { None } else { super::settle::Settle::new(ctx, p, before, fades, cam, &f, now, self.job_view.is_none()) };
            ctx.request_repaint();
        }
        self.labels = canvas::labels(ctx, &f, p, self.job_view.is_none());
        self.labelled_dark = p.dark;
        self.flow = Some(f);
    }

    /// `anchor`: the object being looked at — the selection, or whatever is
    /// nearest the middle — where it is on screen, at the scale it is read at.
    fn anchor(&self) -> Option<(String, egui::Pos2, f32)> {
        let flow = self.settle.as_ref().map(|s| &s.flow).or(self.flow.as_deref())?;
        let view = self.painted?;
        let centre = |n: &crate::ui::flow::FlowNode| view.to_screen(n.x + n.w / 2.0, n.y + n.h / 2.0);
        let mid = self.usable.center();
        let first = self.multi.as_ref().and_then(|m| m.ids.first()).and_then(|id| flow.nodes.iter().position(|n| &n.id == id));
        let n = match self.selected.or(first) {
            Some(i) => flow.nodes.get(i)?,
            None => flow.nodes.iter().min_by(|a, b| centre(a).distance_sq(mid).total_cmp(&centre(b).distance_sq(mid)))?,
        };
        Some((n.id.clone(), centre(n), view.zoom))
    }

    /// That object back where it was on screen, wherever
    /// the new layout put it.
    fn restore_anchor(&mut self, (id, at, zoom): (String, egui::Pos2, f32)) {
        let Some(n) = self.flow.as_ref().and_then(|f| f.nodes.iter().find(|n| n.id == id)) else { return };
        let centre = vec2((n.x + n.w / 2.0) as f32, (n.y + n.h / 2.0) as f32);
        self.cam = None;
        self.view = Some(View { offset: at.to_vec2() - centre * zoom, zoom });
    }

    /// What is lit, laid out on its own — the selection's
    /// lineage, both ways, or what a filter lit.
    fn enter_isolation(&mut self, server: &Server, ctx: &egui::Context) {
        let Some(flow) = &self.flow else { return };
        let ids = self.lineage.clone().unwrap_or_default();
        if ids.len() < 2 {
            self.toast = Some(tr("Nothing to isolate: select an object, or light a lineage or a search.", "Rien à isoler : sélectionnez un objet, ou allumez un lineage ou une recherche.").into());
            return;
        }
        // The scale one was reading at: isolating is not a request to be
        // shown the path from far away.
        let how = Isolating { count: ids.len(), keep: self.selected.map(|i| flow.nodes[i].id.clone()), zoom: self.view.map_or(1.0, |v| v.zoom), job: None };
        let (s, i, p) = (server.clone(), self.instance.clone(), self.project.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.subflow(&client, &p, &ids).await.map_err(|e| format!("{e:#}"))
        });
        self.isolating = Some((how, task));
    }

    /// A build's steps and what the flow puts between them,
    /// laid out on their own, as an isolation is — drawn as how far it has
    /// got.
    pub fn show_job(&mut self, server: &Server, ctx: &egui::Context, j: &super::jobs::Job) {
        let Some(flow) = &self.flow else { return };
        let Some(dag) = super::jobs::job_graph(j, flow, &self.project) else {
            self.toast = Some(tr("This build cannot be laid on the flow shown.", "Ce build ne peut pas être posé sur le flow affiché.").into());
            return;
        };
        let ids: HashSet<String> = dag.nodes.iter().map(|s| s.to_string()).collect();
        let steps: usize = dag.stages.iter().map(Vec::len).sum();
        let said = tr(format!("{steps} steps in {} stages", dag.stages.len()), format!("{steps} étapes en {} paliers", dag.stages.len()));
        let states = super::jobs::job_states(j, flow, &self.project);
        // The selection stays, and the build is framed whole beside it.
        let keep = self.selected.map(|i| flow.nodes[i].id.clone());
        let how = Isolating { count: ids.len(), keep, zoom: 1.0, job: Some((j.id.clone(), j.targets.clone(), states, said)) };
        let (s, i, p) = (server.clone(), self.instance.clone(), self.project.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.subflow(&client, &p, &ids).await.map_err(|e| format!("{e:#}"))
        });
        self.isolating = Some((how, task));
    }

    /// The build on screen, if one is.
    pub fn job_view(&self) -> Option<&str> {
        self.job_view.as_ref().map(|(id, _)| id.as_str())
    }

    /// Where the build on screen has got to: on every poll, since watching
    /// it move is the point.
    pub fn set_job(&mut self, states: Option<super::jobs::JobStates>) {
        self.job = states.filter(|_| self.job_view.is_some());
    }

    /// The isolated flow in: the selection kept, in the middle, at the scale
    /// it was read at, its lineage lit again; framed whole otherwise.
    fn isolate(&mut self, ctx: &egui::Context, p: &Palette, how: Isolating, f: Arc<FlowResponse>) {
        self.isolated = Some(how.count);
        let framed = how.job.is_some();
        let toast = match how.job {
            Some((id, targets, states, said)) => {
                (self.job_view, self.job) = (Some((id, targets)), states);
                said
            }
            None => {
                (self.job_view, self.job) = (None, None);
                tr(format!("{} objects isolated", how.count), format!("{} objets isolés", how.count))
            }
        };
        let landing = how.keep.and_then(|id| f.nodes.iter().position(|n| n.id == id));
        self.adopt(ctx, p, f.clone());
        let note = self.note.take();
        self.select(landing);
        if framed && landing.is_some() {
            self.note = note;
        }
        match landing {
            // A build is framed whole, short of the panel its selection keeps.
            _ if framed => {
                let mut room = self.usable;
                room.max.y -= self.console.inset(self.full);
                self.view = Some(fit_view(&f, self.full, room));
            }
            Some(i) => self.center_on(i, how.zoom),
            None => {
                let usable = Rect::from_min_max(pos2(self.full.left(), self.full.top() + TOPBAR_H), self.full.max);
                self.view = Some(fit_view(&f, self.full, usable));
            }
        }
        self.toast = Some(toast);
    }

    /// The whole flow back at once from its last reading,
    /// the object looked at staying where it is, and read again behind it.
    fn leave_isolation(&mut self, server: &Server, ctx: &egui::Context, p: &Palette) {
        if self.isolated.take().is_none() {
            return;
        }
        (self.job_view, self.job) = (None, None);
        if let Some(whole) = self.whole.clone() {
            let at = self.anchor();
            let keep = self.selected.and_then(|i| self.flow.as_ref().map(|f| f.nodes[i].id.clone()));
            self.adopt(ctx, p, whole.clone());
            self.select(keep.and_then(|id| whole.nodes.iter().position(|n| n.id == id)));
            if let Some(at) = at {
                self.restore_anchor(at);
            }
        }
        self.read = read(server, ctx, &self.instance, &self.project, false);
    }

    /// The selection of several, or the one object.
    fn current_selection(&self) -> Vec<String> {
        match (&self.multi, self.selected, &self.flow) {
            (Some(m), ..) => m.ids.clone(),
            (None, Some(i), Some(f)) => vec![f.nodes[i].id.clone()],
            _ => vec![],
        }
    }

    /// The one way the selection changes size: two or more
    /// is the selection of several, one an ordinary selection, none nothing.
    fn set_selection(&mut self, ids: Vec<String>) {
        let Some(flow) = self.flow.clone() else { return };
        if ids.len() < 2 {
            return self.select(ids.first().and_then(|id| flow.nodes.iter().position(|n| &n.id == id)));
        }
        if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
            self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
            return;
        }
        // The panels about one object step aside, and the storage of a set.
        self.gone_st = self.storage.take().or(self.gone_st.take());
        self.gone = self.editor.take().or(self.gone.take());
        self.gone_ds = self.dataset.take().or(self.gone_ds.take());
        self.vars = None;
        self.docs_open = false;
        if self.scenario.is_some() {
            self.close_scenario();
        }
        self.close_zone();
        let mut m = self.multi.take().unwrap_or_default();
        self.select(None);
        // The lineage of all of them at once.
        self.lineage = self.job_view.is_none().then(|| ids.iter().flat_map(|id| lineage(&flow, id)).collect());
        m.set(ids, false);
        self.multi = Some(m);
    }

    /// Maj+clic on a card: the composer's inputs, what the
    /// removal deletes, else the selection — the one
    /// selected and this one are how anyone picks two.
    fn pick(&mut self, server: &Server, ctx: &egui::Context, n: &crate::ui::flow::FlowNode) -> bool {
        if self.compose.as_mut().is_some_and(|c| c.toggle_input(server, ctx, &self.instance, n)) {
            return true;
        }
        if let Some(r) = self.removal.as_mut().filter(|_| n.foreign.is_empty()) {
            if !r.toggle(server, ctx, &self.instance, &self.project, &n.id) {
                self.gone_rm = self.removal.take();
            }
            return true;
        }
        if let Some(st) = self.storage.as_mut().filter(|_| n.foreign.is_empty()) {
            if !st.toggle(server, ctx, &self.instance, &self.project, &n.id) {
                self.gone_st = self.storage.take();
            }
            return true;
        }
        let mut ids = self.current_selection();
        match ids.iter().position(|id| *id == n.id) {
            Some(i) => drop(ids.remove(i)),
            None => ids.push(n.id.clone()),
        }
        self.set_selection(ids);
        true
    }

    /// The removal panel on what is of this project.
    /// The keys of the flow, where nothing is typed: each key runs
    /// what its menu entry or button runs.
    fn keys(&mut self, ui: &egui::Ui, server: &Server) {
        use crate::dss::build::BuildMode;
        let ctx = ui.ctx().clone();
        let pressed: Vec<(egui::Key, egui::Modifiers)> = ui.input(|i| {
            i.events.iter().filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            }).collect()
        });
        let Some(flow) = self.flow.clone() else { return };
        let node = self.selected.map(|i| flow.nodes[i].clone());
        for (key, m) in pressed {
            let bare = !m.ctrl && !m.command && !m.alt;
            // Both keys, because they are the same key: the Mac's delete
            // reports Backspace. They open the panel, which arms.
            if matches!(key, egui::Key::Delete | egui::Key::Backspace) && bare {
                self.act(Act::Remove, server, &ctx);
                continue;
            }
            // B, the narrowest build; Maj+B, what is missing upstream; Alt+B
            // the widest, armed first (read from the physical key).
            if key == egui::Key::B && !m.ctrl && !m.command {
                let act = if m.alt { Act::ForcedBuild } else { Act::Build(if m.shift { BuildMode::Missing } else { BuildMode::Only }) };
                self.act(act, server, &ctx);
                continue;
            }
            if !bare {
                continue;
            }
            // The flow is under the columns and out of sight: its keys would
            // act on a picture no one is looking at.
            let flow_keys = self.col_lineage.is_none();
            match key {
                // Centred, at reading size at least.
                egui::Key::C if flow_keys => {
                    if let (Some(i), Some(v)) = (self.selected, self.view) {
                        self.center_on(i, v.zoom.max(1.0));
                    }
                }
                egui::Key::R => self.reload(server, &ctx),
                egui::Key::L if flow_keys && !m.shift && self.selected.is_some() => self.act(Act::Lineage, server, &ctx),
                // Edit, or the settings, of the selection.
                egui::Key::E if flow_keys && !m.shift => {
                    if let Some(n) = node.as_ref().filter(|n| n.kind == "recipe") {
                        self.run_pick(server, &ctx, &flow, n, Pick::Edit);
                    }
                }
                egui::Key::S | egui::Key::D if flow_keys => {
                    let data = key == egui::Key::D;
                    match &node {
                        // Several objects: their datasets' storage.
                        _ if self.multi.is_some() => {
                            if !data {
                                self.act(Act::Storage, server, &ctx);
                            }
                        }
                        None => self.toast = Some(tr("Select a dataset.", "Sélectionnez un dataset.").into()),
                        Some(n) if n.kind == "recipe" => self.run_pick(server, &ctx, &flow, n, Pick::RecipeSettings),
                        Some(n) if n.kind == "dataset" => self.run_pick(server, &ctx, &flow, n, if data { Pick::Rows } else { Pick::DatasetSettings }),
                        Some(n) => self.toast = Some(tr(format!("{} has no settings that open here.", n.name), format!("{} n'a pas de réglages qui s'ouvrent ici.", n.name))),
                    }
                }
                // Walking: not over a selection of several, which an arrow
                // would drop for one of them, nor from a panel being worked
                // in, which keeps its arrows.
                egui::Key::ArrowLeft | egui::Key::ArrowRight | egui::Key::ArrowUp | egui::Key::ArrowDown if flow_keys && !m.shift && self.multi.is_none() => {
                    let working = matches!(self.seat, Some((Form::Editor | Form::Dataset | Form::Variables | Form::Compose | Form::Removal, r)) if ui.rect_contains_pointer(r));
                    let console = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| at.y > self.full.bottom() - self.console.inset(self.full));
                    if !working && !console {
                        self.walk(&flow, key);
                    }
                }
                // The changes, toggled.
                egui::Key::H => {
                    self.views.press(2, server, &ctx, &self.instance, &self.project);
                }
                _ => {}
            }
        }
    }

    /// `walk`: the selection one step along `key`, the flow following it.
    /// With nothing selected the first press picks what is nearest the
    /// middle of what is in sight — a zone on the map, or from a zone.
    fn walk(&mut self, flow: &Arc<FlowResponse>, key: egui::Key) {
        use super::walk::{self, Card, Step};
        // Scale from where the camera is heading, so quick presses add up.
        let Some(v) = self.cam.map(|c| c.target).or(self.view) else { return };
        let mut room = self.usable;
        if let Some((_, r)) = self.seat {
            room.set_right(r.left() - 10.0);
        }
        let mid = v.to_flow(room.center());
        let zone_mode = flow.zones.len() >= 2 && (self.lineage.is_none() || self.zone.is_some()) && v.zoom < canvas::ZONE_MAP + canvas::FADE / 2.0;
        if self.selected.is_none() && (self.zone.is_some() || zone_mode) {
            let here = self.zone.as_ref().and_then(|z| flow.zones.iter().position(|b| z.ids.last() == Some(&b.id)));
            let to = match here {
                Some(h) => {
                    let to = walk::neighbour_zone(flow, h, key, self.walk.zone.as_ref());
                    self.walk.zone = to.map(|to| Step { from: h, to, key }).or(self.walk.zone);
                    to
                }
                None => {
                    self.walk.zone = None;
                    walk::nearest_zone(flow, mid)
                }
            };
            if let Some(z) = to.map(|z| &flow.zones[z]) {
                self.open_zone_panel(flow, std::slice::from_ref(&z.id), true);
                // The scale is kept: it is the pan that follows.
                self.center_box((z.x, z.y, z.w, z.h), v.zoom);
            }
            return;
        }
        let to = match self.selected {
            Some(s) => {
                let here = self.walk.stand.filter(|&p| walk::real(flow, Card::Proxy(p)) == Some(s)).map_or(Card::Node(s), Card::Proxy);
                let to = walk::neighbour(flow, here, key, self.walk.card.as_ref());
                self.walk.card = to.map(|to| Step { from: here, to, key }).or(self.walk.card);
                to
            }
            None => {
                self.walk.card = None;
                walk::nearest(flow, mid)
            }
        };
        let Some(to) = to else { return };
        self.select(walk::real(flow, to));
        if let Card::Proxy(p) = to {
            self.walk.stand = Some(p);
        }
        // `reveal`: centred where the panels leave room, at reading size
        // from where cards cannot be read.
        let (x, y, w, h, _) = walk::rect(flow, to);
        self.center_box((x, y, w, h), if v.zoom < canvas::SIMPLE { v.zoom.max(1.0) } else { v.zoom });
    }

    /// One job over `n`, refused out loud when it cannot be
    /// built, said under the inspector's buttons.
    fn run_build(&mut self, server: &Server, n: &crate::ui::flow::FlowNode, mode: crate::dss::build::BuildMode) {
        use crate::dss::build::BuildMode;
        if let Some(why) = buildability(server, &self.instance, n) {
            self.toast = Some(why);
            return;
        }
        self.armed_at = None;
        let words = match mode {
            BuildMode::Only => tr("this object", "cet objet"),
            BuildMode::Missing => tr("what is missing upstream", "ce qui manque en amont"),
            BuildMode::All => tr("all of upstream", "tout l'amont"),
        };
        self.note = Some((tr(format!("Starting the build of {words}…"), format!("Démarrage du build de {words}…")), inspector::Tone::Running));
        self.asks.push(Ask::Build { objects: vec![n.id.clone()], mode });
    }

    fn open_removal(&mut self, server: &Server, ctx: &egui::Context, ids: Vec<String>) {
        self.dataset = None;
        self.vars = None;
        self.docs_open = false;
        self.removal = Some(super::removal::RemovalPanel::open(server, ctx, &self.instance, &self.project, ids));
    }

    fn select(&mut self, i: Option<usize>) {
        // An object of the flow takes the seat from a scenario, and from a
        // selection of several.
        if i.is_some() && self.scenario.is_some() {
            self.gone_scen = self.scenario.take();
        }
        if let Some(m) = self.multi.take() {
            self.gone_multi = Some(m);
        }
        self.selected = i;
        if i.is_some() {
            self.signals.push("select");
        }
        self.walk.stand = None;
        self.filter = None;
        self.scen_lit = false;
        self.armed_at = None;
        self.note = None;
        self.zone_edit = Default::default();
        self.inputs_edit = Default::default();
        // A card takes the inspector from a zone; nothing selected leaves
        // the zone lit.
        if i.is_some() {
            self.close_zone();
        }
        // A build on screen is what lights the flow, not a lineage.
        self.lineage = match (i, &self.flow) {
            _ if self.job_view.is_some() => None,
            (Some(i), Some(f)) => Some(lineage(f, &f.nodes[i].id)),
            (None, Some(f)) => self.zone.as_ref().and_then(|z| zone_lineage(f, &z.ids)),
            _ => None,
        };
    }

    /// One zone to edit, several to act on at once, none to
    /// close — the panel in the inspector's place, the rest of the seat
    /// closed, no card selected, and what the zones hold lit with its
    /// lineage. `morph` is false where the panel swaps at once.
    fn open_zone_panel(&mut self, flow: &FlowResponse, ids: &[String], morph: bool) {
        if self.zone.as_ref().is_some_and(|z| z.ids == ids) {
            return;
        }
        if ids.is_empty() {
            self.close_zone();
            return;
        }
        if self.editor.as_ref().is_some_and(|ed| ed.dirty()) {
            self.toast = Some(tr("The editor's code is not saved: Ctrl+S first.", "Le code de l'éditeur n'est pas enregistré : Ctrl+S d'abord.").into());
            return;
        }
        self.opened += 1;
        let Some(panel) = super::zone::ZonePanel::open(flow, ids, self.opened) else { return };
        self.editor = None;
        self.dataset = None;
        self.vars = None;
        self.docs_open = false;
        self.gone_rm = self.removal.take();
        if self.scenario.is_some() {
            self.close_scenario();
        }
        self.close_zone();
        self.select(None);
        if !morph && let Some(s) = &mut self.seat {
            s.0 = Form::Zone(panel.serial);
        }
        self.lineage = zone_lineage(flow, &panel.ids).filter(|_| self.job_view.is_none());
        self.zone = Some(panel);
    }

    /// The inspector closed on a zone: the panel leaves, its lineage with it.
    fn close_zone(&mut self) {
        if self.zone.is_some() {
            self.gone_zone = self.zone.take();
            self.lineage = None;
        }
    }

    fn failed(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, e: &str) -> Go {
        let mut go = Go::Stay;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        ui.scope_builder(egui::UiBuilder::new().max_rect(full.shrink2(vec2(0.0, 80.0))), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr(format!("Unreadable flow of {}", self.project), format!("Flow de {} illisible", self.project))).font(sans(16.0, 600)));
                ui.add_space(6.0);
                ui.label(RichText::new(e).color(p.danger));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Retry", "Réessayer")).clicked() {
                        self.reload(server, ui.ctx());
                    }
                    if ui.button(tr("Projects", "Projets")).clicked() {
                        go = Go::Home;
                    }
                });
            });
        });
        go
    }
}

fn dock_hover(ui: &egui::Ui, p: &Palette, r: Rect, resp: &egui::Response) -> f32 {
    let h = kit::hover(ui, resp);
    ui.painter().rect_filled(r.shrink(1.0), kit::RADIUS - 1.0, p.bg_hover.gamma_multiply(h));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    h
}

/// The point under `at` stays where it is.
fn zoom_at(view: &mut View, factor: f32, at: egui::Pos2) {
    let z = (view.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    view.offset = at.to_vec2() - (at.to_vec2() - view.offset) * (z / view.zoom);
    view.zoom = z;
}

/// What the inspector says beyond the flow: read with it, in the background.
fn read_details(server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Task<Result<Option<Arc<DetailsResponse>>, String>> {
    let (server, instance, project) = (server.clone(), instance.to_string(), project.to_string());
    Task::spawn(ctx, async move {
        let client = server.client(&instance).map_err(|e| format!("{e:#}"))?;
        server.details(&client, &project, "").await.map_err(|e| format!("{e:#}"))
    })
}

/// The project's columns, kept by the server since the flow was read.
fn read_columns(server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Task<Result<Arc<ColumnsResponse>, String>> {
    let (server, instance, project) = (server.clone(), instance.to_string(), project.to_string());
    Task::spawn(ctx, async move {
        let client = server.client(&instance).map_err(|e| format!("{e:#}"))?;
        server.columns(&client, &project, false).await.map_err(|e| format!("{e:#}"))
    })
}

/// The project's flow as the last session read it, off this thread.
fn read_kept(server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Task<Option<Arc<FlowResponse>>> {
    let (server, instance, project) = (server.clone(), instance.to_string(), project.to_string());
    Task::spawn(ctx, async move {
        let client = server.client(&instance).ok()?;
        tokio::task::spawn_blocking(move || server.kept_flow(&client, &project)).await.ok().flatten().map(Arc::new)
    })
}

fn read(server: &Server, ctx: &egui::Context, instance: &str, project: &str, refresh: bool) -> Task<Result<Arc<FlowResponse>, String>> {
    let (server, instance, project) = (server.clone(), instance.to_string(), project.to_string());
    Task::spawn(ctx, async move {
        let client = server.client(&instance).map_err(|e| format!("{e:#}"))?;
        // The layout's metrics are Inter's, which is the font the cards are
        // drawn in here too.
        server.flow(&client, &project, refresh).await.map_err(|e| format!("{e:#}"))
    })
}

/// `fit`: the whole flow framed in what the top bar leaves, 48 px of margin,
/// never closer than full size.
fn fit_view(f: &FlowResponse, full: Rect, usable: Rect) -> View {
    let pad = 48.0;
    let (w, h) = (f.width.max(1.0) as f32, f.height.max(1.0) as f32);
    let zoom = ((usable.width() - pad * 2.0) / w).min((usable.height() - pad * 2.0) / h).clamp(MIN_ZOOM, 1.0);
    let x = full.left() + (usable.width() - w * zoom) / 2.0;
    let y = usable.top() + (usable.height() - h * zoom) / 2.0;
    View { offset: vec2(x, y), zoom }
}

/// The counts the bar shows, dropped by width:
/// the minor ones first, then the timing, then all.
pub fn stats(f: &FlowResponse, width: f32) -> Vec<(String, &'static str)> {
    if width <= 1360.0 {
        return vec![];
    }
    let s = &f.stats;
    let mut out = vec![(s.node_count.to_string(), tr("objects", "objets")), (s.edge_count.to_string(), tr("links", "liens"))];
    if width > 1750.0 {
        out.push((s.layer_count.to_string(), tr("levels", "niveaux")));
        if s.zone_count > 0 {
            out.push((s.zone_count.to_string(), "zones"));
        }
    }
    if width > 1500.0 {
        out.push(if s.cached { (String::new(), "cache") } else { (format!("{} ms", s.fetch_ms + s.layout_ms), "") });
    }
    out
}

/// `buildability`: why `n` cannot be built here, if it cannot.
fn buildability(server: &Server, instance: &str, n: &crate::ui::flow::FlowNode) -> Option<String> {
    if let Some(why) = server.client(instance).ok().and_then(|c| crate::ui::flow::unbuildable(c.instance())) {
        return Some(why);
    }
    if !n.foreign.is_empty() {
        return Some(tr(format!("{} belongs to project {}: build it from there.", n.name, n.foreign), format!("{} appartient au projet {} : à construire depuis là.", n.name, n.foreign)));
    }
    match n.kind.as_str() {
        "recipe" | "dataset" | "managed_folder" | "saved_model" | "model_evaluation_store" => None,
        k => Some(tr(format!("DSS cannot build an object of type {}.", k.replace('_', " ")), format!("DSS ne sait pas construire un objet de type {}.", k.replace('_', " ")))),
    }
}

/// Every object upstream and downstream of `start`, itself
/// included, by every dependency, across zones too.
fn lineage(f: &FlowResponse, start: &str) -> HashSet<String> {
    super::wave::walk(f, start, None)
}

/// The lineage of everything the zone holds, or
/// nothing when it holds nothing.
fn zone_lineage(f: &FlowResponse, ids: &[String]) -> Option<HashSet<String>> {
    let lit: HashSet<String> = ids.iter().flat_map(|id| super::zone::members(f, id)).flat_map(|n| lineage(f, &n.id)).collect();
    (!lit.is_empty()).then_some(lit)
}

/// Where each card of the flow is on screen, by id.
fn cards(flow: &FlowResponse, view: View) -> HashMap<String, Rect> {
    flow.nodes.iter().map(|n| (n.id.clone(), Rect::from_min_size(view.to_screen(n.x, n.y), vec2(n.w as f32, n.h as f32) * view.zoom))).collect()
}

type LineageRead = Task<Result<Result<crate::ui::lineage::ColumnLineageResponse, String>, String>>;

/// Where DSS shows an object, in the project it lives in.
fn dss_url(base: &str, project: &str, n: &crate::ui::flow::FlowNode) -> String {
    let project = if n.foreign.is_empty() { project } else { &n.foreign };
    let prefix = format!("{project}.");
    let name = crate::dss::escape(n.id.strip_prefix(&prefix).unwrap_or(&n.id));
    let base = base.trim_end_matches('/');
    match n.kind.as_str() {
        "recipe" => format!("{base}/projects/{project}/recipes/{name}/"),
        "managed_folder" => format!("{base}/projects/{project}/managedfolder/{name}/"),
        "saved_model" => format!("{base}/projects/{project}/savedmodels/{name}/"),
        _ => format!("{base}/projects/{project}/datasets/{name}/explore/"),
    }
}

/// The objects whose name, id or type answers `q`.
fn filter_nodes(f: &FlowResponse, q: &str, kind: Option<&str>) -> HashSet<String> {
    f.nodes
        .iter()
        .filter(|n| kind.is_none_or(|k| n.kind == k))
        .filter(|n| [&n.name, &n.id, &n.sub_type].iter().any(|t| super::palette::answers(t, q)))
        .map(|n| n.id.clone())
        .collect()
}
