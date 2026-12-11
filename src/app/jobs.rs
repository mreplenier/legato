//! The builds started from this window, as app.js keeps them: each followed
//! every three seconds until it ends, said in the top bar's pill and its
//! list, and on the cards being written.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::inspector::{self, ButtonLook, Tone};
use super::kit;
use super::motion::{self, Look};
use super::theme::{Palette, mono, sans};
use crate::dss::build::{Activity, BuildMode, Failure};
use crate::ui::Server;
use crate::ui::flow::{BuildResponse, FlowResponse, JobResponse};

/// How often a running build is asked about, and how many failed asks in a
/// row give up following it (`JOB_POLL_RETRIES`).
const POLL_S: f64 = 3.0;
const RETRIES: u32 = 4;

pub(crate) struct Job {
    pub id: String,
    pub instance: String,
    pub project: String,
    pub targets: Vec<String>,
    /// What was asked for, and how far upstream: what a retry asks again.
    mode: BuildMode,
    refs: Vec<String>,
    /// When it was started, in ms.
    at: i64,
    pub done: bool,
    pub failed: bool,
    finished: usize,
    total: usize,
    activities: Vec<Activity>,
    note: String,
    failure: Option<Failure>,
    /// Asks in a row that failed, and the last reason.
    errors: u32,
    error: String,
    /// Followed no more: the build may still be running on the instance.
    lost: bool,
    poll: Option<Task<Result<JobResponse, String>>>,
    next_at: f64,
}

/// A build asked for and not yet started.
struct Starting {
    instance: String,
    project: String,
    object: String,
    objects: Vec<String>,
    mode: BuildMode,
    /// `retryJob`: the job this one runs again.
    retry_of: Option<String>,
    task: Task<Result<BuildResponse, String>>,
}

/// What happened since the last frame, for the window to say or act on.
pub(crate) enum Event {
    Toast(String, bool),
    /// The note under the build buttons of `object`.
    Note { object: String, text: String, tone: Tone },
    /// A build of `project` ended well: its states have changed.
    Finished { instance: String, project: String },
}

impl Job {
    fn new(res: BuildResponse, s: Starting, now: f64) -> Job {
        Job {
            id: res.job_id,
            instance: s.instance,
            project: s.project,
            targets: res.targets,
            mode: s.mode,
            refs: s.objects,
            at: chrono::Utc::now().timestamp_millis(),
            done: false,
            failed: false,
            finished: 0,
            total: 0,
            activities: vec![],
            note: String::new(),
            failure: None,
            errors: 0,
            error: String::new(),
            lost: false,
            poll: None,
            next_at: now,
        }
    }

    /// `jobState`.
    fn state(&self) -> &'static str {
        if self.lost {
            tr("tracking lost", "suivi perdu")
        } else if self.done && self.failed {
            tr("failed", "en échec")
        } else if self.done {
            tr("succeeded", "réussi")
        } else {
            tr("running", "en cours")
        }
    }
}

#[derive(Default)]
pub(crate) struct Jobs {
    pub list: Vec<Job>,
    starting: Vec<Starting>,
    pub open: bool,
    /// `morphPop` in flight: the list opening out of its pill or folding
    /// back into it, since when.
    pop: Option<(bool, f64)>,
    /// `#job-panel`: the job shown in detail, and since when it is open.
    pub panel: Option<(String, f64)>,
    /// How far its list of steps is scrolled, and the end of its log —
    /// across, and up from its last line — for the job it is of.
    acts_scroll: f32,
    log_scroll: Option<(String, egui::Vec2)>,
}

/// What a click in the list or the detail panel asks of the window.
pub(crate) enum Pick {
    /// `jobURL`: the job in DSS, as instance, project and id.
    Dss(String, String, String),
    /// A step's object, brought to the middle and selected.
    Step(String),
    /// « See on the flow »: the job, by id, laid out on its own.
    Flow(String),
}

/// `JOB_MODES`.
fn mode_words(m: BuildMode) -> &'static str {
    match m {
        BuildMode::Only => tr("this object alone", "cet objet seul"),
        BuildMode::Missing => tr("what is missing upstream", "ce qui manque en amont"),
        BuildMode::All => tr("all of upstream", "tout l'amont"),
    }
}

/// Where a step, an object or a zone has got to in a build (`actState`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Step {
    Running,
    Done,
    Failed,
    Waiting,
}

/// `actState`.
fn act_state(a: &Activity) -> Step {
    if a.failed {
        Step::Failed
    } else if a.done {
        Step::Done
    } else if a.state == "RUNNING" {
        Step::Running
    } else {
        Step::Waiting
    }
}

/// A build as the flow on screen draws it (`applyJobStates`,
/// `_rollUpZones`).
pub(crate) struct JobStates {
    pub nodes: HashMap<String, Step>,
    /// Per zone, how many of its datasets are written out of how many, and
    /// where it stands — failed if one failed, running if one runs, done
    /// once all are.
    pub zones: HashMap<String, (usize, usize, Step)>,
    /// The states its steps are in, for the key.
    pub seen: Vec<Step>,
}

/// `jobGraph`: the build's steps in the order the flow puts them, recovered
/// by joining its targets along the flow's paths — DSS hands them back as a
/// map. Steps sharing a depth (the longest path to them) may run together;
/// what the flow does not hold is kept aside. Only against the flow the job
/// ran on.
pub(crate) struct Dag<'a> {
    pub stages: Vec<Vec<&'a Activity>>,
    pub loose: Vec<&'a Activity>,
    /// Its steps and what the flow puts between them: what « See on the
    /// flow » lays out on its own.
    pub nodes: HashSet<&'a str>,
}

