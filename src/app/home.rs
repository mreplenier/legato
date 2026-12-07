//! The landing screen, as home.js and app.css's `.home` have it: the mark (a
//! small flow lighting its lineages in turn) over a dotted ground, the
//! greeting and what the instance holds, the search, the invitation to the
//! tour, the projects last opened, and every project in rows.

use crate::i18n::tr;
use std::collections::HashMap;
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, epaint::CubicBezierShape, pos2, vec2};

use super::kit::{self, Icon};
use super::motion;
use super::theme::{Palette, mono, sans};
use super::{Go, Task};
use crate::dss::projects::Project;
use crate::ui::Server;
use crate::ui::listing::ProjectsResponse;

pub(crate) struct Home {
    pub instance: String,
    list: Task<Result<ProjectsResponse, String>>,
    /// What the last listing said, for the page to show before this one.
    seen: Seen,
    /// When the listing came in after the screen had waited for it
    /// (`fill`), and whether the greeting changed then.
    filled: Option<f64>,
    title_fills: bool,
    search: String,
    /// The row Enter opens, moved by the arrows; none until there is a query.
    cursor: Option<usize>,
    by_modified: bool,
    /// When the screen was shown: `home-in`'s clock.
    shown_at: f64,
    /// The screen left, as it was last painted: `.home` fades in over it,
    /// its ground with it, as the page lays it over the flow.
    pub under: Vec<egui::epaint::ClippedShape>,
    mark: Mark,
    /// Where the mark and its dotted ground were last drawn, and at what
    /// scale: a project opened from here is read under them (`Loader`).
    mark_at: (Rect, f32, Rect),
    /// The search field as last drawn, for the tour (`#home-search`).
    pub search_at: Rect,
    /// « Take the tour » pressed: the window starts the tour.
    pub tour_asked: bool,
}

/// `legato.home.seen.*`: the greeting and the names of the recent projects as
/// the last listing gave them. The keys are this machine's own record.
#[derive(serde::Deserialize, Default)]
struct Seen {
    #[serde(default)]
    greet: String,
    #[serde(default)]
    names: HashMap<String, String>,
}

fn seen_pref(instance: &str) -> String {
    format!("legato.home.seen.{}", if instance.is_empty() { "?" } else { instance })
}

/// The prefs home.js keeps.
const SORT_PREF: &str = "legato.home.sort";
const MAX_RECENT: usize = 6;
const RECENT_TILES: usize = 3;
const WEEK_MS: i64 = 7 * 24 * 3600 * 1000;

fn recent_pref(instance: &str) -> String {
    format!("legato.recent.{}", if instance.is_empty() { "?" } else { instance })
}

