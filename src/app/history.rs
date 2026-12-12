//! An object's history in the editor's place for the
//! code: the saves that touched it with the bundles among them, the two
//! questions a save answers, and what changed, in the comparison's rows.
//! Putting an old version back is the host's; this view only says which.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, Vec2, pos2, vec2};

use super::Task;
use super::highlight;
use super::kit::{self, Skeleton};
use super::theme::{Palette, mono, sans};
use crate::dss::diff::DiffLine;
use crate::dss::history::FilePatch;
use crate::ui::Server;
use crate::ui::history::{BundlePoint, HistoryDiffResponse, HistoryResponse, history_diff};


const ARM_S: f64 = 6.0;

/// A patch's line: 13 px code, 1.55 apart; a folded run's is its
/// 11 px words', its gutter being empty.
const LINE: f32 = 13.0 * 1.55;
const FOLD: f32 = 11.0 * 1.55;
/// A row, a separator with its margins, the bar.
const ROW: f32 = 4.0 + 12.0 * 1.45 + 4.0;
const SEP: f32 = 7.0 + 3.0 + 11.0 * 1.45 + 3.0 + 7.0;
const BAR: f32 = 7.0 + 28.0 + 7.0 + 1.0;
/// 10 px, a 12 px line 1.55 apart, 4 px.
const FILE: f32 = 10.0 + 12.0 * 1.55 + 4.0;

/// What a patch's numbers are numbered against.
#[derive(Clone, Copy, PartialEq)]
enum Label {
    Commit,
    Since,
    Bundle,
}

enum Patch {
    Reading(Label, Task<Result<HistoryDiffResponse, String>>, f64),
    Said(String, bool),
    Diff(Label, HistoryDiffResponse),
}

pub struct History {
    instance: String,
    project: String,
    kind: String,
    pub name: String,
    recipe_type: String,
    read: Task<Result<HistoryResponse, String>>,
    since: f64,
    h: Option<Result<HistoryResponse, String>>,
    /// The save chosen, or the bundle whose separator is.
    selected: Option<String>,
    bundle: Option<BundlePoint>,
    /// "Since this version" rather than "This save".
    since_mode: bool,
    patch: Patch,
    armed: Option<f64>,
    /// The host is putting a version back: the button waits.
    pub restoring: bool,
    list_y: f32,
    scroll: Vec2,
}