pub(crate) fn job_graph<'a>(j: &'a Job, f: &'a FlowResponse, project: &str) -> Option<Dag<'a>> {
    if j.project != project || j.activities.is_empty() {
        return None;
    }
    let ids: HashSet<&str> = f.nodes.iter().map(|n| n.id.as_str()).collect();
    let (mut steps, mut by_target, mut loose): (Vec<&str>, HashMap<&str, &Activity>, Vec<&Activity>) = (vec![], HashMap::new(), vec![]);
    for a in &j.activities {
        if !a.target.is_empty() && ids.contains(a.target.as_str()) && !by_target.contains_key(a.target.as_str()) {
            by_target.insert(&a.target, a);
            steps.push(&a.target);
        } else {
            loose.push(a);
        }
    }
    if steps.is_empty() {
        return None;
    }
    let (mut up, mut down): (HashMap<&str, Vec<&str>>, HashMap<&str, Vec<&str>>) = (HashMap::new(), HashMap::new());
    for e in &f.edges {
        up.entry(e.to.as_str()).or_default().push(e.from.as_str());
        down.entry(e.from.as_str()).or_default().push(e.to.as_str());
    }
    // Everything the build feeds off: the only part of the project that can
    // lie between two of its steps.
    let mut upstream: HashSet<&str> = steps.iter().copied().collect();
    let mut rising = steps.clone();
    while let Some(at) = rising.pop() {
        for &q in up.get(at).into_iter().flatten() {
            if upstream.insert(q) {
                rising.push(q);
            }
        }
    }
    let is_step: HashSet<&str> = steps.iter().copied().collect();
    let mut nodes = is_step.clone();
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
    for &from in &steps {
        let mut found = vec![];
        let mut seen: HashSet<&str> = HashSet::from([from]);
        let mut stack = vec![from];
        while let Some(at) = stack.pop() {
            for &to in down.get(at).into_iter().flatten() {
                if !seen.insert(to) {
                    continue;
                }
                if is_step.contains(to) {
                    found.push(to);
                } else if upstream.contains(to) {
                    nodes.insert(to);
                    stack.push(to);
                }
            }
        }
        next.insert(from, found);
    }
    // Longest path: a step waits for the last of what it depends on.
    let mut waiting: HashMap<&str, usize> = steps.iter().map(|&s| (s, 0)).collect();
    for outs in next.values() {
        for to in outs {
            *waiting.get_mut(to).unwrap() += 1;
        }
    }
    let mut depth: HashMap<&str, usize> = HashMap::new();
    let mut ready: Vec<&str> = steps.iter().copied().filter(|s| waiting[s] == 0).collect();
    for &id in &ready {
        depth.insert(id, 0);
    }
    let mut k = 0;
    while k < ready.len() {
        let id = ready[k];
        let d = depth[id];
        for &to in &next[id] {
            let e = depth.entry(to).or_insert(0);
            *e = (*e).max(d + 1);
            let w = waiting.get_mut(to).unwrap();
            *w -= 1;
            if *w == 0 {
                ready.push(to);
            }
        }
        k += 1;
    }
    // Rebuilt from a payload rather than trusted: what the sweep could not
    // place goes last instead of vanishing.
    let deepest = depth.values().copied().max().unwrap_or(0);
    for &s in &steps {
        depth.entry(s).or_insert(deepest + 1);
    }
    let mut stages: Vec<Vec<&Activity>> = vec![vec![]; depth.values().copied().max().unwrap_or(0) + 1];
    for &s in &steps {
        stages[depth[s]].push(by_target[s]);
    }
    for stage in &mut stages {
        stage.sort_by(|a, b| a.target.cmp(&b.target));
    }
    stages.retain(|s| !s.is_empty());
    Some(Dag { stages, loose, nodes })
}

/// `placeable`: whether a job can be laid out on the flow on screen — the
/// cheap half of `job_graph`, for the list.
fn placeable(j: &Job, flow: Option<(&FlowResponse, &str)>) -> bool {
    flow.is_some_and(|(f, project)| j.project == project && j.activities.iter().any(|a| !a.target.is_empty() && f.nodes.iter().any(|n| n.id == a.target)))
}

/// `applyJobStates`: the targets of the build's steps have a state of
/// their own; anything else takes the state of the nearest thing below it
/// that has one, breadth first — a recipe is the writing of what it writes.
/// Then `_rollUpZones`, over the datasets only.
pub(crate) fn job_states(j: &Job, f: &FlowResponse, project: &str) -> Option<JobStates> {
    if j.project != project {
        return None;
    }
    let mut nodes: HashMap<String, Step> = HashMap::new();
    for a in &j.activities {
        if !a.target.is_empty() && f.nodes.iter().any(|n| n.id == a.target) {
            nodes.insert(a.target.clone(), act_state(a));
        }
    }
    if nodes.is_empty() {
        return None;
    }
    let mut down: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &f.edges {
        down.entry(e.from.as_str()).or_default().push(e.to.as_str());
    }
    let own = nodes.clone();
    for n in &f.nodes {
        if own.contains_key(&n.id) {
            continue;
        }
        let mut seen: HashSet<&str> = HashSet::from([n.id.as_str()]);
        let mut queue = vec![n.id.as_str()];
        let mut i = 0;
        'walk: while i < queue.len() {
            for &next in down.get(queue[i]).into_iter().flatten() {
                if !seen.insert(next) {
                    continue;
                }
                if let Some(&s) = own.get(next) {
                    nodes.insert(n.id.clone(), s);
                    break 'walk;
                }
                queue.push(next);
            }
            i += 1;
        }
    }
    // Per zone: written, running, failed, out of how many.
    let mut counts: HashMap<&str, [usize; 4]> = HashMap::new();
    for n in f.nodes.iter().filter(|n| n.kind != "recipe") {
        let c = counts.entry(n.zone.as_str()).or_default();
        c[0] += 1;
        match nodes.get(&n.id) {
            Some(Step::Done) => c[1] += 1,
            Some(Step::Running) => c[2] += 1,
            Some(Step::Failed) => c[3] += 1,
            _ => {}
        }
    }
    let zones = counts
        .into_iter()
        .map(|(z, [total, done, running, failed])| {
            let step = if failed > 0 { Step::Failed } else if running > 0 { Step::Running } else if done == total { Step::Done } else { Step::Waiting };
            (z.to_string(), (done, total, step))
        })
        .collect();
    let mut seen = vec![];
    for a in &j.activities {
        let s = act_state(a);
        if !seen.contains(&s) {
            seen.push(s);
        }
    }
    Some(JobStates { nodes, zones, seen })
}

impl Jobs {
    /// `startBuild`: asks the server for a build, and follows it once it has
    /// started. Several objects are one job, its news told to the first.
    pub fn start(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, objects: Vec<String>, mode: BuildMode) {
        self.spawn(server, ctx, instance, project, objects, mode, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, objects: Vec<String>, mode: BuildMode, retry_of: Option<String>) {
        let object = objects.first().cloned().unwrap_or_default();
        let (s, i, p, o) = (server.clone(), instance.to_string(), project.to_string(), objects.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.build(&client, &p, &o, mode).await.map_err(|e| format!("{e:#}"))
        });
        self.starting.push(Starting { instance: instance.into(), project: project.into(), object, objects, mode, retry_of, task });
    }