/// The projects last opened on `instance`, most recent first.
fn recents(server: &Server, instance: &str) -> Vec<String> {
    let raw = server.prefs.snapshot().get(&recent_pref(instance)).cloned().unwrap_or_default();
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

/// `remember`: a project opened goes to the front of the recent ones.
pub fn remember(server: &Server, instance: &str, key: &str) {
    if key.is_empty() {
        return;
    }
    let mut next = vec![key.to_string()];
    next.extend(recents(server, instance).into_iter().filter(|k| k != key));
    next.truncate(MAX_RECENT);
    if let Err(e) = server.prefs.set(&recent_pref(instance), Some(serde_json::to_string(&next).unwrap_or_default())) {
        crate::journal!("app: recent projects not kept: {e:#}");
    }
}

impl Home {
    /// `list` is a read of the listing already under way, if there is one:
    /// the page reads it alongside the first flow, so that coming home
    /// finds it there.
    pub fn new(server: &Server, ctx: &egui::Context, instance: &str, list: Option<Task<Result<ProjectsResponse, String>>>) -> Home {
        let instance = match server.client(instance) {
            Ok(c) => c.instance().name.clone(),
            Err(_) => instance.to_string(),
        };
        let prefs = server.prefs.snapshot();
        let by_modified = prefs.get(SORT_PREF).is_some_and(|s| s == "modified");
        let seen = prefs.get(&seen_pref(&instance)).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        let now = ctx.input(|i| i.time);
        let mut list = list.unwrap_or_else(|| read(server, ctx, &instance));
        Home {
            // Already there, nothing waited for it, so nothing fades in.
            filled: list.ready().is_some().then_some(f64::NEG_INFINITY),
            list,
            seen,
            title_fills: false,
            instance,
            search: String::new(),
            cursor: None,
            by_modified,
            shown_at: now,
            under: Vec::new(),
            mark: Mark::new(now, HOME_PACE),
            mark_at: (Rect::NOTHING, 1.0, Rect::NOTHING),
            search_at: Rect::NOTHING,
            tour_asked: false,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette) -> Go {
        let now = ui.input(|i| i.time);
        if self.filled.is_none() && self.projects().is_some() {
            self.filled = Some(now);
            self.title_fills = self.title() != self.seen_title();
            self.keep_seen(server);
        }
        // `home-fill`: what the listing adds fades in where its room was kept.
        let fill = self.filled.map_or(1.0, |t| kit::progress(ui, now, t, 0.0, 0.36, kit::ease));
        // `home-in`: the screen comes up 4 px as it fades in.
        let shown = kit::progress(ui, now, self.shown_at, 0.0, kit::DUR, kit::ease);
        let full = ui.max_rect();
        if shown >= 1.0 {
            self.under = Vec::new();
        }
        for c in &self.under {
            ui.painter().with_clip_rect(c.clip_rect).add(c.shape.clone());
        }
        ui.painter().rect_filled(full, 0.0, if self.under.is_empty() { p.bg } else { p.bg.gamma_multiply(shown) });
        let mut go = Go::Stay;
        // `.home`: under the top bar and scrolling beneath it.
        let area = Rect::from_min_max(pos2(full.left(), full.top() + kit::TOPBAR_H), full.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut child, |ui| {
            let pic = motion::begin(ui, motion::Look { opacity: shown, shift: vec2(0.0, 4.0 * (1.0 - shown)), ..motion::STILL });
            let top = ui.max_rect().top();
            let width = ui.max_rect().width();
            // `.home-inner`: 944 at most, 32 of padding, 5vh at the top.
            let inner_w = width.min(944.0) - 64.0;
            let left = ui.max_rect().left() + (width - inner_w) / 2.0;
            let home_top = (full.height() * 0.05).clamp(28.0, 80.0);
            let mut y = top + home_top;
            y = self.hero(ui, p, left, inner_w, y, full.width(), fill);
            y = self.search_field(ui, p, left, inner_w, y + 32.0);
            if server.prefs.snapshot().get(super::tour::PREF).is_none() {
                let (ny, go) = tour_invite(ui, server, p, left, inner_w, y + 28.0);
                y = ny;
                self.tour_asked |= go;
            }
            let (ny, open) = self.lists(ui, server, p, left, inner_w, y, fill);
            if let Some(key) = open {
                go = Go::Flow { instance: self.instance.clone(), project: key, object: String::new() };
            }
            // The column's bottom padding.
            ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + inner_w, ny + 56.0)), Sense::hover());
            motion::end(ui, pic);
        });
        // Paint on every vsync while the mark moves, else wake for its timer.
        match self.mark.still_until(now) {
            None => ui.ctx().request_repaint(),
            Some(t) => ui.ctx().request_repaint_after(Duration::from_secs_f64((t - now).max(0.0))),
        }
        go
    }

    /// What reads the project opened from here: the mark, as it is, going
    /// on at the loading pace from where it is.
    pub fn loader(&mut self, now: f64) -> Loader {
        let mut mark = std::mem::replace(&mut self.mark, Mark::new(now, HOME_PACE));
        mark.pace = LOADING_PACE;
        mark.next = Some(if mark.shown.is_some() { (now + 0.5, Next::Clear) } else { (now + 0.15, Next::Tick) });
        Loader { mark, shown_at: f64::NEG_INFINITY, since: now + f64::from(kit::DUR + kit::DUR_MORPH * 0.5), from: Some((self.mark_at, now)), gone: None }
    }

    fn projects(&mut self) -> Option<&ProjectsResponse> {
        match self.list.ready() {
            Some(Ok(r)) => Some(r),
            _ => None,
        }
    }

    /// `renderHead`'s title: the greeting, or the last listing's while
    /// this one is on its way.
    fn title(&mut self) -> String {
        match self.projects().map(greeting) {
            Some(g) if !g.is_empty() => g,
            Some(_) => tr("Projects", "Projets").into(),
            None => self.seen_title(),
        }
    }

    fn seen_title(&self) -> String {
        if self.seen.greet.is_empty() { tr("Projects", "Projets").into() } else { self.seen.greet.clone() }
    }

    /// `keepSeen`: the greeting and the recent projects' names, written as
    /// home.js writes them, so that the page and the window agree.
    fn keep_seen(&mut self, server: &Server) {
        let Some(r) = self.projects().cloned() else { return };
        let js = |s: &str| serde_json::to_string(s).unwrap_or_default();
        let names: Vec<String> = recents(server, &self.instance)
            .iter()
            .filter_map(|k| r.projects.iter().find(|pr| &pr.key == k))
            .map(|pr| format!("{}:{}", js(&pr.key), js(if pr.name.is_empty() { &pr.key } else { &pr.name })))
            .collect();
        let next = format!("{{\"greet\":{},\"names\":{{{}}}}}", js(&greeting(&r)), names.join(","));
        let key = seen_pref(&self.instance);
        if server.prefs.snapshot().get(&key) != Some(&next)
            && let Err(e) = server.prefs.set(&key, Some(next))
        {
            crate::journal!("app: home not kept: {e:#}");
        }
    }

    /// `.home-hero`: the mark on its dotted ground, the greeting, and what the
    /// instance holds.
    #[allow(clippy::too_many_arguments)]
    fn hero(&mut self, ui: &mut egui::Ui, p: &Palette, left: f32, w: f32, y: f32, window_w: f32, fill: f32) -> f32 {
        let painter = ui.painter().clone();
        let cx = left + w / 2.0;
        let mark_w = MARK_W.min(window_w - 96.0);
        let scale = mark_w / MARK_W;
        let mark_h = MARK_H * scale;
        let mark = Rect::from_min_size(pos2(cx - mark_w / 2.0, y + 9.0), vec2(mark_w, mark_h));
        // `.home-brand`: the app's name over the greeting, its mark then the
        // word in lowercase, 16.5 px high and the hero's gap.
        let brand_y = mark.bottom() + 9.0 + 10.0;
        let title_y = brand_y + 16.5 + 10.0;
        let sub_y = title_y + 39.0 + 10.0;
        // `.home-hero::before`: dots every 24 px, fading out from the middle.
        let ground = Rect::from_min_max(pos2(cx - (window_w - 32.0).min(1600.0) / 2.0, y - (y - ui.max_rect().top())), pos2(cx + (window_w - 32.0).min(1600.0) / 2.0, sub_y + 20.0 + 24.0));
        dotted_ground(&painter, p, ground);
        self.mark(ui, p, mark, scale);
        self.mark_at = (mark, scale, ground);

        {
            let mut job = egui::text::LayoutJob::default();
            job.append("legato", 0.0, egui::TextFormat { font_id: sans(13.0, 600), color: p.text_dim, extra_letter_spacing: -13.0 * 0.01, ..Default::default() });
            let g = painter.layout_job(job);
            let w = 14.0 + 7.0 + g.size().x;
            let x = cx - w / 2.0;
            let mid = brand_y + 16.5 / 2.0;
            kit::Icon::Brand.paint_sized(ui, Rect::from_center_size(pos2(x + 7.0, mid), vec2(14.0, 14.0)));
            painter.galley(pos2(x + 21.0, mid - g.size().y / 2.0), g, p.text_dim);
        }
        let title = self.title();
        let mut faded = painter.clone();
        faded.multiply_opacity(fill);
        let font = sans(34.0, 650);
        let mut job = egui::text::LayoutJob::default();
        job.append(&title, 0.0, egui::TextFormat { font_id: font, color: p.text, extra_letter_spacing: -34.0 * 0.028, ..Default::default() });
        let g = painter.layout_job(job);
        let tp = if self.title_fills { &faded } else { &painter };
        tp.galley(pos2(cx - g.size().x / 2.0, title_y + (39.0 - g.size().y) / 2.0), g, p.text);

        if let Some(r) = self.projects().cloned() {
            self.subtitle(&faded, p, cx, sub_y + 10.0, &r.projects);
        }
        sub_y + 20.0
    }

    /// `renderHead`'s second line: how many projects, on which instance, and
    /// how many changed this week.
    fn subtitle(&self, painter: &egui::Painter, p: &Palette, cx: f32, mid: f32, projects: &[Project]) {
        let font = sans(14.0, 400);
        let n = projects.len();
        let (before, after) = if n == 0 {
            (tr("No project on ", "Aucun projet sur ").to_string(), String::new())
        } else {
            let mut after = String::new();
            if projects.iter().any(|pr| pr.modified_on > 0) {
                let since = chrono::Utc::now().timestamp_millis() - WEEK_MS;
                let week = projects.iter().filter(|pr| pr.modified_on > since).count();
                after = tr(format!("{week} changed in the last seven days"), format!("{week} modifié{} ces sept derniers jours", if week > 1 { "s" } else { "" }));
            }
            let s = if n > 1 { "s" } else { "" };
            (tr(format!("{n} project{s} on "), format!("{n} projet{s} sur ")), after)
        };
        let w = |s: &str, f: &egui::FontId| painter.layout_no_wrap(s.to_string(), f.clone(), p.text).size().x;
        let chip_font = mono(12.0, 400);
        let chip_w = w(&self.instance, &chip_font) + 12.0 + 2.0;
        let sep_w = if after.is_empty() { 0.0 } else { 7.0 + w("·", &font) + 7.0 };
        let total = w(&before, &font) + chip_w + sep_w + w(&after, &font);
        let mut x = cx - total / 2.0;
        painter.text(pos2(x, mid), Align2::LEFT_CENTER, &before, font.clone(), p.text_dim);
        x += w(&before, &font);
        // `.home-instance`: the name as a token.
        let chip = Rect::from_min_size(pos2(x, mid - 9.0), vec2(chip_w, 18.0));
        painter.rect(chip, kit::RADIUS_SM, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        painter.text(chip.center(), Align2::CENTER_CENTER, &self.instance, chip_font, p.text);
        x += chip_w;
        if !after.is_empty() {
            x += 7.0;
            painter.text(pos2(x, mid), Align2::LEFT_CENTER, "·", font.clone(), p.text_faint);
            x += w("·", &font) + 7.0;
            painter.text(pos2(x, mid), Align2::LEFT_CENTER, &after, font, p.text_dim);
        }
    }

    /// `.home-search`: 46 px, the arrows and Enter as keys on the right.
    fn search_field(&mut self, ui: &mut egui::Ui, p: &Palette, left: f32, w: f32, y: f32) -> f32 {
        let sw = w.min(680.0);
        let r = Rect::from_min_size(pos2(left + (w - sw) / 2.0, y), vec2(sw, 46.0));
        self.search_at = r;
        let id = ui.make_persistent_id("home-search");
        // Focused on arrival, as `show` does: with no transition.
        let focused = ui.memory(|m| m.has_focus(id) || m.focused().is_none());
        let painter = ui.painter().clone();
        // `:focus` comes in over --dur.
        let f = kit::fade(ui, id.with("focus"), focused);
        painter.rect(r, kit::RADIUS + 3.0, kit::mix(p.bg_panel, p.bg_elevated, f), Stroke::new(1.0, kit::mix(p.border, p.border_strong, f)), egui::StrokeKind::Inside);
        Icon::Search.paint(ui, pos2(r.left() + 15.0 + 6.5, r.center().y), p.text_faint);
        let field = Rect::from_min_max(pos2(r.left() + 40.0, r.top()), pos2(r.right() - 84.0, r.bottom()));
        let cased = kit::case_keys(ui, id, &mut self.search);
        let edit = egui::TextEdit::singleline(&mut self.search)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(sans(14.0, 400))
            .text_color(p.text)
            .hint_text(egui::RichText::new(tr("Search a project, an owner…", "Chercher un projet, un propriétaire…")).color(p.text_faint).font(sans(14.0, 400)))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(field.width());
        let mut resp = ui.put(field, edit);
        if cased {
            resp.mark_changed();
        }
        if resp.changed() {
            self.cursor = (!self.search.trim().is_empty()).then_some(0);
        }
        // Escape clears the filter first, so that a mistyped query does not
        // also cost the place.
        if !self.search.is_empty() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search.clear();
            self.cursor = None;
        }
        if ui.memory(|m| m.focused().is_none()) {
            resp.request_focus();
        }
        // ↑ ↓ ⏎, 18 px keys 3 apart, 12 from the right.
        let mut kx = r.right() - 12.0;
        for k in ["⏎", "↓", "↑"] {
            let kr = Rect::from_min_size(pos2(kx - 18.0, r.center().y - 9.0), vec2(18.0, 18.0));
            painter.rect(kr, 3.0, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            painter.text(kr.center(), Align2::CENTER_CENTER, k, mono(11.0, 400), p.text_faint);
            kx -= 18.0 + 3.0;
        }
        r.bottom()
    }

    /// "Pick up" and "All projects".
    /// While the listing is on its way, what is known without it: the
    /// recent keys, the last listing's names for them, the headings.
    #[allow(clippy::too_many_arguments)]
    fn lists(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, left: f32, w: f32, y: f32, fill: f32) -> (f32, Option<String>) {
        let mut open = None;
        let r = self.projects().cloned();
        let me = r.as_ref().and_then(|r| r.me.as_ref()).map(|m| m.login.clone()).unwrap_or_default();
        let painter = ui.painter().clone();
        let mut faded = painter.clone();
        faded.multiply_opacity(fill);
        let mut y = y;

        // `renderRecents`.
        let keys = recents(server, &self.instance);
        let recent: Vec<Project> = match &r {
            None => keys
                .iter()
                .take(RECENT_TILES)
                .map(|k| {
                    let mut pr = Project::default();
                    pr.key = k.clone();
                    pr.name = self.seen.names.get(k).cloned().unwrap_or_default();
                    pr
                })
                .collect(),
            Some(r) => keys.iter().filter_map(|k| r.projects.iter().find(|pr| &pr.key == k)).take(RECENT_TILES).cloned().collect(),
        };
        if !recent.is_empty() {
            y += 44.0;
            section_head(&painter, p, left, y, tr("Pick up", "Reprendre"));
            let note = if recent.len() == 1 { tr("Your last opened project", "Votre dernier projet ouvert").to_string() } else { tr(format!("Your last {} opened projects", recent.len()), format!("Vos {} derniers projets ouverts", recent.len())) };
            painter.text(pos2(left + w, y + 15.0), Align2::RIGHT_CENTER, note, sans(12.0, 400), p.text_faint);
            y += 30.0 + 12.0;
            // `repeat(auto-fill, minmax(260px, 1fr))`.
            let cols = (((w + 12.0) / (260.0 + 12.0)).floor() as usize).max(1);
            let tw = (w - 12.0 * (cols - 1) as f32) / cols as f32;
            for (i, pr) in recent.iter().enumerate() {
                let tr = Rect::from_min_size(pos2(left + (tw + 12.0) * (i % cols) as f32, y + (80.0 + 12.0) * (i / cols) as f32), vec2(tw, 80.0));
                if tile(ui, &painter, &faded, p, tr, pr, &me) {
                    open = Some(pr.key.clone());
                }
            }
            y += (80.0 + 12.0) * recent.len().div_ceil(cols) as f32 - 12.0;
        }

        // `renderProjects`.
        y += 44.0;
        let q = self.search.trim().to_lowercase();
        let all = r.as_ref().map_or(&[][..], |r| &r.projects[..]);
        let mut shown: Vec<&Project> = all
            .iter()
            .filter(|pr| q.is_empty() || [&pr.key, &pr.name, &pr.owner_login, &pr.owner_name].iter().any(|v| v.to_lowercase().contains(&q)))
            .collect();
        if self.by_modified {
            shown.sort_by_key(|pr| std::cmp::Reverse(pr.modified_on));
        }
        let count = if all.is_empty() {
            String::new()
        } else if q.is_empty() {
            all.len().to_string()
        } else {
            format!("{} / {}", shown.len(), all.len())
        };
        let x = section_head(&painter, p, left, y, tr("All projects", "Tous les projets"));
        faded.text(pos2(x, y + 15.0), Align2::LEFT_CENTER, count, mono(12.0, 400), p.text_faint);
        let sort = [tr("Name", "Nom"), tr("Last changed", "Modifié")];
        let at = pos2(left + w - kit::seg_width(&painter, p, &sort), y + 1.0);
        if let (_, Some(k)) = kit::seg(ui, &painter, p, at, ui.scope_id().with("sort"), &sort, Some(self.by_modified as usize))
            && (k == 1) != self.by_modified
        {
            self.by_modified = k == 1;
            let _ = server.prefs.set(SORT_PREF, Some(if self.by_modified { "modified" } else { "name" }.into()));
        }
        y += 30.0 + 12.0;
        // `.home-list` before the listing: its border, and nothing in it.
        if r.is_none() {
            painter.rect(Rect::from_min_size(pos2(left, y), vec2(w, 2.0)), kit::RADIUS + 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            return (y + 2.0, open);
        }

        // The keys of the search: the arrows move, Enter opens.
        let (down, up, enter) = ui.input(|i| (i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::Enter)));
        if !shown.is_empty() {
            let n = shown.len();
            if down {
                self.cursor = Some(self.cursor.map_or(0, |c| (c + 1) % n));
            }
            if up {
                self.cursor = Some(self.cursor.map_or(n - 1, |c| (c + n - 1) % n));
            }
            if enter && let Some(c) = self.cursor.or((!q.is_empty()).then_some(0)) {
                open = Some(shown[c.min(n - 1)].key.clone());
            }
        }

        let empty = if all.is_empty() {
            Some(tr("No project reachable with this key.", "Aucun projet accessible avec cette clé.").to_string())
        } else if shown.is_empty() {
            Some(tr(format!("No project matches « {} »", self.search.trim()), format!("Aucun projet ne correspond à « {} »", self.search.trim())))
        } else {
            None
        };
        let rows = shown.len().min(120);
        let list_h = if empty.is_some() { 18.0 * 2.0 + 18.9 } else { 52.0 * rows as f32 + (rows.max(1) - 1) as f32 };
        let list = Rect::from_min_size(pos2(left, y), vec2(w, list_h));
        faded.rect(list, kit::RADIUS + 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        if let Some(e) = empty {
            faded.text(pos2(left + 16.0, list.center().y), Align2::LEFT_CENTER, e, sans(13.0, 400), p.text_faint);
            return (list.bottom(), open);
        }
        let clip = faded.with_clip_rect(list.shrink(1.0).intersect(faded.clip_rect()));
        for (i, pr) in shown.iter().take(120).enumerate() {
            let rr = Rect::from_min_size(pos2(left, y + 53.0 * i as f32), vec2(w, 52.0));
            if i > 0 {
                clip.hline(left..=left + w, rr.top() - 0.5, Stroke::new(1.0, p.border));
            }
            if row(ui, &clip, p, rr, pr, &me, &q, self.cursor == Some(i)) {
                open = Some(pr.key.clone());
            }
        }
        (list.bottom(), open)
    }

    /// The mark: seven layers of cards joined as a flow, drawn in a layer at
    /// a time, then lighting the lineage of one card after another — or of
    /// the one under the pointer.
    fn mark(&mut self, ui: &mut egui::Ui, p: &Palette, r: Rect, scale: f32) {
        paint_mark(ui, p, &mut self.mark, self.shown_at, r, scale);
    }
}

/// The mark in `r` at `scale`, come in from `shown_at` (`hm-draw`, `hm-pop`).
fn paint_mark(ui: &mut egui::Ui, p: &Palette, m: &mut Mark, shown_at: f64, r: Rect, scale: f32) {
    let painter = ui.painter().clone();
    let now = ui.input(|i| i.time);
    let at = |x: f32, y: f32| r.min + vec2((x + MARK_PAD) * scale, (y + MARK_PAD) * scale);
    let card_rect = |layer: usize, row: usize| Rect::from_min_size(at(layer as f32 * COL, mark_y(layer, row)), vec2(CARD_W * scale, CARD_H * scale));
    let hover = ui.input(|i| i.pointer.hover_pos());
    let over = hover.and_then(|h| cards().find(|&(l, j)| card_rect(l, j).contains(h)));
    m.step(now, over);

    // Edges first, drawn in from the left a layer at a time (`hm-draw`).
    let mut k = 0;
    for (i, pairs) in MARK_LINKS.iter().enumerate() {
        let x1 = i as f32 * COL + CARD_W;
        let x2 = (i + 1) as f32 * COL;
        let mx = (x1 + x2) / 2.0;
        let shown = kit::progress(ui, now, shown_at, (i + 1) as f32 * 0.09 - 0.04, 0.3, kit::ease);
        for &(a, b) in pairs.iter() {
            let (line, lit, draw) = m.links[k];
            k += 1;
            let y1 = mark_y(i, a) + CARD_H / 2.0;
            let y2 = mark_y(i + 1, b) + CARD_H / 2.0;
            let pts = [at(x1, y1), at(mx, y1), at(mx, y2), at(x2, y2)];
            let curve = CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, Stroke::NONE);
            let full: Vec<Pos2> = curve.flatten(Some(0.2));
            if shown > 0.0 {
                painter.add(egui::Shape::line(cut(&full, shown, false), Stroke::new(1.25 * scale, p.border_strong.gamma_multiply(line.value(now)))));
            }
            // The lit route slides in from one end, outwards from the
            // card, a hop at a time; let go, it fades out as it is.
            let alpha = lit.value(now);
            if alpha > 0.0 {
                let t = draw.map_or(1.0, |(start, _)| hm_ease((((now - m.lit_at - start) / m.pace.draw) as f32).clamp(0.0, 1.0)));
                if t > 0.0 {
                    let back = draw.is_some_and(|(_, back)| back);
                    painter.add(egui::Shape::line(cut(&full, t, back), Stroke::new(2.0 * scale, p.accent.gamma_multiply(alpha))));
                }
            }
        }
    }
    // `hm-pop`: each layer rises 5 px and grows from 0.96 as it fades in.
    let mut k = 0;
    for (i, (kind, names)) in MARK.iter().enumerate() {
        let e = kit::progress(ui, now, shown_at, i as f32 * 0.09, 0.3, kit::ease);
        for (j, name) in names.iter().enumerate() {
            let (opacity, lit) = m.cards[k];
            k += 1;
            if e <= 0.0 {
                continue;
            }
            let base = card_rect(i, j);
            let s = 0.96 + 0.04 * e;
            let mid = base.center() + vec2(0.0, 5.0 * (1.0 - e) * scale);
            let to = |q: Pos2| mid + (q - base.center()) * s;
            let a = e * opacity.value(now);
            let on = lit.value(now);
            let fill = kit::mix(p.bg_panel, kit::mix(p.bg_panel, p.accent, 0.09), on);
            let edge = kit::mix(p.border_strong, p.accent, on);
            let width = if m.shown == Some((i, j)) { 1.75 } else { 1.0 };
            painter.rect(Rect::from_center_size(mid, base.size() * s), 7.0 * scale * s, fill.gamma_multiply(a), Stroke::new(width * scale * s, edge.gamma_multiply(a)), egui::StrokeKind::Middle);
            let c = if *kind == "recipe" { p.node_recipe } else { p.node_dataset };
            painter.circle_filled(to(base.left_center() + vec2(14.0 * scale, 0.0)), 4.0 * scale * s, c.gamma_multiply(a));
            let bar = Rect::from_min_size(base.left_center() + vec2(26.0 * scale, -3.0 * scale), vec2((name * (CARD_W - 38.0)).round() * scale, 6.0 * scale));
            painter.rect_filled(Rect::from_min_max(to(bar.min), to(bar.max)), 3.0 * scale * s, p.bg_active.gamma_multiply(a));
        }
    }
}

