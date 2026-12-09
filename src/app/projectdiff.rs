//! « Compare », as diff.js shows it: the project against another instance.
//! The flow is painted by the verdict — only here in green, different in
//! amber, the rest receding — and the list the island turns into holds the
//! differences, filtered by kind, with the objects only the other instance
//! has, which have no card to paint.

use crate::i18n::tr;
use std::collections::HashMap;

use eframe::egui::{self, Align2, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::Task;
use super::kit::{self, Item};
use super::motion::{self, Look};
use super::scenarios::paint;
use super::theme::{Palette, mono, sans};
use super::views::{Ask, Pop};
use crate::dss::diff::{DIFF_CHANGED, DIFF_ONLY_HERE, DIFF_ONLY_THERE, DIFF_SAME, DiffObject};
use crate::ui::Server;
use crate::ui::diff::DiffResponse;

/// `line-height: 1.45` at `--fs-xs`, the body's, and `1.5`.
const LINE: f32 = 12.0 * 1.45;
const LINE_15: f32 = 12.0 * 1.5;

/// `WORDS`.
fn word(status: &str) -> &str {
    match status {
        DIFF_CHANGED => tr("changed", "modifié"),
        DIFF_ONLY_HERE => tr("only here", "seulement ici"),
        DIFF_ONLY_THERE => tr("only there", "seulement là-bas"),
        DIFF_SAME => tr("identical", "identique"),
        s => s,
    }
}

/// `KINDS`: a kind DSS named otherwise keeps its own word.
fn kind_word(k: &str) -> &str {
    match k {
        "dataset" => "Datasets",
        "recipe" => "Scripts",
        "managed_folder" => tr("Folders", "Dossiers"),
        "saved_model" => tr("Models", "Modèles"),
        "streaming_endpoint" => tr("Streams", "Flux"),
        "model_evaluation_store" => tr("Evaluations", "Évaluations"),
        "scenario" => tr("Scenarios", "Scénarios"),
        k => k,
    }
}

#[derive(Default)]
pub struct ProjectDiff {
    pub pop: Pop,
    /// The read out, and whether the list was open when it left.
    read: Option<(Task<Result<DiffResponse, String>>, bool)>,
    /// The two instances asked about, said while the answer is out.
    pair: (String, String),
    current: Option<DiffResponse>,
    failed: Option<String>,
    /// `diffStates`: what differs and has a card — only here (`true`) or
    /// changed; what matches is left out, and so recedes.
    states: HashMap<String, bool>,
    /// The kind the list is filtered to, none for all.
    kind: Option<String>,
}

impl ProjectDiff {
    /// `isDiffOn`.
    pub fn on(&self) -> bool {
        self.current.is_some()
    }

    pub fn busy(&self) -> bool {
        self.read.as_ref().is_some_and(|r| !r.1)
    }

    pub fn states(&self) -> Option<&HashMap<String, bool>> {
        self.current.as_ref().map(|_| &self.states)
    }

    /// `#diff-title`: the pair, then how much differs.
    pub fn title(&self) -> String {
        match &self.current {
            Some(d) => {
                let c = d.diff.counts;
                match c.changed + c.only_here + c.only_there {
                    0 => format!("{} → {} · {}", d.diff.here, d.diff.there, tr("identical", "identiques")),
                    n => format!("{} → {} · {n} {}{}", d.diff.here, d.diff.there, tr("difference", "écart"), if n > 1 { "s" } else { "" }),
                }
            }
            _ => format!("{} → {}", self.pair.0, self.pair.1),
        }
    }

    /// `clearDiff`.
    /// For the reading box (`openOnAnswer` tracks it): out (`None`), or
    /// in, with why it failed; nothing before the first read.
    pub fn reading(&self) -> Option<Option<Result<(), String>>> {
        if self.read.is_some() {
            Some(None)
        } else if let Some(e) = &self.failed {
            Some(Some(Err(e.clone())))
        } else {
            self.current.as_ref().map(|_| Some(Ok(())))
        }
    }

    pub fn clear(&mut self, now: f64) {
        self.read = None;
        self.current = None;
        self.failed = None;
        self.states.clear();
        self.kind = None;
        self.pop.set_open(false, now);
    }

    /// `compareWith`: the list opens on the answer (`openOnAnswer`); a
    /// second instance picked meanwhile replaces the first read.
    pub fn load(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, against: &str) {
        self.current = None;
        self.states.clear();
        self.failed = None;
        self.kind = None;
        let (s, i, p, a) = (server.clone(), instance.to_string(), project.to_string(), against.to_string());
        let task = Task::spawn(ctx, async move {
            let here = s.client(&i).map_err(|e| format!("{e:#}"))?;
            let there = s.client(&a).map_err(|e| format!("{e:#}"))?;
            s.project_diff(&here, &there, &p).await.map_err(|(_, e)| e.error)
        });
        self.read = Some((task, self.pop.open));
        self.pair = (instance.to_string(), against.to_string());
    }

    fn poll(&mut self, now: f64) {
        let Some(got) = self.read.as_mut().and_then(|r| r.0.ready()).map(|g| std::mem::replace(g, Err(String::new()))) else { return };
        let was_open = self.read.take().is_some_and(|r| r.1);
        match got {
            Ok(d) => {
                self.states = d.diff.objects.iter().filter(|o| o.status == DIFF_ONLY_HERE || o.status == DIFF_CHANGED).map(|o| (o.r#ref.clone(), o.status == DIFF_ONLY_HERE)).collect();
                self.current = Some(d);
            }
            Err(e) => self.failed = Some(e),
        }
        if was_open {
            self.pop.grow(now);
        } else {
            self.pop.set_open(true, now);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, p: &Palette, island: Rect, items: &[Item], full: Rect) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        self.poll(now);
        let mut asked = None;
        let mut pop = std::mem::take(&mut self.pop);
        let outside = pop.show(ui, p, "diff-panel", island, items, full, |ui, r, y| self.content(ui, p, r, y, &mut asked));
        self.pop = pop;
        if outside {
            self.pop.set_open(false, now);
        }
        if !self.pop.open {
            asked = None;
        }
        asked
    }

    /// `render`, from `y`: answers where it ended.
    fn content(&mut self, ui: &mut Ui, p: &Palette, r: Rect, mut y: f32, asked: &mut Option<Ask>) -> f32 {
        let painter = ui.painter_at(r.shrink(1.0));
        let x = r.left() + 1.0 + 8.0;
        let w = r.width() - 2.0 - 16.0;

        // `.jobs-head`.
        let mid = y + 2.0 + 10.0;
        painter.text(pos2(x + 4.0, mid), Align2::LEFT_CENTER, self.title(), sans(12.0, 500), p.text_dim);
        let cw = kit::tiny_width(&painter, p, tr("Clear", "Effacer"));
        if kit::tiny(ui, &painter, p, Rect::from_min_size(pos2(x + w - 4.0 - cw, y + 2.0), vec2(cw, 20.0)), ui.scope_id().with("diff-clear"), tr("Clear", "Effacer"), false) {
            self.clear(ui.input(|i| i.time));
        }
        y += 29.0;

        let busy = kit::fade(ui, ui.scope_id().with("diff-busy"), self.read.is_some());
        let pic = motion::begin(ui, Look { opacity: 1.0 - 0.55 * busy, ..motion::STILL });
        let painter = ui.painter_at(r.shrink(1.0));
        let reach = self.read.is_none();
        let empty = |y: f32, text: &str| y + paint(&painter, pos2(x, y), w, &[(text.to_string(), sans(12.0, 400), p.text_faint)], LINE_15);
        let Some(d) = &self.current else {
            let text = match &self.failed {
                Some(e) => tr(format!("Comparison impossible: {e}"), format!("Comparaison impossible : {e}")),
                None => tr("Reading both instances…", "Lecture des deux instances…").into(),
            };
            y = empty(y, &text);
            motion::end(ui, pic);
            return y;
        };

        // `#diff-note`: what is missing, what the code pass did, what a
        // setting left out.
        let note = [d.note.clone(), code_note(d), d.waived.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        if !note.is_empty() {
            y += 6.0 + paint(&painter, pos2(x, y + 6.0), w, &[(note, sans(12.0, 400), p.text_faint)], LINE);
        }

        let rows: Vec<&DiffObject> = d.diff.objects.iter().filter(|o| o.status != DIFF_SAME).collect();
        // `renderKinds`: a filter per kind that has a difference, the
        // fullest first; one kind is no choice.
        let mut counts: Vec<(&str, usize)> = vec![];
        for o in &rows {
            match counts.iter_mut().find(|c| c.0 == o.kind) {
                Some(c) => c.1 += 1,
                None => counts.push((&o.kind, 1)),
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1));
        if counts.len() < 2 || self.kind.as_deref().is_some_and(|k| !counts.iter().any(|c| c.0 == k)) {
            self.kind = None;
        }
        if counts.len() >= 2 {
            let mut labels = vec![(tr("All", "Tout"), rows.len())];
            labels.extend(counts.iter().map(|&(k, n)| (kind_word(k), n)));
            let pressed = match &self.kind {
                None => 0,
                Some(k) => 1 + counts.iter().position(|c| c.0 == k).unwrap_or(0),
            };
            let (_, picked) = kit::seg_counted(ui, &painter, p, pos2(x, y), ui.scope_id().with("diff-kinds"), &labels, Some(pressed));
            if let Some(k) = picked.filter(|_| reach) {
                self.kind = (k > 0).then(|| counts[k - 1].0.to_string());
            }
            y += 28.0 + 8.0;
        }

        if rows.is_empty() {
            y = empty(y, tr("Both instances hold the same project, script code included.", "Les deux instances portent le même projet, code des scripts compris."));
            motion::end(ui, pic);
            return y;
        }
        let shown: Vec<&DiffObject> = rows.into_iter().filter(|o| self.kind.as_ref().is_none_or(|k| *k == o.kind)).collect();
        if shown.is_empty() {
            y = empty(y, tr("No difference of this kind.", "Aucun écart de ce type."));
        }
        for (k, o) in shown.iter().enumerate() {
            // `.diff-item`: 7 px, the row, its reasons, 7 px.
            let row = y + 7.0;
            let dot = pos2(x + 4.0 + 3.5, row + LINE / 2.0);
            match o.status.as_str() {
                DIFF_ONLY_HERE => painter.circle_filled(dot, 3.5, p.ok),
                DIFF_CHANGED => painter.circle_filled(dot, 3.5, p.warn),
                DIFF_ONLY_THERE => painter.circle_stroke(dot, 3.0, Stroke::new(1.0, p.text_faint)),
                _ => painter.circle_filled(dot, 3.5, p.text_faint),
            };
            let g = painter.layout_no_wrap(word(&o.status).into(), sans(11.0, 400), p.text_faint);
            let sw = g.size().x;
            painter.galley(pos2(x + w - 4.0 - sw, row + LINE / 2.0 - g.size().y / 2.0), g, p.text_faint);
            let font = mono(12.0, 400);
            let nx = x + 4.0 + 7.0 + 7.0;
            let name = super::canvas::truncate(&o.name, x + w - 4.0 - sw - 7.0 - nx, |s| painter.layout_no_wrap(s.into(), font.clone(), p.text).size().x);
            painter.text(pos2(nx, row - 0.5 + LINE / 2.0), Align2::LEFT_CENTER, name, font, p.text);
            y = row + LINE;
            for reason in &o.reasons {
                y += paint(&painter, pos2(x + 4.0 + 14.0, y), w - 8.0 - 14.0, &[(reason.clone(), sans(12.0, 400), p.text_faint)], LINE_15);
            }
            y += 7.0;
            // The row alone is what a click goes through; what only the
            // other instance has has no card to go to.
            let hit = Rect::from_min_max(pos2(x + 4.0, row), pos2(x + w - 4.0, row + LINE));
            let resp = ui.interact(hit, ui.scope_id().with(("diff-item", k)), Sense::click());
            if o.status != DIFF_ONLY_THERE && reach {
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    *asked = Some(match o.r#ref.strip_prefix("scenario:") {
                        Some(id) => Ask::ScenarioDiff { id: id.to_string(), against: d.diff.there.clone() },
                        None => Ask::Pick(o.r#ref.clone()),
                    });
                }
            }
            if k + 1 < shown.len() {
                painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
                y += 1.0;
            }
        }
        motion::end(ui, pic);
        y
    }
}

/// `codeNote`: "no code difference" and "the code was never read" are the
/// same silence in a list, and only one of them is safe to deploy on.
fn code_note(d: &DiffResponse) -> String {
    if d.code_read == 0 && d.code_unread == 0 && d.code_skipped == 0 {
        return String::new();
    }
    let s = if d.code_read > 1 { "s" } else { "" };
    let mut out = vec![tr(format!("Code compared on {} script{s}.", d.code_read), format!("Code comparé sur {} script{s}.", d.code_read))];
    if d.code_unread > 0 {
        out.push(tr(
                format!("{} whose code could not be read on both sides — it is said on the object's line.", d.code_unread),
                format!("{} dont le code n'a pas pu être lu des deux côtés — c'est dit sur la ligne de l'objet.", d.code_unread),
            ));
    }
    if d.code_skipped > 0 {
        out.push(tr(
                format!("{} more were not opened: beyond that, reading is a volley of requests nobody asked for.", d.code_skipped),
                format!("{} de plus n'ont pas été ouvertes : au-delà, la lecture est un tir de requêtes que personne n'a demandé.", d.code_skipped),
            ));
    }
    out.join(" ")
}