    /// `retryJob`: the same objects, the same scope, on the same project —
    /// what was asked for rather than what the failed job managed to write.
    fn retry(&mut self, server: &Server, ctx: &egui::Context, k: usize) -> Option<String> {
        let j = &self.list[k];
        let objects = if j.refs.is_empty() { j.targets.clone() } else { j.refs.clone() };
        if objects.is_empty() {
            return Some(tr("This build does not say what it was about: start it again from the object.", "Ce build ne dit pas sur quoi il portait : relancez-le depuis l'objet.").into());
        }
        let (instance, project, mode, id) = (j.instance.clone(), j.project.clone(), j.mode, j.id.clone());
        self.spawn(server, ctx, &instance, &project, objects, mode, Some(id));
        None
    }

    /// The objects the running builds of `project` are writing now, or their
    /// targets while no step says so.
    pub fn building(&self, project: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        for j in self.list.iter().filter(|j| !j.done && !j.lost && j.project == project) {
            let now = writing(j);
            out.extend(if now.is_empty() { j.targets.clone() } else { now });
        }
        out
    }

    /// Picks up what has come back and asks again what is due.
    pub fn tick(&mut self, server: &Server, ctx: &egui::Context, name: impl Fn(&str, &str) -> String) -> Vec<Event> {
        let now = ctx.input(|i| i.time);
        let mut events = vec![];
        let mut i = 0;
        while i < self.starting.len() {
            let Some(got) = self.starting[i].task.ready() else {
                i += 1;
                continue;
            };
            let got = std::mem::replace(got, Err(String::new()));
            let s = self.starting.remove(i);
            match got {
                Ok(res) if s.retry_of.is_some() => {
                    let named = res.targets.iter().map(|t| name(&s.project, t)).collect::<Vec<_>>().join(", ");
                    events.push(Event::Toast(tr(format!("Build started again: {named}"), format!("Build relancé : {named}")), false));
                    // The panel follows the new job, open as it was.
                    self.panel = Some((res.job_id.clone(), self.panel.as_ref().map_or(now, |p| p.1)));
                    self.list.insert(0, Job::new(res, s, now));
                }
                Ok(res) => {
                    let named = if res.targets.len() > 4 {
                        format!("{} {}", res.targets.len(), tr("objects", "objets"))
                    } else {
                        res.targets.iter().map(|t| name(&s.project, t)).collect::<Vec<_>>().join(", ")
                    };
                    let mut schema = vec![];
                    if !res.schema_updated.is_empty() {
                        schema.push(format!("{} {}", tr("schema updated:", "schéma mis à jour :"), res.schema_updated.join(", ")));
                    }
                    if !res.schema_notes.is_empty() {
                        schema.push(res.schema_notes.join(" ; "));
                    }
                    let extra = if schema.is_empty() { String::new() } else { format!(" — {}", schema.join(" — ")) };
                    events.push(Event::Toast(tr(format!("Build started: {named}{extra}"), format!("Build lancé : {named}{extra}")), false));
                    events.push(Event::Note { object: s.object.clone(), text: tr(format!("Build of {named} started."), format!("Build de {named} lancé.")), tone: Tone::Running });
                    self.list.insert(0, Job::new(res, s, now));
                }
                Err(e) if s.retry_of.is_some() => events.push(Event::Toast(e, true)),
                Err(e) => {
                    events.push(Event::Note { object: s.object, text: e.clone(), tone: Tone::Failed });
                    events.push(Event::Toast(e, true));
                }
            }
        }

        for j in self.list.iter_mut().filter(|j| !j.done && !j.lost) {
            if let Some(got) = j.poll.as_mut().and_then(|t| t.ready()) {
                let got = std::mem::replace(got, Err(String::new()));
                j.poll = None;
                j.next_at = now + POLL_S;
                match got {
                    Ok(res) => {
                        j.errors = 0;
                        j.error.clear();
                        j.finished = res.finished;
                        j.total = res.total;
                        j.activities = res.activities;
                        j.note = res.note;
                        if res.done {
                            j.done = true;
                            j.failed = res.failed;
                            j.failure = res.failure;
                            let targets = j.targets.iter().map(|t| name(&j.project, t)).collect::<Vec<_>>().join(", ");
                            let why = failure_line(j);
                            if j.failed {
                                let tail = if why.is_empty() { String::new() } else { format!(" — {why}") };
                                events.push(Event::Toast(tr(format!("Build failed: {targets}{tail}"), format!("Build en échec : {targets}{tail}")), false));
                                for t in &j.targets {
                                    let text = if why.is_empty() { tr("The build failed.", "Le build a échoué.").to_string() } else { tr(format!("The build failed: {why}"), format!("Le build a échoué : {why}")) };
                                    events.push(Event::Note { object: t.clone(), text, tone: Tone::Failed });
                                }
                            } else {
                                events.push(Event::Toast(tr(format!("Build finished: {targets}"), format!("Build terminé : {targets}")), false));
                                for t in &j.targets {
                                    events.push(Event::Note { object: t.clone(), text: tr("Build finished.", "Build terminé.").into(), tone: Tone::Plain });
                                }
                                events.push(Event::Finished { instance: j.instance.clone(), project: j.project.clone() });
                            }
                        }
                    }
                    Err(e) => {
                        j.errors += 1;
                        j.error = e.clone();
                        if j.errors >= RETRIES {
                            j.lost = true;
                            events.push(Event::Toast(tr(format!("Build tracking lost: {e}"), format!("Suivi du build perdu : {e}")), false));
                        }
                    }
                }
            }
            if j.poll.is_none() && !j.done && !j.lost && now >= j.next_at {
                let (s, i, p, id) = (server.clone(), j.instance.clone(), j.project.clone(), j.id.clone());
                j.poll = Some(Task::spawn(ctx, async move {
                    let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                    s.job(&client, &p, &id).await.map_err(|e| format!("{e:#}"))
                }));
            }
        }
        if self.list.iter().any(|j| !j.done && !j.lost) || !self.starting.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        events
    }

    fn running(&self) -> usize {
        self.list.iter().filter(|j| !j.done && !j.lost).count()
    }