/// What a flow being read shows, where the page turns a wheel: the home
/// screen's mark in the middle, drawing itself in and then lighting lineage
/// after lineage at the canvas's pace, over the page's « Loading X… ».
/// Opened from the home screen, the mark goes on as it was: once the rest
/// has faded out it glides to the middle on --ease-morph. A flow read in
/// less than `LOADER_DELAY_S` never shows the loader; it leaves over --dur,
/// as the page's overlay does, the mark opening out a little as it goes.
pub struct Loader {
    mark: Mark,
    /// When the mark came in (its `hm-pop`), and when the title (and, from
    /// nothing, the mark) starts fading in.
    shown_at: f64,
    since: f64,
    /// Where the mark was on the home screen — place, scale, dotted ground —
    /// and when it set off from there.
    from: Option<((Rect, f32, Rect), f64)>,
    gone: Option<f64>,
}

const LOADER_DELAY_S: f64 = 0.12;

/// The mark's width in the middle, of the home screen's.
const LOADER_SCALE: f32 = 0.8;

/// How much bigger it is when it has left.
const LOADER_OUT: f32 = 0.06;

/// `.overlay-title`: --fs-md at 550, -0.012em.
const LOADER_TITLE: f32 = 14.0;

impl Loader {
    pub fn new(now: f64) -> Loader {
        let shown_at = now + LOADER_DELAY_S;
        Loader { mark: Mark::new(shown_at, LOADING_PACE), shown_at, since: shown_at, from: None, gone: None }
    }