impl History {
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str, kind: &str, name: &str, recipe_type: &str) -> History {
        let (s, i, p, k, n, t) = (server.clone(), instance.to_string(), project.to_string(), kind.to_string(), name.to_string(), recipe_type.to_string());
        let read = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            s.object_history(&client, &p, &k, &n, &t).await.map_err(|(_, e)| e.said())
        });
        History {
            instance: instance.into(),
            project: project.into(),
            kind: kind.into(),
            name: name.into(),
            recipe_type: recipe_type.into(),
            read,
            since: ctx.input(|i| i.time),
            h: None,
            selected: None,
            bundle: None,
            since_mode: false,
            patch: Patch::Said(String::new(), false),
            armed: None,
            restoring: false,
            list_y: 0.0,
            scroll: Vec2::ZERO,
        }
    }

    fn read_diff(&mut self, server: &Server, ctx: &egui::Context, from: &str, to: &str, label: Label) {
        let Some(Ok(h)) = &self.h else { return };
        let (s, i, p, k, n, t) = (server.clone(), self.instance.clone(), self.project.clone(), self.kind.clone(), self.name.clone(), self.recipe_type.clone());
        let (from, to, files) = (from.to_string(), to.to_string(), h.files.clone());
        let task = Task::spawn(ctx, async move {
            let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
            history_diff(&client, &p, &k, &n, &t, &from, &to, &files).await.map_err(|(_, e)| e.error)
        });
        self.patch = Patch::Reading(label, task, ctx.input(|i| i.time));
        self.scroll = Vec2::ZERO;
    }

    /// `select`: a save, and the question asked of it.
    fn select(&mut self, server: &Server, ctx: &egui::Context, id: String, since_mode: bool) {
        let Some(Ok(h)) = &self.h else { return };
        let newest = h.commits[0].id.clone();
        self.selected = Some(id.clone());
        self.bundle = None;
        self.since_mode = since_mode;
        self.armed = None;
        if !since_mode {
            self.read_diff(server, ctx, &id, "", Label::Commit);
        } else if newest == id {
            self.patch = Patch::Said(tr("This is the most recent version: nothing changed since.", "C'est la version la plus récente : rien n'a changé depuis.").into(), false);
        } else {
            self.read_diff(server, ctx, &id, &newest, Label::Since);
        }
    }

    /// What changed after a bundle, or that nothing did.
    fn since_bundle(&mut self, server: &Server, ctx: &egui::Context, b: BundlePoint) {
        let Some(Ok(h)) = &self.h else { return };
        let newest = h.commits.first().map(|c| c.id.clone());
        self.selected = None;
        self.armed = None;
        if let Some(newest) = newest.filter(|_| b.since > 0) {
            self.read_diff(server, ctx, &b.commit, &newest, Label::Bundle);
        } else {
            self.patch = Patch::Said(tr(format!("Nothing changed in this object since bundle {}.", b.id), format!("Rien n'a changé dans cet objet depuis le bundle {}.", b.id)), false);
        }
        self.bundle = Some(b);
    }

    /// The version the button would put back, and how the
    /// note names it.
    fn target(&self) -> Option<(String, String)> {
        let Some(Ok(h)) = &self.h else { return None };
        if let Some(id) = &self.selected {
            let c = h.commits.iter().find(|c| &c.id == id)?;
            return Some((c.id.clone(), tr(format!("{} by {}", when(c.time), who(h, &c.author)), format!("{} de {}", when(c.time), who(h, &c.author)))));
        }
        self.bundle.as_ref().map(|b| (b.commit.clone(), format!("{} (bundle {})", when(b.time), b.id)))
    }

    /// Draws the view over `area`. `dirty` is whether the code the button
    /// would replace is unsaved, `None` when nothing can be put back.
    /// Answers the version to put back, and how to name it.
    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, area: Rect, dirty: Option<bool>) -> Option<(String, String)> {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        if self.h.is_none()
            && let Some(got) = self.read.ready()
        {
            self.h = Some(std::mem::replace(got, Err(String::new())));
            // The first question asked is what changed since the last
            // deployment, so that is where the view opens when there is one.
            if let Some(Ok(h)) = &self.h {
                match h.last_bundle.clone() {
                    Some(b) if b.since > 0 => self.since_bundle(server, &ctx, b),
                    _ => {
                        if let Some(c) = h.commits.first() {
                            let id = c.id.clone();
                            self.select(server, &ctx, id, false);
                        }
                    }
                }
            }
        }
        if let Patch::Reading(label, task, _) = &mut self.patch
            && let Some(got) = task.ready()
        {
            let label = *label;
            self.patch = match std::mem::replace(got, Err(String::new())) {
                Ok(d) => Patch::Diff(label, d),
                Err(e) => Patch::Said(e, true),
            };
        }
        if self.armed.is_some_and(|t| now - t >= ARM_S) {
            self.armed = None;
        }
        if let Some(t) = self.armed {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(ARM_S - (now - t)));
        }

        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, p.bg_panel);
        let (left, w) = (area.left(), area.width());
        let h = match &self.h {
            None => {
                let y = kit::note(&painter, p, left, area.top(), w, &tr(format!("Reading the history of {}…", self.name), format!("Lecture de l'historique de {}…", self.name)), false);
                Skeleton::List.paint(ui, &painter, p, left, y, w, self.since);
                return None;
            }
            Some(Err(e)) => {
                kit::note(&painter, p, left, area.top(), w, e, true);
                return None;
            }
            Some(Ok(h)) => h,
        };
        let mut asked = None;
        let mut clicked: Option<Click> = None;

        // The notes, then the last bundle.
        let mut y = area.top();
        let mut notes = vec![];
        if !h.note.is_empty() {
            notes.push((h.note.as_str(), true));
        }
        if h.uncommitted {
            notes.push((tr("The project has changes not committed yet: the last save listed is not quite what is on screen.", "Le projet a des modifications pas encore commitées : la dernière sauvegarde listée n'est pas tout à fait ce qui est à l'écran."), false));
        }
        for (text, warn) in notes {
            y = hist_note(&painter, p, left, y, w, text, warn);
        }
        let bundle_top = y;
        let (bundle_h, bundle_button) = match &h.last_bundle {
            Some(b) => {
                let since = if b.since > 0 { tr(format!("{} save{} of this object since", b.since, plural(b.since)), format!("{} sauvegarde{} de cet objet depuis", b.since, plural(b.since))) } else { tr("nothing changed here since", "rien n'a changé ici depuis").into() };
                let job = rich(&[(tr("Last bundle ", "Dernier bundle "), false), (&b.id, true), (&format!(" · {} · {since}", when(b.time)), false)], 12.0, p.text_dim, p.text);
                let g = painter.layout_job(job);
                let tall = if b.since > 0 { 20.0 } else { 12.0 * 1.45 };
                painter.galley(pos2(left + 14.0, y + 8.0 + (tall - g.size().y) / 2.0), g, p.text_dim);
                (8.0 + tall + 8.0 + 1.0, b.since > 0)
            }
            None => {
                let text = if h.bundle_note.is_empty() { tr("No bundle found.", "Aucun bundle trouvé.") } else { &h.bundle_note };
                // The hint's 6 px on top, which the row keeps.
                painter.text(pos2(left + 14.0, y + 8.0 + 6.0 + 12.0 * 1.45 / 2.0), Align2::LEFT_CENTER, text, sans(12.0, 400), p.text_faint);
                (8.0 + 6.0 + 12.0 * 1.45 + 8.0 + 1.0, false)
            }
        };
        if bundle_button {
            let label = tr("See since the bundle", "Voir depuis le bundle");
            let bw = kit::tiny_width(&painter, p, label);
            let r = Rect::from_min_size(pos2(area.right() - 14.0 - bw, y + 8.0), vec2(bw, 20.0));
            if kit::tiny(ui, &painter, p, r, ui.make_persistent_id("hist-bundle"), label, false) {
                clicked = Some(Click::Bundle(h.last_bundle.clone().unwrap()));
            }
        }
        y = bundle_top + bundle_h;
        painter.hline(area.x_range(), y - 0.5, Stroke::new(1.0, p.border));

        // The list, sized to its content: at most 32 % of
        // the view and at least 60 px, and shrunk with the patch, in
        // proportion, when the two are taller than what is left.
        let list_content = if h.commits.is_empty() { 4.0 + 18.0 + 4.0 + 1.0 } else { 4.0 + h.commits.len() as f32 * ROW + seps(h).len() as f32 * SEP + 4.0 + 1.0 };
        let more_h = if h.more { 6.0 + 12.0 * 1.45 + 6.0 } else { 0.0 };
        let room = area.bottom() - y - more_h - BAR;
        let basis = list_content.min(0.32 * area.height()).max(60.0);
        let patch_content = self.patch_height(&painter, p, w);
        let over = basis + patch_content - room;
        let list_h = if over > 0.0 { (basis - over * basis / (basis + patch_content)).max(60.0) } else { basis };
        let list = Rect::from_min_size(pos2(left, y), vec2(w, list_h));
        if ui.rect_contains_pointer(list) {
            self.list_y -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.list_y = self.list_y.clamp(0.0, (list_content - list_h).max(0.0));
        {
            let lp = painter.with_clip_rect(list.with_max_y(list.bottom() - 1.0));
            let mut ly = list.top() + 4.0 - self.list_y;
            let seps = seps(h);
            let sep = |ui: &mut egui::Ui, ly: &mut f32, at: usize, clicked: &mut Option<Click>| {
                let Some((b, older)) = seps.iter().find(|(b, _)| b.since == at) else { return };
                *ly += 7.0;
                let r = Rect::from_min_size(pos2(left, *ly), vec2(w, SEP - 14.0));
                let resp = ui.interact(r.intersect(list), ui.make_persistent_id(("hist-sep", &b.id)), Sense::click());
                let on = self.selected.is_none() && self.bundle.as_ref().is_some_and(|x| x.id == b.id);
                if on {
                    lp.rect_filled(r, 0.0, p.accent.gamma_multiply(0.12));
                } else if resp.hovered() {
                    lp.rect_filled(r, 0.0, p.bg_hover);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let c = pos2(left + 17.0, r.center().y);
                lp.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -4.24), c + vec2(4.24, 0.0), c + vec2(0.0, 4.24), c + vec2(-4.24, 0.0)], p.accent, Stroke::NONE));
                let mut parts = vec![("bundle ".to_string(), false), (b.id.clone(), true), (format!(" · {}", when(b.time)), false)];
                if !older.is_empty() {
                    parts.push((tr(format!(" · +{} older", older.len()), format!(" · +{} plus ancien{}", older.len(), plural(older.len()))), false));
                }
                let parts: Vec<(&str, bool)> = parts.iter().map(|(t, b)| (t.as_str(), *b)).collect();
                let g = lp.layout_job(rich(&parts, 11.0, p.text_dim, p.text));
                let gw = g.size().x;
                lp.galley(pos2(left + 28.0, r.center().y - g.size().y / 2.0), g, p.text_dim);
                lp.hline((left + 28.0 + gw + 8.0)..=(r.right() - 14.0), r.center().y.floor() + 0.5, Stroke::new(1.0, p.border_strong));
                if resp.clicked() {
                    *clicked = Some(Click::Bundle((*b).clone()));
                }
                *ly += SEP - 7.0;
            };
            if h.commits.is_empty() {
                lp.text(pos2(left, ly + 9.0), Align2::LEFT_CENTER, tr("No save of this object in the project's history.", "Aucune sauvegarde de cet objet dans l'historique du projet."), sans(12.0, 400), p.text_faint);
            }
            for (i, c) in h.commits.iter().enumerate() {
                sep(ui, &mut ly, i, &mut clicked);
                let r = Rect::from_min_size(pos2(left, ly), vec2(w, ROW));
                let resp = ui.interact(r.intersect(list), ui.make_persistent_id(("hist-row", &c.id)), Sense::click());
                if self.selected.as_ref() == Some(&c.id) {
                    lp.rect_filled(r, 0.0, p.accent.gamma_multiply(0.12));
                } else if resp.hovered() {
                    lp.rect_filled(r, 0.0, p.bg_hover);
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let font = sans(12.0, 400);
                let mid = r.center().y;
                let mut x = left + 14.0;
                for (text, color) in [(when(c.time), p.text_faint), (who(h, &c.author).to_string(), p.text)] {
                    x = lp.text(pos2(x, mid), Align2::LEFT_CENTER, text, font.clone(), color).right() + 10.0;
                }
                let what = if c.summary.is_empty() { &c.message } else { &c.summary };
                let what = super::canvas::truncate(what, r.right() - 14.0 - x, |t| lp.layout_no_wrap(t.into(), font.clone(), p.text_dim).size().x);
                lp.text(pos2(x, mid), Align2::LEFT_CENTER, what, font, p.text_dim);
                if resp.clicked() {
                    clicked = Some(Click::Save(c.id.clone()));
                }
                ly += ROW;
            }
            if !h.commits.is_empty() {
                sep(ui, &mut ly, h.commits.len(), &mut clicked);
            }
        }
        painter.hline(area.x_range(), list.bottom() - 0.5, Stroke::new(1.0, p.border));
        y = list.bottom();
        if h.more {
            y = hist_note(&painter, p, left, y, w, &tr(format!("The {} most recent saves.", h.commits.len()), format!("Les {} sauvegardes les plus récentes.", h.commits.len())), false);
        }

        // The two questions, which numbers are which, the button.
        let bar = Rect::from_min_size(pos2(left, y), vec2(w, BAR));
        painter.hline(area.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border));
        // Nothing pressed only while a bundle is the question.
        let pressed = (self.selected.is_some() || self.bundle.is_none()).then_some(self.since_mode as usize);
        let (seg, mode) = kit::seg(ui, &painter, p, pos2(left + 14.0, bar.top() + 7.0), ui.make_persistent_id("hist-mode"), &[tr("This save", "Cette sauvegarde"), tr("Since this version", "Depuis cette version")], pressed);
        if let (Some(m), Some(id)) = (mode, &self.selected) {
            clicked = Some(Click::Mode(id.clone(), m == 1));
        }
        let mut head_right = area.right() - 14.0;
        if let Some(dirty) = dirty {
            let armed = self.armed.is_some();
            let label = if armed { tr("Replace the unsaved code", "Remplacer le code non enregistré") } else { tr("Restore this version", "Restaurer cette version") };
            let bw = kit::tiny_width(&painter, p, label);
            let r = Rect::from_min_size(pos2(area.right() - 14.0 - bw, bar.center().y - 11.0), vec2(bw, 20.0));
            head_right = r.left() - 10.0;
            if kit::tiny(ui, &painter, p, r, ui.make_persistent_id("hist-restore"), label, armed) && !self.restoring {
                match self.target() {
                    Some(_) if dirty && !armed => self.armed = Some(now),
                    Some(t) => {
                        self.armed = None;
                        self.restoring = true;
                        asked = Some(t);
                    }
                    None => {}
                }
            }
        }
        let head = match &self.patch {
            Patch::Diff(Label::Bundle, _) => Some((tr("now", "maintenant").to_string(), format!("bundle {}", self.bundle.as_ref().map_or("", |b| b.id.as_str())))),
            Patch::Diff(Label::Since, d) => Some((tr("now", "maintenant").to_string(), when(d.from.as_ref().map_or(0, |c| c.time)))),
            Patch::Diff(Label::Commit, _) => Some((tr("after", "après").to_string(), tr("before", "avant").to_string())),
            _ => None,
        };
        if let Some((a, b)) = head {
            let tail = if matches!(self.patch, Patch::Diff(Label::Commit, _)) { tr(" this save", " cette sauvegarde") } else { "" };
            let mut job = rich(&[(tr("Numbers: ", "Numéros : "), false), (&a, true), (tr(", then ", ", puis "), false), (&b, true), (tail, false)], 11.0, p.text_faint, p.text_dim);
            job.wrap = egui::text::TextWrapping { max_width: head_right - (seg.right() + 10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            let g = painter.layout_job(job);
            painter.galley(pos2(seg.right() + 10.0, bar.center().y - g.size().y / 2.0), g, p.text_faint);
        }

        // The rest, scrolling both ways under its gutter.
        let region = Rect::from_min_max(pos2(left, bar.bottom()), area.max);
        self.patch_ui(ui, &painter.with_clip_rect(region), p, region);

        match clicked {
            Some(Click::Save(id)) => {
                let mode = self.since_mode;
                self.select(server, &ctx, id, mode);
            }
            Some(Click::Mode(id, m)) => self.select(server, &ctx, id, m),
            Some(Click::Bundle(b)) => self.since_bundle(server, &ctx, b),
            None => {}
        }
        asked
    }

    /// The patch's content height, its 12 px under the last line included.
    fn patch_height(&self, painter: &egui::Painter, p: &Palette, w: f32) -> f32 {
        let note_h = |text: &str| kit::note(&painter.with_clip_rect(Rect::NOTHING), p, 0.0, 0.0, w - 28.0, text, false);
        12.0 + match &self.patch {
            Patch::Reading(..) => note_h(tr("Reading the diff…", "Lecture du diff…")) + Skeleton::Code.height(),
            Patch::Said(t, _) => note_h(t),
            Patch::Diff(label, d) => {
                let others = others(d, *label).map_or(0.0, |t| note_h(&t));
                if d.files.is_empty() { note_h(&nothing(*label)) + others } else { d.files.iter().map(|f| FILE + f.lines.iter().map(row_h).sum::<f32>()).sum::<f32>() + others }
            }
        }
    }

    fn patch_ui(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, region: Rect) {
        let w = region.width();
        let left = region.left();
        // The patch's own 14 px, which its notes add theirs to.
        let (inset, inner) = (left + 14.0, w - 28.0);
        let mut y = region.top() - self.scroll.y;
        let content = self.patch_height(painter, p, w);
        let mut widest = 0.0f32;
        let cw = painter.layout_no_wrap("0".into(), mono(13.0, 400), p.text).size().x;
        match &self.patch {
            Patch::Reading(_, _, since) => {
                y = kit::note(painter, p, inset, y, inner, tr("Reading the diff…", "Lecture du diff…"), false);
                Skeleton::Code.paint(ui, painter, p, inset, y, inner, *since);
            }
            Patch::Said(t, warn) => {
                kit::note(painter, p, inset, y, inner, t, *warn);
            }
            Patch::Diff(label, d) => {
                if d.files.is_empty() {
                    y = kit::note(painter, p, inset - self.scroll.x, y, inner, &nothing(*label), false);
                }
                // The gutter: as many digits as the largest number.
                let top = d.files.iter().flat_map(|f| &f.lines).map(|l| l.here.max(l.there)).max().unwrap_or(1).max(1);
                let gut = top.to_string().len() as f32 * cw;
                for f in &d.files {
                    y = file_ui(painter, p, region, y, f, gut, cw, self.scroll.x, &mut widest);
                }
                if let Some(t) = others(d, *label) {
                    kit::note(painter, p, inset - self.scroll.x, y, inner, &t, false);
                }
                widest += 52.0 + 2.0 * gut + 14.0;
            }
        }
        if ui.rect_contains_pointer(region) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            self.scroll -= d;
        }
        self.scroll.x = self.scroll.x.clamp(0.0, (widest - w).max(0.0));
        self.scroll.y = self.scroll.y.clamp(0.0, (content - region.height()).max(0.0));
    }
}