    /// The pill's word and colour (`renderJobs`); `None` before any build.
    pub fn pill(&self, p: &Palette) -> Option<(String, Color32, bool)> {
        let last = self.list.first()?;
        let running = self.running();
        Some(if running > 0 {
            (format!("{running} build{}", if running > 1 { "s" } else { "" }), p.accent, true)
        } else if last.lost {
            ("build : suivi perdu".into(), p.warn, false)
        } else if last.failed {
            (tr("build failed", "build en échec").into(), p.danger, false)
        } else {
            (tr("build succeeded", "build réussi").into(), p.ok, false)
        })
    }

    /// The width the pill's island takes: `.jobs-wrap`'s border and 3 px,
    /// the pill's border and 9 px, each side.
    pub fn pill_width(&self, ui: &egui::Ui, p: &Palette) -> Option<f32> {
        let (text, _, spin) = self.pill(p)?;
        let w = ui.painter().layout_no_wrap(text, sans(13.0, 450), p.text).size().x;
        Some(4.0 + 1.0 + 9.0 + if spin { 9.0 + 6.0 } else { 0.0 } + w + 9.0 + 1.0 + 4.0)
    }

    /// The room the pill takes in the bar: the list's 310 px while it is
    /// open (`.jobs-wrap.pop-open`).
    pub fn slot_width(&self, ui: &egui::Ui, p: &Palette) -> Option<f32> {
        self.pill_width(ui, p).map(|w| if self.open { 310.0 } else { w })
    }

    fn set_open(&mut self, open: bool, now: f64) {
        if open != self.open {
            self.open = open;
            self.pop = Some((open, now));
        }
    }

    /// `#jobs-pill` in its island against `right`, or the list it turns
    /// into when open; answers the job whose link was clicked. A click on
    /// a row opens its detail panel. `flow`: the flow on screen and its
    /// project, which a job may be laid out on.
    pub fn draw_pill(&mut self, ui: &mut egui::Ui, p: &Palette, right: f32, top: f32, flow: Option<(&FlowResponse, &str)>, name: impl Fn(&str, &str) -> String) -> Option<Pick> {
        let w = self.pill_width(ui, p)?;
        let island = Rect::from_min_size(pos2(right - w, top), vec2(w, kit::ISLAND_H));
        let now = ui.input(|i| i.time);
        if self.pop.is_some_and(|(_, since)| (now - since) as f32 >= kit::DUR_MORPH) {
            self.pop = None;
        }
        if !self.open && self.pop.is_none() {
            if self.island(ui, p, island).is_some_and(|r| r.clicked()) {
                self.set_open(true, now);
            }
            return None;
        }
        self.panel(ui, p, island, right, top, now, flow, &name)
    }

    /// `.jobs-wrap` with its pill.
    fn island(&self, ui: &mut egui::Ui, p: &Palette, island: Rect) -> Option<egui::Response> {
        let (text, color, spin) = self.pill(p)?;
        kit::surface(ui.painter(), island, kit::RADIUS_LG, p);
        // `.jobs-wrap .pill.pill-quiet`: flush in its island, a box only
        // under the pointer, and pressed, each over --dur.
        let pill = Rect::from_min_size(pos2(island.left() + 4.0, island.center().y - 13.5), vec2(island.width() - 8.0, 27.0));
        let resp = ui.interact(pill, ui.scope_id().with("jobs-pill"), Sense::click());
        let h = kit::hover(ui, &resp);
        let down = kit::fade(ui, resp.id.with("active"), resp.is_pointer_button_down_on());
        ui.painter().rect_filled(pill, kit::RADIUS_SM, kit::mix(p.bg_hover, p.bg_active, down).gamma_multiply(h.max(down)));
        let mut x = pill.left() + 1.0 + 9.0;
        if spin {
            let c = pos2(x + 4.5, pill.center().y);
            if kit::still() {
                // Under reduced motion a whole ring, at half strength, still.
                ui.painter().circle_stroke(c, 3.75, Stroke::new(1.5, color.gamma_multiply(0.5)));
            } else {
                // `jobs-spin`: a turn every 0.7 s.
                let a0 = ui.input(|i| i.time) as f32 / 0.7 * std::f32::consts::TAU;
                let pts: Vec<_> = (0..=18).map(|k| a0 + k as f32 / 18.0 * std::f32::consts::TAU * 0.75).map(|a| c + vec2(a.cos(), a.sin()) * 3.75).collect();
                ui.painter().add(egui::Shape::line(pts, Stroke::new(1.5, color.gamma_multiply(0.9))));
                ui.ctx().request_repaint();
            }
            x += 9.0 + 6.0;
        }
        ui.painter().text(pos2(x, pill.center().y), Align2::LEFT_CENTER, text, sans(13.0, 450), color);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        Some(resp)
    }