    /// Paints it in `area`, saying `title`, while `done` is false and
    /// --dur after; false once it has left.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, area: Rect, title: &str, done: bool) -> bool {
        let now = ui.input(|i| i.time);
        if done && self.gone.is_none() {
            self.gone = Some(now);
        }
        let out = self.gone.map_or(0.0, |t| kit::progress(ui, now, t, 0.0, kit::DUR, kit::ease));
        if out >= 1.0 {
            return false;
        }
        if self.from.is_none() && now < self.since {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(self.since - now));
            return true;
        }
        let title_in = kit::progress(ui, now, self.since, 0.0, kit::DUR, kit::ease);
        // From the home screen the mark is there already.
        let came = if self.from.is_some() { 1.0 } else { title_in };
        let w = MARK_W.min(area.width() - 96.0) * LOADER_SCALE;
        let middle = Rect::from_center_size(area.center() - vec2(0.0, 24.0), vec2(w, MARK_H * w / MARK_W));
        let (mut mark, mut scale, mut ground) = (middle, w / MARK_W, Rect::from_center_size(middle.center(), vec2((area.width() - 32.0).min(1600.0), middle.height() + 200.0)));
        if let Some(((m, s, g), set_off)) = self.from {
            let t = kit::progress(ui, now, set_off, kit::DUR, kit::DUR_MORPH, kit::ease_morph);
            (mark, scale, ground) = (m.lerp_towards(&mark, t), s + (scale - s) * t, g.lerp_towards(&ground, t));
        }
        let grow = 1.0 + LOADER_OUT * out;
        (mark, scale) = (Rect::from_center_size(mark.center(), mark.size() * grow), scale * grow);
        let mut pic = ui.new_child(egui::UiBuilder::new().max_rect(area));
        pic.multiply_opacity(came * (1.0 - out));
        dotted_ground(pic.painter(), p, ground);
        paint_mark(&mut pic, p, &mut self.mark, self.shown_at, mark, scale);
        let mut job = egui::text::LayoutJob::default();
        job.append(title, 0.0, egui::TextFormat { font_id: sans(LOADER_TITLE, 550), color: p.text, extra_letter_spacing: -0.012 * LOADER_TITLE, ..Default::default() });
        let mut painter = pic.painter().clone();
        painter.multiply_opacity(if came > 0.0 { title_in / came } else { 0.0 });
        let g = painter.layout_job(job);
        painter.galley(pos2(mark.center().x - g.size().x / 2.0, mark.bottom() + 24.0), g, p.text);
        match self.mark.still_until(now) {
            None => ui.ctx().request_repaint(),
            Some(t) => ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((t - now).max(0.0))),
        }
        true
    }
}