enum Click {
    Save(String),
    Mode(String, bool),
    Bundle(BundlePoint),
}

/// A file's name and count, held at the left, then its lines;
/// answers where it ends and widens `widest` to its longest line.
#[allow(clippy::too_many_arguments)]
fn file_ui(painter: &egui::Painter, p: &Palette, region: Rect, mut y: f32, f: &FilePatch, gut: f32, cw: f32, sx: f32, widest: &mut f32) -> f32 {
    let left = region.left();
    let mid = y + 10.0 + 12.0 * 1.55 / 2.0;
    let path = painter.text(pos2(left + 14.0, mid), Align2::LEFT_CENTER, &f.path, mono(12.0, 400), p.text_dim);
    painter.text(pos2(path.right() + 10.0, mid), Align2::LEFT_CENTER, format!("+{} −{}", f.added, f.removed), sans(12.0, 400), p.text_faint);
    y += FILE;
    let lang = if f.path.ends_with(".py") {
        "python"
    } else if f.path.ends_with(".sql") || f.path.ends_with(".hql") {
        "sql_query"
    } else if f.path.ends_with(".json") {
        "json"
    } else {
        ""
    };
    lines_ui(painter, p, region, y, &f.lines, gut, cw, sx, 8, |_| lang, widest)
}

/// The comparison's rows from `y`, each line's code coloured in the language
/// `lang` gives it, under the two numbers and the mark that stay at the left
/// while `sx` scrolls it; answers where they end and widens `widest`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lines_ui<'a>(painter: &egui::Painter, p: &Palette, region: Rect, mut y: f32, lines: &'a [DiffLine], gut: f32, cw: f32, sx: f32, tab: usize, lang: impl Fn(&'a DiffLine) -> &'a str, widest: &mut f32) -> f32 {
    let left = region.left();
    let code_x = left + 52.0 + 2.0 * gut;
    let code = painter.with_clip_rect(painter.clip_rect().intersect(Rect::from_min_max(pos2(code_x, region.top()), region.max)));
    for l in lines {
        let text = expand_tabs(&l.text, tab);
        *widest = widest.max(text.chars().count() as f32 * cw);
        let row = Rect::from_min_size(pos2(left, y), vec2(region.width(), row_h(l)));
        y += row.height();
        if row.bottom() < region.top() || row.top() > region.bottom() {
            continue;
        }
        let (tint, mark) = match l.kind.as_str() {
            "+" => (Some(p.ok.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.ok),
            "-" => (Some(p.danger.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.danger),
            _ => (None, p.text_faint),
        };
        if let Some(t) = tint {
            painter.rect_filled(row, 0.0, t);
        }
        let mid = row.center().y;
        let x0 = left + 14.0;
        let num = |n: usize, right: f32, color: Color32| {
            if n > 0 {
                painter.text(pos2(right, mid), Align2::RIGHT_CENTER, n.to_string(), mono(13.0, 400), color);
            }
        };
        num(l.here, x0 + gut, if l.kind == "+" { kit::mix(p.text_faint, p.ok, 0.7) } else { p.text_faint });
        num(l.there, x0 + 2.0 * gut + 8.0, if l.kind == "-" { kit::mix(p.text_faint, p.danger, 0.7) } else { p.text_faint });
        if l.kind == "@" {
            // A folded run is not code: 11 px, italic, faint.
            let mut job = egui::text::LayoutJob::single_section(text, egui::TextFormat { font_id: sans(11.0, 400), color: p.text_faint, italics: true, ..Default::default() });
            job.wrap.max_width = f32::INFINITY;
            let g = code.layout_job(job);
            code.galley(pos2(code_x - sx, mid - g.size().y / 2.0), g, p.text_faint);
            continue;
        }
        painter.text(pos2(x0 + 2.0 * gut + 16.0, mid), Align2::LEFT_CENTER, l.kind.trim(), mono(13.0, 400), mark);
        let mut job = egui::text::LayoutJob::default();
        let lang = lang(l);
        if lang.is_empty() {
            job.append(&text, 0.0, egui::TextFormat { font_id: mono(13.0, 400), color: p.text, ..Default::default() });
        } else {
            // Without the brackets' pairs: a line alone has half of them.
            for t in highlight::tokens(&text, lang) {
                let class = if matches!(t.class, highlight::Class::Bracket(_)) { highlight::Class::Plain } else { t.class };
                super::code::append_token(&mut job, &text[t.start..t.end], class, p, 13.0);
            }
        }
        let g = code.layout_job(job);
        code.galley(pos2(code_x - sx, mid - g.size().y / 2.0), g, p.text);
    }
    y
}

pub(crate) fn row_h(l: &DiffLine) -> f32 {
    if l.kind == "@" { FOLD } else { LINE }
}

/// A tab to the next multiple of `tab` columns, as `pre` sets it.
fn expand_tabs(t: &str, tab: usize) -> String {
    if !t.contains('\t') {
        return t.to_string();
    }
    let mut out = String::new();
    for c in t.chars() {
        if c == '\t' {
            let n = tab - out.chars().count() % tab;
            out.extend(std::iter::repeat_n(' ', n));
        } else {
            out.push(c);
        }
    }
    out
}

/// 6 px then 14 in, 12 px 1.45 apart, wrapping.
fn hist_note(painter: &egui::Painter, p: &Palette, left: f32, top: f32, w: f32, text: &str, warn: bool) -> f32 {
    let color = if warn { p.warn } else { p.text_faint };
    let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(text), egui::TextFormat { font_id: sans(12.0, 400), color, line_height: Some(12.0 * 1.45), extra_letter_spacing: kit::TRACK, ..Default::default() });
    job.wrap.max_width = w - 28.0;
    let g = painter.layout_job(job);
    let h = g.size().y;
    painter.galley(pos2(left + 14.0, top + 6.0), g, color);
    top + 6.0 + h + 6.0
}