    /// `#jobs-panel`: 310 px over the pill's place, a row per build; the
    /// pill's island grows into it and folds back
    /// (`::view-transition-*(pop)`), as the scenarios' list does.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn panel(&mut self, ui: &mut egui::Ui, p: &Palette, island: Rect, right: f32, top: f32, now: f64, flow: Option<(&FlowResponse, &str)>, name: &impl Fn(&str, &str) -> String) -> Option<Pick> {
        let mut clear = false;
        let mut open: Option<Pick> = None;
        let mut detail: Option<String> = None;
        let area = egui::Area::new(ui.scope_id().with("jobs-panel")).fixed_pos(pos2(right - 310.0, top)).order(egui::Order::Foreground);
        let shown = area.show(ui.ctx(), |ui| {
            let rows = self.list.len().max(1) as f32;
            let row_h = 7.0 + 17.0 + 2.0 + 17.0 + 6.0 + 3.0 + 5.0 + 17.0 + 7.0;
            let h = 8.0 + 2.0 + 17.0 + 7.0 + row_h * rows + 8.0;
            let r = Rect::from_min_size(pos2(right - 310.0, top), vec2(310.0, h));
            ui.allocate_rect(r, Sense::click());
            let (boxed, island_a, panel_a) = match self.pop {
                Some((opening, since)) => {
                    ui.ctx().request_repaint();
                    motion::pop(opening, (now - since) as f32, island, r)
                }
                None => (r, 0.0, 1.0),
            };
            if self.pop.is_some() {
                kit::surface(ui.painter(), boxed, kit::RADIUS_LG, p);
                ui.painter().rect_stroke(boxed, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
                if island_a > 0.0 {
                    let pic = motion::begin(ui, Look { opacity: island_a, clip: Some(boxed), blur: motion::pop_blur(matches!(self.pop, Some((false, _))), true, island_a), ..motion::STILL });
                    self.island(ui, p, island);
                    motion::end(ui, pic);
                }
            }
            // The list's picture pinned to the box's top left, clipped to it.
            let pic = motion::begin(ui, Look { opacity: panel_a, shift: boxed.min - r.min, clip: Some(Rect::from_min_size(r.min, boxed.size()).shrink(1.0)), blur: motion::pop_blur(matches!(self.pop, Some((false, _))), false, panel_a) });
            let painter = ui.painter().clone();
            kit::surface(&painter, r, kit::RADIUS_LG, p);
            // `--border-strong` where the islands have `--border`.
            painter.rect_stroke(r, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
            let inner = r.shrink(8.0);
            let head_mid = inner.top() + 2.0 + 8.7;
            painter.text(pos2(inner.left() + 4.0, head_mid), Align2::LEFT_CENTER, "Builds", sans(12.0, 500), p.text_dim);
            let cw = painter.layout_no_wrap(tr("Clear", "Effacer").into(), sans(12.0, 450), p.text_dim).size().x + 16.0;
            let cr = Rect::from_min_size(pos2(inner.right() - 4.0 - cw, head_mid - 10.0), vec2(cw, 20.0));
            clear = kit::tiny(ui, &painter, p, cr, ui.scope_id().with("jobs-clear"), tr("Clear", "Effacer"), false);
            let mut y = inner.top() + 2.0 + 17.0 + 7.0;
            for j in &self.list {
                let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), row_h));
                // `.jobs-item`: the whole row opens the build's panel.
                let rr = ui.interact(row, ui.scope_id().with(("job-row", &j.id)), Sense::click());
                if rr.hovered() {
                    painter.rect_filled(row, kit::RADIUS_SM, p.bg_hover);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if rr.clicked() {
                    detail = Some(j.id.clone());
                }
                painter.hline(row.x_range(), row.top(), Stroke::new(1.0, p.border));
                let x = row.left() + 5.0;
                let (state_text, state_color, bar_color) = if j.lost {
                    (tr("tracking lost", "suivi perdu").to_string(), p.text_dim, p.accent)
                } else if j.done && j.failed {
                    (tr("failed", "en échec").into(), p.danger, p.danger)
                } else if j.done {
                    (tr("succeeded", "réussi").into(), p.ok, p.ok)
                } else if j.total > 0 {
                    (format!("{}/{}", j.finished, j.total), p.accent, p.accent)
                } else {
                    (tr("running", "en cours").into(), p.accent, p.accent)
                };
                let mid = row.top() + 7.0 + 8.7;
                let sw = painter.layout_no_wrap(state_text.clone(), sans(12.0, 400), state_color).size().x;
                painter.text(pos2(row.right() - 5.0, mid), Align2::RIGHT_CENTER, state_text, sans(12.0, 400), state_color);
                let targets = j.targets.iter().map(|t| name(&j.project, t)).collect::<Vec<_>>().join(", ");
                let font = sans(12.0, 400);
                let room = row.width() - 10.0 - sw - 8.0;
                let targets = super::canvas::truncate(&targets, room, |s| painter.layout_no_wrap(s.into(), font.clone(), p.text).size().x);
                painter.text(pos2(x, mid), Align2::LEFT_CENTER, targets, font.clone(), p.text);
                let now = writing(j);
                let line = if j.lost {
                    tr(format!("This build is still running on the instance: {}", j.error), format!("Ce build tourne toujours sur l'instance : {}", j.error))
                } else if j.done {
                    let why = failure_line(j);
                    if j.failed { if why.is_empty() { tr("Failed", "En échec").into() } else { tr(format!("Failed: {why}"), format!("En échec : {why}")) } } else { tr("Succeeded", "Réussi").into() }
                } else if !now.is_empty() {
                    format!("{} {}", tr("Running:", "En cours :"), now.iter().map(|t| name(&j.project, t)).collect::<Vec<_>>().join(", "))
                } else if !j.note.is_empty() {
                    tr("Steps not detailed by the instance", "Étapes non détaillées par l'instance").into()
                } else {
                    tr("Starting…", "Démarrage…").into()
                };
                let line = super::canvas::truncate(&line, row.width() - 10.0, |s| painter.layout_no_wrap(s.into(), font.clone(), p.text_dim).size().x);
                let now_mid = mid + 8.7 + 2.0 + 8.7;
                painter.text(pos2(x, now_mid), Align2::LEFT_CENTER, line, font.clone(), p.text_dim);
                let bar = Rect::from_min_size(pos2(x, now_mid + 8.7 + 6.0), vec2(row.width() - 10.0, 3.0));
                painter.rect_filled(bar, 2.0, p.border);
                let pct = if j.total > 0 { j.finished as f32 / j.total as f32 } else if j.done { 1.0 } else { 0.0 };
                // `.jobs-bar span`: its width moves over --dur.
                let pct = ui.ctx().animate_value_with_time(ui.scope_id().with(("job-bar", &j.id)), pct, kit::dur());
                painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * pct, 3.0)), 2.0, bar_color);
                // `.jobs-actions`: `.jobs-flow` in the accent, the action the
                // row is for, then `.jobs-link`, 12 px apart.
                let mut lx = x;
                if placeable(j, flow) {
                    let g = painter.layout_no_wrap(tr("See on the flow", "Voir sur le flow").into(), font.clone(), p.accent);
                    let r = Rect::from_min_size(pos2(lx, bar.bottom() + 5.0), vec2(g.size().x, 17.4));
                    let fr = ui.interact(r, ui.scope_id().with(("job-flow", &j.id)), Sense::click());
                    if fr.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        let base = r.center().y + g.size().y / 2.0 - 2.5;
                        painter.hline(r.x_range(), base, Stroke::new(1.0, p.accent));
                    }
                    painter.galley(pos2(lx, r.center().y - g.size().y / 2.0), g, p.accent);
                    if fr.clicked() {
                        open = Some(Pick::Flow(j.id.clone()));
                    }
                    lx = r.right() + 12.0;
                }
                // `.jobs-link`: the job in DSS.
                let lw = painter.layout_no_wrap(tr("Open in DSS", "Ouvrir dans DSS").into(), font.clone(), p.text_dim).size().x;
                let link = Rect::from_min_size(pos2(lx, bar.bottom() + 5.0), vec2(lw, 17.4));
                let lr = ui.interact(link, ui.scope_id().with(("job-link", &j.id)), Sense::click());
                painter.text(pos2(lx, link.center().y), Align2::LEFT_CENTER, tr("Open in DSS", "Ouvrir dans DSS"), font, if lr.hovered() { p.accent } else { p.text_dim });
                if lr.clicked() {
                    open = Some(Pick::Dss(j.instance.clone(), j.project.clone(), j.id.clone()));
                }
                y += row_h;
            }
            if self.list.is_empty() {
                painter.text(pos2(inner.left() + 5.0, y + 15.0), Align2::LEFT_CENTER, tr("No build started from this window.", "Aucun build lancé depuis cette fenêtre."), sans(12.0, 400), p.text_faint);
            }
            motion::end(ui, pic);
        });
        // A list being put away hears nothing more.
        if !self.open {
            return None;
        }
        if clear {
            self.list.retain(|j| !j.done && !j.lost);
            if !self.list.iter().any(|j| self.panel.as_ref().is_some_and(|(id, _)| *id == j.id)) {
                self.panel = None;
            }
            if self.list.is_empty() {
                self.set_open(false, now);
            }
        } else if matches!(open, Some(Pick::Flow(_))) {
            // Straight to the flow, without the detail panel on the way.
            self.set_open(false, now);
        } else if let Some(id) = detail.filter(|_| open.is_none()) {
            self.set_open(false, now);
            self.acts_scroll = 0.0;
            self.panel = Some((id, self.panel.as_ref().map_or(now, |p| p.1)));
        } else if shown.response.clicked_elsewhere() {
            self.set_open(false, now);
        }
        open
    }

    /// `#job-panel`: one build in detail, on the left — how far, of what,
    /// why it failed, and its steps in the order the flow puts them, each
    /// a way to its object. `morph-open-left` when it opens; it closes at
    /// once, as the page hides it.
    #[allow(clippy::too_many_arguments)]
    pub fn job_panel(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, full: Rect, flow: Option<&FlowResponse>, project: &str, name: &impl Fn(&str) -> String) -> (Option<Pick>, Option<String>) {
        let Some((id, since)) = self.panel.clone() else { return (None, None) };
        let Some(k) = self.list.iter().position(|j| j.id == id) else {
            self.panel = None;
            return (None, None);
        };
        let now = ui.input(|i| i.time);
        let t = ((now - since) as f32 / kit::DUR_MORPH).min(1.0);
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        let e = kit::ease_morph(t);
        let retrying = self.starting.iter().any(|s| s.retry_of.as_deref() == Some(id.as_str()));
        let (mut pick, mut toast, mut close, mut retry) = (None, None, false, false);
        ui.push_id("job-panel", |ui| {
            let pic = motion::begin(ui, Look { opacity: e, shift: vec2(-14.0 * (1.0 - e), 0.0), clip: None, blur: motion::into(e) });
            let panel = Rect::from_min_max(pos2(full.left() + 10.0, full.top() + 57.0), pos2(full.left() + 10.0 + 286.0, full.bottom() - 10.0));
            kit::surface(ui.painter(), panel, kit::RADIUS_LG, p);
            let _ = ui.interact(panel, ui.scope_id().with("panel"), Sense::click_and_drag());
            let painter = ui.painter_at(panel.shrink(1.0));
            let inner = panel.shrink(13.0);
            let (x, w) = (inner.left(), inner.width());
            let j = &self.list[k];
            let line = 12.0 * 1.45;

            // `.inspector-head` and `#job-title`, as the inspector draws them.
            let mid = inner.top() + 12.0;
            let title = j.targets.iter().map(|t| name(t)).collect::<Vec<_>>().join(", ");
            let lines = inspector::soft_wrap(&painter, &title, &sans(14.0, 550), w);
            let n_lines = lines.len() as f32;
            let badge = kit::Badge { text: "build".into(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
            kit::Head { badge: Some((pos2(x, mid), badge)), name: (pos2(x, mid + 12.0 + 9.0 + 10.0), lines, 14.0, p.text, 20.0) }.paint(&painter);
            close = inspector::close_button(ui, &painter, p, pos2(inner.right() - 24.0, inner.top()));
            let mut y = inner.top() + 24.0 + 9.0 + 20.0 * n_lines + 12.0;

            // `#job-fields`.
            let mut fields = vec![(tr("State", "État"), j.state().to_string()), (tr("Scope", "Portée"), mode_words(j.mode).to_string()), (tr("Started", "Lancé"), inspector::since(j.at))];
            if !j.error.is_empty() {
                fields.push(("Suivi", j.error.clone()));
            }
            if j.total > 0 {
                fields.push((tr("Steps", "Étapes"), format!("{}/{}", j.finished, j.total)));
            }
            let now_writing = if j.done { vec![] } else { writing(j) };
            if !now_writing.is_empty() {
                fields.push((tr("Running", "En cours"), now_writing.iter().map(|t| name(t)).collect::<Vec<_>>().join(", ")));
            }
            for (label, value) in &fields {
                y = inspector::field_row(&painter, p, x, inner.right(), y, label, value, mono(12.0, 400), p.text);
            }

            // `.jobs-bar.job-bar`, in the state's colour: `.jobs-bar`'s 6 px
            // on top, later in app.css than `.job-bar`'s 10.
            y += 6.0;
            let bar = Rect::from_min_size(pos2(x, y), vec2(w, 3.0));
            painter.rect_filled(bar, 2.0, p.border);
            let pct = if j.total > 0 { j.finished as f32 / j.total as f32 } else if j.done { 1.0 } else { 0.0 };
            let pct = ui.ctx().animate_value_with_time(ui.scope_id().with(("bar", &j.id)), pct, kit::dur());
            let fill = if j.done && j.failed { p.danger } else if j.done { p.ok } else { p.accent };
            painter.rect_filled(Rect::from_min_size(bar.min, vec2(w * pct, 3.0)), 2.0, fill);
            y += 3.0 + 4.0;

            // `renderJobFailure`: DSS's message for the step, or the line of
            // its log that reads as an error — a reading, labelled as one —
            // and the end of that log.
            if j.failed {
                y += 12.0;
                painter.hline(x..=x + w, y.round() + 0.5, Stroke::new(1.0, p.border));
                y += 1.0 + 11.0;
                let f = j.failure.as_ref();
                let step = f.filter(|f| !f.target.is_empty()).map_or(String::new(), |f| format!(" · {}", name(&flow_ref(j, flow, &f.target))));
                painter.text(pos2(x, y + line / 2.0), Align2::LEFT_CENTER, format!("{}{step}", tr("Error", "Erreur")), sans(12.0, 400), p.text_faint);
                y += line + 2.0 + 4.0;
                let said = f.map_or("", |f| if f.message.is_empty() { f.note.as_str() } else { f.message.as_str() });
                let said = if said.is_empty() { tr("DSS did not say why this build failed.", "DSS n'a pas dit pourquoi ce build a échoué.") } else { said };
                let quiet = f.is_none_or(|f| f.message.is_empty());
                let (font, color) = if quiet { (sans(12.0, 400), p.text_dim) } else { (mono(12.0, 400), p.danger) };
                for l in said.lines().flat_map(|l| inspector::soft_wrap(&painter, l, &font, w)) {
                    painter.text(pos2(x, y + line / 2.0), Align2::LEFT_CENTER, l, font.clone(), color);
                    y += line;
                }
                let src = match f.map(|f| f.source.as_str()) {
                    Some("job") => tr("DSS's message for this step", "Message de DSS pour cette étape"),
                    Some("log") => tr("Last line of the log that looks like an error", "Dernière ligne du log qui ressemble à une erreur"),
                    _ => "",
                };
                if !src.is_empty() {
                    y += 4.0;
                    painter.text(pos2(x, y + 11.0 * 1.45 / 2.0), Align2::LEFT_CENTER, src, sans(11.0, 400), p.text_faint);
                    y += 11.0 * 1.45;
                }
                // `.job-log`: opened on its end, which explains it; lines
                // as written, the box scrolled both ways (`overflow: auto`,
                // Maj+molette across).
                if let Some(log) = f.map(|f| &f.log).filter(|l| !l.is_empty()) {
                    y += 4.0 + 4.0;
                    let pitch = 11.0 * 1.5;
                    let h = (pitch * log.len() as f32 + 12.0 + 2.0).min(150.0);
                    let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
                    painter.rect(r, kit::RADIUS_SM, p.bg, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    let room = r.shrink2(vec2(9.0, 7.0));
                    let lines: Vec<_> = log.iter().map(|l| painter.layout_no_wrap(l.clone(), mono(11.0, 400), p.text_dim)).collect();
                    let wide = lines.iter().map(|g| g.size().x).fold(0.0, f32::max);
                    let mut at = self.log_scroll.take().filter(|(of, _)| *of == j.id).map_or(egui::Vec2::ZERO, |s| s.1);
                    if ui.rect_contains_pointer(r) {
                        let d = ui.input(|i| i.smooth_scroll_delta);
                        at += vec2(-d.x, d.y);
                    }
                    at = at.clamp(egui::Vec2::ZERO, vec2((wide - room.width()).max(0.0), (pitch * log.len() as f32 - room.height()).max(0.0)));
                    self.log_scroll = Some((j.id.clone(), at));
                    let clip = painter.with_clip_rect(room.intersect(painter.clip_rect()));
                    let mut ly = room.bottom() - pitch * log.len() as f32 + at.y;
                    for g in lines {
                        clip.galley(pos2(room.left() - at.x, ly + (pitch - g.size().y) / 2.0), g, p.text_dim);
                        ly += pitch;
                    }
                    y += h;
                }
            }

            // `.job-acts-head`.
            y += 12.0;
            let head = painter.layout_no_wrap(tr("Activities", "Activités").into(), sans(12.0, 500), p.text_dim);
            let hw = head.size().x;
            painter.galley(pos2(x, y + line / 2.0 - head.size().y / 2.0), head, p.text_dim);
            if !j.activities.is_empty() {
                painter.text(pos2(x + hw + 6.0, y + line / 2.0), Align2::LEFT_CENTER, j.activities.len().to_string(), sans(12.0, 400), p.text_faint);
            }
            y += line + 6.0;

            // `.inspector-actions`, held to the foot: « See on the flow »
            // across the row once there is a DAG to show, then Relancer
            // once the job has stopped, the link out across the row while
            // it runs.
            let dag = flow.and_then(|f| job_graph(j, f, project));
            let first = if dag.is_some() { 29.0 + 6.0 } else { 0.0 };
            let foot = inner.bottom() - (14.0 + 1.0 + 13.0 + first + 29.0);
            painter.hline(x..=x + w, (foot + 14.0).round() + 0.5, Stroke::new(1.0, p.border));
            let mut by = foot + 14.0 + 1.0 + 13.0;
            if dag.is_some() {
                if inspector::button(ui, &painter, p, Rect::from_min_size(pos2(x, by), vec2(w, 29.0)), tr("See on the flow", "Voir sur le flow"), ButtonLook::Primary, 13.0).clicked() {
                    pick = Some(Pick::Flow(j.id.clone()));
                }
                by += first;
            }
            let half = (w - 6.0) / 2.0;
            let open_r = if j.done { Rect::from_min_size(pos2(x + half + 6.0, by), vec2(half, 29.0)) } else { Rect::from_min_size(pos2(x, by), vec2(w, 29.0)) };
            if j.done {
                let look = if retrying { ButtonLook::Disabled } else { ButtonLook::Bordered };
                retry = inspector::button(ui, &painter, p, Rect::from_min_size(pos2(x, by), vec2(half, 29.0)), tr("Run again", "Relancer"), look, 13.0).clicked() && !retrying;
            }
            if inspector::button(ui, &painter, p, open_r, tr("Open in DSS", "Ouvrir dans DSS"), ButtonLook::Bordered, 13.0).clicked() {
                pick = Some(Pick::Dss(j.instance.clone(), j.project.clone(), j.id.clone()));
            }

            // `#job-acts`: by stage when the order can be recovered, in DSS's
            // order otherwise — no headings claiming an order it cannot vouch
            // for; scrolling on its own.
            let list = Rect::from_min_max(pos2(panel.left() + 1.0, y), pos2(panel.right() - 1.0, foot));
            let lp = painter.with_clip_rect(list.intersect(painter.clip_rect()));
            let known = |t: &str| !t.is_empty() && j.project == project && flow.is_some_and(|f| f.nodes.iter().any(|n| n.id == t));
            let mut rows: Vec<Row> = vec![];
            match &dag {
                _ if j.activities.is_empty() => rows.push(Row::Empty(if j.note.is_empty() { tr("The instance does not detail this job's steps.", "L'instance ne détaille pas les étapes de ce job.").into() } else { j.note.clone() })),
                Some(d) => {
                    for (i, stage) in d.stages.iter().enumerate() {
                        rows.push(Row::Stage(i, stage.len(), stage.iter().any(|a| act_state(a) == Step::Running)));
                        rows.extend(stage.iter().map(|a| Row::Act(a, true)));
                    }
                    rows.extend(d.loose.iter().map(|a| Row::Act(a, true)));
                }
                None => rows.extend(j.activities.iter().map(|a| Row::Act(a, false))),
            }
            if !j.activities.is_empty() && !j.note.is_empty() {
                rows.push(Row::Empty(j.note.clone()));
            }
            let mut ry = y - self.acts_scroll;
            let pitch2 = 11.0 * 1.45;
            for (k, row) in rows.iter().enumerate() {
                match row {
                    Row::Empty(text) => {
                        ry += 8.0;
                        for l in inspector::soft_wrap(&lp, text, &sans(12.0, 400), w - 8.0) {
                            lp.text(pos2(x + 4.0, ry + line / 2.0), Align2::LEFT_CENTER, l, sans(12.0, 400), p.text_faint);
                            ry += line;
                        }
                        ry += 8.0;
                    }
                    // `.job-stage`: « Step n », and how many run together;
                    // the wave being written now in the accent.
                    Row::Stage(i, n, live) => {
                        ry += if k == 0 { 2.0 } else { 10.0 };
                        let c = if *live { p.accent } else { p.text_dim };
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&format!("{} {}", tr("STEP", "ÉTAPE"), i + 1), 0.0, egui::TextFormat { font_id: sans(11.0, 600), color: c, extra_letter_spacing: 11.0 * 0.04, ..Default::default() });
                        if *n > 1 {
                            let par = if *live { p.accent.gamma_multiply(0.75) } else { p.text_faint };
                            job.append(&tr(format!("{n} in parallel"), format!("{n} en parallèle")), 8.0, egui::TextFormat { font_id: sans(11.0, 500), color: par, ..Default::default() });
                        }
                        let g = lp.layout_job(job);
                        lp.galley(pos2(x, ry + pitch2 / 2.0 - g.size().y / 2.0), g, c);
                        ry += pitch2 + 3.0;
                    }
                    // `.job-act`: its dot, hollow while it waits, and what it
                    // writes — a way to it when the flow holds it.
                    Row::Act(a, indented) => {
                        let label = if a.target.is_empty() { a.id.clone() } else { name(&a.target) };
                        // Under a stage, `padding-left: 9px` after the rule
                        // in place of the row's 5.
                        let left = if *indented { x + 7.0 + 1.0 + 9.0 } else { x + 5.0 };
                        let names = inspector::soft_wrap(&lp, &label, &sans(12.0, 400), x + w - left - 6.0 - 7.0 - 5.0);
                        let h = 4.0 + line * names.len() as f32 + 4.0;
                        let r = Rect::from_min_max(pos2(left - if *indented { 9.0 } else { 5.0 }, ry), pos2(x + w, ry + h));
                        let go = known(&a.target);
                        let resp = ui.interact(r.intersect(list), ui.scope_id().with(("act", &a.id)), if go { Sense::click() } else { Sense::hover() });
                        if go && resp.hovered() {
                            let round = kit::RADIUS_SM as u8;
                            lp.rect_filled(r, if *indented { egui::CornerRadius { nw: 0, sw: 0, ne: round, se: round } } else { egui::CornerRadius::same(round) }, p.bg_hover);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if go && resp.clicked() {
                            pick = Some(Pick::Step(a.target.clone()));
                        }
                        if *indented {
                            lp.vline(x + 7.0 + 0.5, ry..=ry + h, Stroke::new(1.0, p.border));
                        }
                        let state = act_state(a);
                        // Its box's bottom on the text's baseline.
                        let dot = pos2(left + 3.0, ry + 4.0 + line / 2.0 + 1.35);
                        match state {
                            Step::Waiting => lp.circle_stroke(dot, 3.0 - 0.65, Stroke::new(1.3, p.text_faint)),
                            s => lp.circle_filled(dot, 3.0, if s == Step::Running { p.accent } else if s == Step::Done { p.ok } else { p.danger }),
                        };
                        let ink = if state == Step::Waiting { p.text_dim } else { p.text };
                        for (q, l) in names.iter().enumerate() {
                            lp.text(pos2(left + 6.0 + 7.0, ry + 4.0 + line * (q as f32 + 0.5)), Align2::LEFT_CENTER, l, sans(12.0, 400), ink);
                        }
                        ry += h;
                    }
                }
            }
            let content = ry + self.acts_scroll - y;
            if ui.rect_contains_pointer(list) {
                self.acts_scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            self.acts_scroll = self.acts_scroll.clamp(0.0, (content - list.height()).max(0.0));
            motion::end(ui, pic);
        });
        if close {
            self.panel = None;
        }
        if retry {
            toast = self.retry(server, ui.ctx(), k);
        }
        (pick, toast)
    }
}

/// A line of `#job-acts`.
enum Row<'a> {
    Empty(String),
    /// Its index, how many steps it holds, and whether one is running.
    Stage(usize, usize, bool),
    /// The step, and whether it hangs under a stage.
    Act(&'a Activity, bool),
}

/// `flowRef`: a reference as the flow on screen spells it, with or without
/// the project in front.
fn flow_ref(j: &Job, flow: Option<&FlowResponse>, r: &str) -> String {
    let Some(f) = flow else { return r.into() };
    let has = |id: &str| f.nodes.iter().any(|n| n.id == id);
    if has(r) {
        return r.into();
    }
    let prefix = format!("{}.", j.project);
    match r.strip_prefix(&prefix) {
        Some(bare) if has(bare) => bare.into(),
        _ if has(&format!("{prefix}{r}")) => format!("{prefix}{r}"),
        _ => r.into(),
    }
}

/// `writing`: the steps running now.
fn writing(j: &Job) -> Vec<String> {
    j.activities.iter().filter(|a| !a.done && a.state == "RUNNING" && !a.target.is_empty()).map(|a| a.target.clone()).collect()
}

/// `failureLine`: DSS's message on one line.
fn failure_line(j: &Job) -> String {
    let msg = j.failure.as_ref().map_or("", |f| f.message.as_str());
    msg.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" — ")
}