/// home.js's MARK: per layer, the kind and the length of each card's name.
const MARK: [(&str, &[f32]); 7] = [
    ("dataset", &[0.7, 0.5, 0.62]),
    ("recipe", &[0.45, 0.55]),
    ("dataset", &[0.6, 0.72, 0.5, 0.66]),
    ("recipe", &[0.5, 0.42, 0.56]),
    ("dataset", &[0.66, 0.54, 0.7]),
    ("recipe", &[0.48, 0.4]),
    ("dataset", &[0.62, 0.74]),
];
const MARK_LINKS: [&[(usize, usize)]; 6] = [
    &[(0, 0), (1, 0), (1, 1), (2, 1)],
    &[(0, 0), (0, 1), (1, 2), (1, 3)],
    &[(0, 0), (1, 0), (1, 1), (2, 1), (3, 2)],
    &[(0, 0), (1, 1), (2, 1), (2, 2)],
    &[(0, 0), (1, 0), (2, 1)],
    &[(0, 0), (1, 1)],
];
const CARD_W: f32 = 108.0;
const CARD_H: f32 = 30.0;
const COL: f32 = 164.0;
const ROW: f32 = 46.0;
const MARK_PAD: f32 = 6.0;
const MARK_W: f32 = 6.0 * COL + CARD_W + 2.0 * MARK_PAD;
const MARK_H: f32 = 3.0 * ROW + CARD_H + 2.0 * MARK_PAD;
/// The tour's cards.
const TOUR: [(usize, usize); 14] = [(2, 1), (0, 0), (6, 1), (3, 2), (1, 0), (4, 1), (2, 3), (5, 0), (0, 2), (3, 0), (4, 2), (2, 0), (6, 0), (1, 1)];

/// How the mark goes from one lineage to the next, in seconds: when the
/// first lights, how long each holds, the rest between two, and a hop's
/// delay and a route's drawing.
#[derive(Clone, Copy)]
struct Pace {
    first: f64,
    hold: f64,
    rest: f64,
    hop: f64,
    draw: f64,
}

/// home.js's: flow.js's wave slowed down two and a half times.
const HOME_PACE: Pace = Pace { first: 1.6, hold: 4.2, rest: 1.1, hop: 0.16 * 2.5, draw: 0.4 * 2.5 };

/// While a flow is read: the wave's own pace, from the moment the cards are
/// in, the next lineage soon after — something drawn all the time it takes.
const LOADING_PACE: Pace = Pace { first: 0.55, hold: 1.3, rest: 0.2, hop: 0.16, draw: 0.4 };