/// Words in `plain`, the bold ones (550) in `bold`.
fn rich(parts: &[(&str, bool)], size: f32, plain: Color32, bold: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (text, b) in parts {
        let (weight, color) = if *b { (550, bold) } else { (400, plain) };
        job.append(text, 0.0, egui::TextFormat { font_id: sans(size, weight), color, ..Default::default() });
    }
    job
}

/// The bundles drawn between the saves: one line for those holding the same
/// version of the object, the newest named and the others counted.
fn seps(h: &HistoryResponse) -> Vec<(&BundlePoint, Vec<&BundlePoint>)> {
    let mut out: Vec<(&BundlePoint, Vec<&BundlePoint>)> = vec![];
    for b in &h.bundles {
        match out.iter_mut().find(|(x, _)| x.since == b.since) {
            Some((_, older)) => older.push(b),
            None => out.push((b, vec![])),
        }
    }
    out
}

fn who<'a>(h: &'a HistoryResponse, login: &'a str) -> &'a str {
    h.people.as_ref().and_then(|p| p.get(login)).map_or(login, String::as_str)
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

fn nothing(label: Label) -> String {
    let in_save = label == Label::Commit;
    tr(
        format!("Nothing changed in this object{}.", if in_save { " in this save" } else { "" }),
        format!("Rien n'a changé dans cet objet{}.", if in_save { " dans cette sauvegarde" } else { "" }),
    )
}

fn others(d: &HistoryDiffResponse, label: Label) -> Option<String> {
    let n = d.others;
    (n > 0).then(|| {
        let s = plural(n);
        let commit = label == Label::Commit;
        tr(
            format!("{n} other file{s} of the project {} changed in {}.", if n > 1 { "have" } else { "has" }, if commit { "this save" } else { "this interval" }),
            format!("{n} autre{s} fichier{s} du projet {} changé dans {}.", if n > 1 { "ont" } else { "a" }, if commit { "cette sauvegarde" } else { "cet intervalle" }),
        )
    })
}

/// `when`: a date the way the rest of the window says it.
fn when(ms: i64) -> String {
    if ms == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp_millis(ms).map_or(String::new(), |t| t.with_timezone(&chrono::Local).format("%d/%m/%y %H:%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_stop_every_eight_columns() {
        assert_eq!(expand_tabs("a\tb", 8), "a       b");
        assert_eq!(expand_tabs("\t\tx", 8), " ".repeat(16) + "x");
        assert_eq!(expand_tabs("plain", 8), "plain");
    }
}