fn mark_y(layer: usize, row: usize) -> f32 {
    let tall = 3.0 * ROW + CARD_H;
    (tall - (MARK[layer].1.len() - 1) as f32 * ROW - CARD_H) / 2.0 + row as f32 * ROW
}

/// `--hm-fade`: what a card or a line takes to light, step back or let go.
const HM_FADE_S: f64 = 0.7;

/// Every card of the mark, layer after layer.
fn cards() -> impl Iterator<Item = (usize, usize)> {
    (0..MARK.len()).flat_map(|l| (0..MARK[l].1.len()).map(move |j| (l, j)))
}

/// A `transition` over --hm-fade on --hm-ease: from wherever the value is
/// when its target changes, `delay` later.
#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    at: f64,
}

impl Fade {
    const fn still(v: f32) -> Fade {
        Fade { from: v, to: v, at: 0.0 }
    }

    fn value(&self, now: f64) -> f32 {
        self.from + (self.to - self.from) * hm_ease(((now - self.at) / HM_FADE_S) as f32)
    }

    fn moving(&self, now: f64) -> bool {
        self.from != self.to && now < self.at + HM_FADE_S
    }

    fn set(&mut self, to: f32, now: f64, delay: f64) {
        if to != self.to {
            *self = Fade { from: self.value(now), to, at: now + delay };
        }
    }
}

/// What the mark's one timer does next: light the tour's next card, or let
/// go of the lineage on screen.
#[derive(Clone, Copy)]
enum Next {
    Tick,
    Clear,
}

/// The mark as home.js's `mark()` keeps it, in classes and timers.
struct Mark {
    pace: Pace,
    /// The card whose lineage is on screen, and when it was lit.
    shown: Option<(usize, usize)>,
    lit_at: f64,
    next: Option<(f64, Next)>,
    step: usize,
    /// The card under the pointer.
    over: Option<(usize, usize)>,
    /// Per card, layer after layer: its opacity, and how lit it is.
    cards: Vec<(Fade, Fade)>,
    /// Per link: its line's opacity, its lit route's, and when that route
    /// starts drawing after `lit_at` and whether backwards — none, whole.
    links: Vec<(Fade, Fade, Option<(f64, bool)>)>,
}

impl Mark {
    fn new(now: f64, pace: Pace) -> Mark {
        let links = MARK_LINKS.iter().map(|l| l.len()).sum();
        Mark {
            pace,
            shown: None,
            lit_at: 0.0,
            next: Some((now + pace.first, Next::Tick)),
            step: 0,
            over: None,
            cards: vec![(Fade::still(1.0), Fade::still(0.0)); cards().count()],
            links: vec![(Fade::still(1.0), Fade::still(0.0), None); links],
        }
    }

    /// The pointer, then the timer. Pointing at a card draws its lineage,
    /// kept if the tour is already showing it; leaving the cards lets go
    /// 160 ms later, and the tour picks up after its rest.
    fn step(&mut self, now: f64, over: Option<(usize, usize)>) {
        if over != self.over {
            match over {
                Some(c) => {
                    self.next = None;
                    if self.shown != Some(c) {
                        self.light(c, now);
                    }
                }
                None => self.next = Some((now + 0.16, Next::Clear)),
            }
            self.over = over;
        }
        if let Some((at, next)) = self.next
            && now >= at
        {
            self.next = match next {
                Next::Tick => {
                    self.light(TOUR[self.step % TOUR.len()], now);
                    self.step += 1;
                    Some((now + self.pace.hold, Next::Clear))
                }
                Next::Clear => {
                    self.clear(now);
                    Some((now + self.pace.rest, Next::Tick))
                }
            };
        }
    }

    /// `light`: the lineage's routes draw again, the rest steps back, and
    /// each card lights as the first route reaches it.
    fn light(&mut self, origin: (usize, usize), now: f64) {
        let l = lineage(origin, self.pace);
        let ids = MARK_LINKS.iter().enumerate().flat_map(|(i, pairs)| pairs.iter().map(move |&(a, b)| (i, a, b)));
        for ((line, lit, draw), (i, a, b)) in self.links.iter_mut().zip(ids) {
            *draw = l.edge(i, a, b);
            line.set(if draw.is_some() { 1.0 } else { 0.22 }, now, 0.0);
            // `.hm-lit.on` has no transition on the way in.
            if draw.is_some() {
                *lit = Fade::still(1.0);
            } else {
                lit.set(0.0, now, 0.0);
            }
        }
        for ((opacity, lit), (i, j)) in self.cards.iter_mut().zip(cards()) {
            match l.card(i, j) {
                Some(at) => {
                    opacity.set(1.0, now, 0.0);
                    lit.set(1.0, now, at);
                }
                None => {
                    opacity.set(0.22, now, 0.0);
                    lit.set(0.0, now, 0.0);
                }
            }
        }
        self.shown = Some(origin);
        self.lit_at = now;
    }

    /// `None` while something moves; else when the timer next changes it.
    fn still_until(&self, now: f64) -> Option<f64> {
        let fading = self.cards.iter().any(|(o, l)| o.moving(now) || l.moving(now))
            || self.links.iter().any(|(line, lit, draw)| line.moving(now) || lit.moving(now) || draw.is_some_and(|(start, _)| now < self.lit_at + start + self.pace.draw));
        if fading { None } else { Some(self.next.map_or(f64::INFINITY, |(at, _)| at)) }
    }

    /// `clear`: everything goes back over --hm-fade, the routes fading out
    /// as they are.
    fn clear(&mut self, now: f64) {
        self.shown = None;
        for (line, lit, _) in &mut self.links {
            line.set(1.0, now, 0.0);
            lit.set(0.0, now, 0.0);
        }
        for (opacity, lit) in &mut self.cards {
            opacity.set(1.0, now, 0.0);
            lit.set(0.0, now, 0.0);
        }
    }
}

/// A card's lineage in the mark: the hops to every card downstream and
/// upstream, which say when each edge starts drawing and each card lights.
struct MarkLineage {
    pace: Pace,
    down: std::collections::HashMap<(usize, usize), usize>,
    up: std::collections::HashMap<(usize, usize), usize>,
}

fn lineage(origin: (usize, usize), pace: Pace) -> MarkLineage {
    let links: Vec<((usize, usize), (usize, usize))> = MARK_LINKS.iter().enumerate().flat_map(|(i, pairs)| pairs.iter().map(move |&(a, b)| ((i, a), (i + 1, b)))).collect();
    let hops = |forward: bool| {
        let mut seen = std::collections::HashMap::from([(origin, 0)]);
        let mut queue = std::collections::VecDeque::from([origin]);
        while let Some(id) = queue.pop_front() {
            for &(from, to) in &links {
                let (at, next) = if forward { (from, to) } else { (to, from) };
                if at == id && !seen.contains_key(&next) {
                    seen.insert(next, seen[&id] + 1);
                    queue.push_back(next);
                }
            }
        }
        seen
    };
    MarkLineage { pace, down: hops(true), up: hops(false) }
}

impl MarkLineage {
    /// When the edge from layer `i` starts drawing and whether it draws
    /// backwards; `None` for an edge off the lineage.
    fn edge(&self, i: usize, a: usize, b: usize) -> Option<(f64, bool)> {
        let (from, to) = ((i, a), (i + 1, b));
        if self.down.contains_key(&from) && self.down.contains_key(&to) {
            return Some((self.down[&from] as f64 * self.pace.hop, false));
        }
        if self.up.contains_key(&to) && self.up.contains_key(&from) {
            return Some((self.up[&to] as f64 * self.pace.hop, true));
        }
        None
    }

    /// When the card lights, `None` for a card off the lineage.
    fn card(&self, l: usize, j: usize) -> Option<f64> {
        let id = (l, j);
        let mut at: Option<f64> = (self.down.get(&id) == Some(&0)).then_some(0.0);
        for (i, pairs) in MARK_LINKS.iter().enumerate() {
            for &(a, b) in pairs.iter() {
                if let Some((start, back)) = self.edge(i, a, b) {
                    let reached = if back { (i, a) } else { (i + 1, b) };
                    if reached == id {
                        let t = start + self.pace.draw * 0.6;
                        at = Some(at.map_or(t, |x| x.min(t)));
                    }
                }
            }
        }
        at
    }
}

/// The first `t` of a polyline's length, from its start or from its end
/// (`back`), its last point placed between two of the flattened ones so that
/// the line grows smoothly however they are spread.
fn cut(pts: &[Pos2], t: f32, back: bool) -> Vec<Pos2> {
    let at = |i: usize| if back { pts[pts.len() - 1 - i] } else { pts[i] };
    let mut left = t * pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
    if pts.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(pts.len());
    out.push(at(0));
    for i in 1..pts.len() {
        let (a, b) = (at(i - 1), at(i));
        let d = a.distance(b);
        if left < d {
            out.push(a + (b - a) * (left / d));
            break;
        }
        left -= d;
        out.push(b);
    }
    out
}

/// `--hm-ease`, which is also flow.js's WAVE_EASE.
fn hm_ease(t: f32) -> f32 {
    kit::bezier(0.3, 0.7, 0.3, 1.0, t)
}

/// `greeting`: the name DSS shows for the key's owner, as DSS writes it.
fn greeting(r: &ProjectsResponse) -> String {
    r.me.as_ref().map_or(String::new(), |m| format!("{}, {}", tr("Hello", "Bonjour"), if m.name.is_empty() { &m.login } else { &m.name }))
}

/// The hero's ground: the flow's dots, 24 px apart, fading towards the edge
/// of an ellipse as `mask-image: radial-gradient(closest-side, #000 40%,
/// transparent)` does.
fn dotted_ground(painter: &egui::Painter, p: &Palette, r: Rect) {
    let c = r.center();
    let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
    let base = p.text_faint.gamma_multiply(0.52);
    let x0 = c.x - (rx / 24.0).floor() * 24.0;
    let y0 = c.y - (ry / 24.0).floor() * 24.0;
    let mut y = y0;
    while y <= r.bottom() {
        let mut x = x0;
        while x <= r.right() {
            let d = (((x - c.x) / rx).powi(2) + ((y - c.y) / ry).powi(2)).sqrt();
            let a = 1.0 - ((d - 0.4) / 0.6).clamp(0.0, 1.0);
            if a > 0.0 {
                painter.circle_filled(pos2(x, y), 1.0, base.gamma_multiply(a));
            }
            x += 24.0;
        }
        y += 24.0;
    }
}

/// `.home-section-head`: the title, 30 px high. Answers where its count
/// goes, 8 px after it.
fn section_head(painter: &egui::Painter, p: &Palette, left: f32, y: f32, title: &str) -> f32 {
    let font = sans(14.0, 600);
    let tw = painter.layout_no_wrap(title.to_string(), font.clone(), p.text).size().x;
    painter.text(pos2(left, y + 15.0), Align2::LEFT_CENTER, title, font, p.text);
    left + tw + 8.0
}

/// `.home-tour`: the invitation, until it is answered.
/// Answers where it ends, and « Take the tour » pressed.
fn tour_invite(ui: &mut egui::Ui, server: &Server, p: &Palette, left: f32, w: f32, y: f32) -> (f32, bool) {
    let painter = ui.painter().clone();
    let r = Rect::from_min_size(pos2(left, y), vec2(w, 73.0));
    painter.rect(r, kit::RADIUS + 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    painter.text(pos2(r.left() + 18.0, r.top() + 14.0 + 10.0), Align2::LEFT_CENTER, tr("First time here?", "Première fois ici ?"), sans(14.0, 600), p.text);
    painter.text(
        pos2(r.left() + 18.0, r.top() + 14.0 + 20.0 + 3.0 + 9.5),
        Align2::LEFT_CENTER,
        tr("A two-minute tour, on one of your projects: the flow, the lineage, the code, the search.", "Une visite de deux minutes, sur un de vos projets : le flow, le lineage, le code, la recherche."),
        sans(13.0, 400),
        p.text_dim,
    );
    let font = sans(13.0, 450);
    let width = |t: &str| 1.0 + 9.0 + painter.layout_no_wrap(t.to_string(), font.clone(), p.text).size().x + 9.0 + 1.0;
    let (go_label, later_label) = (tr("Take the tour", "Faire la visite"), tr("Later", "Plus tard"));
    let go_w = width(go_label);
    let go = Rect::from_min_size(pos2(r.right() - 14.0 - go_w, r.center().y - 13.5), vec2(go_w, 27.0));
    let later_w = width(later_label);
    let later = Rect::from_min_size(pos2(go.left() - 8.0 - later_w, go.top()), vec2(later_w, 27.0));
    // `.btn`'s hover comes in over --dur.
    let id = ui.scope_id().with("tour-later");
    let lr = ui.interact(later, id, Sense::click());
    let h = kit::fade(ui, id, lr.hovered());
    painter.rect_filled(later, kit::RADIUS_SM, if lr.is_pointer_button_down_on() { p.bg_active } else { p.bg_hover.gamma_multiply(h) });
    painter.text(later.center(), Align2::CENTER_CENTER, later_label, font.clone(), kit::mix(p.text_dim, p.text, h));
    if lr.clicked() {
        let _ = server.prefs.set(super::tour::PREF, Some("later".into()));
    }
    let id = ui.scope_id().with("tour-go");
    let gr = ui.interact(go, id, Sense::click());
    let h = kit::fade(ui, id, gr.hovered());
    painter.rect_filled(go, kit::RADIUS_SM, kit::mix(p.accent, kit::accent_hover(p), h));
    painter.text(go.center(), Align2::CENTER_CENTER, go_label, sans(13.0, 500), Color32::WHITE);
    if gr.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (r.bottom(), gr.clicked())
}

/// `avatar`: initials on a tint of one of five colours, picked by the login.
fn avatar(painter: &egui::Painter, p: &Palette, c: Pos2, size: f32, login: &str, name: &str) {
    let mut h: i32 = 0;
    for ch in login.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(ch as i32);
    }
    let hues = [p.node_dataset, p.node_folder, p.node_model, p.node_streaming, p.accent];
    let hue = hues[(h.unsigned_abs() as usize) % hues.len()];
    painter.circle_filled(c, size / 2.0, hue.gamma_multiply(0.2));
    let initials: String = name.split(|ch: char| ch.is_whitespace() || "._-".contains(ch)).filter(|w| !w.is_empty()).take(2).filter_map(|w| w.chars().next()).collect::<String>().to_uppercase();
    painter.text(c, Align2::CENTER_CENTER, initials, sans(11.0, 600), hue);
}

/// `owner`: the avatar and the name, "you" for the key's own projects.
fn owner(painter: &egui::Painter, p: &Palette, left_mid: Pos2, size: f32, font_size: f32, pr: &Project, me: &str, room: f32) {
    let who = if pr.owner_name.is_empty() { &pr.owner_login } else { &pr.owner_name };
    if who.is_empty() {
        return;
    }
    let mine = !me.is_empty() && pr.owner_login == me;
    avatar(painter, p, left_mid + vec2(size / 2.0, 0.0), size, if pr.owner_login.is_empty() { who } else { &pr.owner_login }, who);
    let label = if mine { tr("you", "vous") } else { who.as_str() };
    let font = sans(font_size, 400);
    let text = super::canvas::truncate(label, room - size - 8.0, |s| painter.layout_no_wrap(s.to_string(), font.clone(), p.text).size().x);
    painter.text(left_mid + vec2(size + 8.0, 0.0), Align2::LEFT_CENTER, text, font, if mine { p.text_faint } else { p.text_dim });
}

/// `.home-tile`: a project last opened, its foot painted by `foot_painter` (which
/// fades in with the listing), its hover coming in over --dur.
#[allow(clippy::too_many_arguments)]
fn tile(ui: &mut egui::Ui, painter: &egui::Painter, foot_painter: &egui::Painter, p: &Palette, r: Rect, pr: &Project, me: &str) -> bool {
    let id = ui.scope_id().with(("tile", &pr.key));
    let resp = ui.interact(r, id, Sense::click());
    let h = kit::fade(ui, id, resp.hovered());
    painter.rect(r, kit::RADIUS + 3.0, kit::mix(p.bg_panel, p.bg_hover, h), Stroke::new(1.0, kit::mix(p.border, p.border_strong, h)), egui::StrokeKind::Inside);
    let inner = r.shrink2(vec2(17.0, 15.0));
    let name = if pr.name.is_empty() { &pr.key } else { &pr.name };
    painter.text(pos2(inner.left(), inner.top() + 10.0), Align2::LEFT_CENTER, name, sans(14.0, 600), p.text);
    let foot = inner.top() + 20.0 + 8.0 + 11.0;
    let when = (pr.modified_on > 0).then(|| ago(chrono::Utc::now().timestamp_millis() - pr.modified_on)).unwrap_or_default();
    let ww = painter.layout_no_wrap(when.clone(), sans(12.0, 400), p.text_faint).size().x;
    owner(foot_painter, p, pos2(inner.left(), foot), 22.0, 12.0, pr, me, inner.width() - ww - 8.0);
    foot_painter.text(pos2(inner.right(), foot), Align2::RIGHT_CENTER, when, sans(12.0, 400), p.text_faint);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// `.home-row`: name, owner, when, in a grid of 1fr 200 84.
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, r: Rect, pr: &Project, me: &str, q: &str, active: bool) -> bool {
    // The background goes to the hover's, or the cursor's, over --dur; the
    // cursor's bar (a box-shadow) comes at once.
    let id = ui.scope_id().with(("row", &pr.key));
    let resp = ui.interact(r, id, Sense::click());
    let h = kit::fade(ui, id, resp.hovered());
    let a = kit::fade(ui, id.with("active"), active);
    painter.rect_filled(r, 0.0, kit::mix(p.bg_hover.gamma_multiply(h), p.accent_soft, a));
    if active {
        painter.rect_filled(Rect::from_min_size(r.min, vec2(2.0, r.height())), 0.0, p.accent);
    }
    let inner = r.shrink2(vec2(20.0, 10.0));
    let when_x = inner.right() - 84.0;
    let owner_x = when_x - 20.0 - 200.0;
    let name = if pr.name.is_empty() { &pr.key } else { &pr.name };
    let font = sans(14.0, 500);
    let room = owner_x - 20.0 - inner.left();
    let shown = super::canvas::truncate(name, room, |s| painter.layout_no_wrap(s.to_string(), font.clone(), p.text).size().x);
    // `highlight`: the query marked in the name.
    if !q.is_empty()
        && let Some(i) = shown.to_lowercase().find(q)
        && shown.is_char_boundary(i)
        && shown.is_char_boundary(i + q.len())
    {
        let before = painter.layout_no_wrap(shown[..i].to_string(), font.clone(), p.text).size().x;
        let hit = painter.layout_no_wrap(shown[i..i + q.len()].to_string(), font.clone(), p.text).size().x;
        painter.rect_filled(Rect::from_min_size(pos2(inner.left() + before, r.center().y - 9.0), vec2(hit, 18.0)), 2.0, p.accent_soft);
    }
    painter.text(pos2(inner.left(), r.center().y), Align2::LEFT_CENTER, shown, font, p.text);
    owner(painter, p, pos2(owner_x, r.center().y), 24.0, 13.0, pr, me, 200.0);
    if pr.modified_on > 0 {
        painter.text(pos2(inner.right(), r.center().y), Align2::RIGHT_CENTER, ago(chrono::Utc::now().timestamp_millis() - pr.modified_on), sans(12.0, 400), p.text_faint);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

pub(crate) fn read(server: &Server, ctx: &egui::Context, instance: &str) -> Task<Result<ProjectsResponse, String>> {
    let (server, instance) = (server.clone(), instance.to_string());
    Task::spawn(ctx, async move { server.projects(&instance).await.map_err(|e| format!("{e:#}")) })
}

/// How long ago, as the landing page says it.
fn ago(ms: i64) -> String {
    let min = (ms.max(0) as f64) / 60000.0;
    if min < 1.0 {
        return tr("just now", "à l'instant").into();
    }
    if min < 60.0 {
        return tr(format!("{} min ago", min.round()), format!("il y a {} min", min.round()));
    }
    let h = min / 60.0;
    if h < 24.0 {
        return tr(format!("{} h ago", h.round()), format!("il y a {} h", h.round()));
    }
    let d = (h / 24.0).round();
    if d == 1.0 {
        return tr("yesterday", "hier").into();
    }
    if d < 31.0 {
        return tr(format!("{d} d ago"), format!("il y a {d} j"));
    }
    if d < 365.0 {
        let m = (d / 30.0).round();
        return tr(format!("{m} month{} ago", if m > 1.0 { "s" } else { "" }), format!("il y a {m} mois"));
    }
    let y = (d / 365.0).round();
    let s = if d >= 730.0 { "s" } else { "" };
    tr(format!("{y} year{s} ago"), format!("il y a {y} an{s}"))
}
