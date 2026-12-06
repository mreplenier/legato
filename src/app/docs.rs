//! A project's documentation, written to disk, as docs.js has it in the
//! seat: the format picked knowing what comes out, then where the files
//! went. The server reads the project and writes them (`Server::doc_export`);
//! the panel stays for the flow's life, so that a closed one opens again on
//! its last export, and an export left running still lands.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::form::{self, LINE};
use super::inspector::{self, ButtonLook};
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::ui::Server;
use crate::ui::docexport::ExportResponse;

/// `.save-state`'s classes.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    Saved,
    Error,
}

/// `FORMATS`: the key, the button, and what the format is for, each in
/// English and in French.
const FORMATS: [(&str, [&str; 2], [&str; 2]); 2] = [
    ("html", ["HTML page", "Page HTML"], ["A single page, fonts and images included: to send, archive or print.", "Une seule page, polices et images comprises : à envoyer, archiver ou imprimer."]),
    ("markdown", ["Markdown", "Markdown"], ["A README.md and its images in img/: what a Git repository shows as is, and a wiki takes up.", "Un README.md et ses images dans img/ : ce qu'un dépôt Git affiche tel quel, et qu'un wiki reprend."]),
];

/// What the document holds, the same in both formats.
const CONTENTS: [([&str; 2], [&str; 2]); 4] = [
    (["Overview", "Vue d'ensemble"], ["what the project holds, the map of zones and the whole flow", "ce que le projet contient, la carte des zones et le flow complet"]),
    (["Zones", "Zones"], ["one per zone: its flow, what it receives, what it feeds", "une par zone : son flow, ce qu'elle reçoit, ce qu'elle alimente"]),
    (["Recipes", "Recipes"], ["each with what it reads and what it writes", "chacune avec ce qu'elle lit et ce qu'elle écrit"]),
    (["Data dictionary", "Dictionnaire de données"], ["every dataset: storage, description, columns and their comments", "chaque dataset : stockage, description, colonnes et leurs commentaires"]),
];

/// An English and French pair in the interface language.
fn said([en, fr]: [&'static str; 2]) -> &'static str {
    tr(en, fr)
}

const PREF: &str = "legato.docs.format";

pub(crate) struct Docs {
    project: String,
    /// An index into `FORMATS`.
    format: usize,
    /// The export running, and the format it was asked in.
    running: Option<(usize, Task<Result<ExportResponse, String>>)>,
    /// The last export's answer, and its format.
    written: Option<(usize, ExportResponse)>,
    status: (State, String),
    note: (String, bool),
    scroll: f32,
    /// The badge and the name are travelling from or to another panel.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
}

impl Docs {
    pub fn new(server: &Server, project: &str) -> Docs {
        let pref = server.prefs.snapshot().get(PREF).cloned().unwrap_or_default();
        Docs {
            project: project.into(),
            format: FORMATS.iter().position(|f| f.0 == pref).unwrap_or(0),
            running: None,
            written: None,
            status: (State::Plain, String::new()),
            note: (String::new(), false),
            scroll: 0.0,
            hide_head: false,
        }
    }

    /// The same seat as a dataset's settings.
    pub fn rect(full: Rect) -> Rect {
        super::dataset::Dataset::rect(full)
    }

    /// The badge and the project's name, cut short of the state and the cross.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = Self::rect(full);
        let row = panel.top() + 1.0 + 10.0 + 12.0;
        let x = panel.left() + 1.0 + 12.0;
        let b = kit::Badge { text: "documentation".into(), ground: p.bg_active, ink: p.text_dim, dot: p.text_faint };
        let nx = x + b.width(painter) + 9.0;
        let state_w = painter.layout_no_wrap(self.status.1.clone(), sans(12.0, 400), p.text).size().x;
        let sx = panel.right() - 1.0 - 10.0 - 24.0 - 9.0 - state_w;
        let font = sans(13.0, 550);
        let name = super::canvas::truncate(&self.project, sx - 5.0 - 5.0 - 9.0 - nx, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
        kit::Head { badge: Some((pos2(x, row), b)), name: (pos2(nx, row), vec![name], 13.0, p.text, 0.0) }
    }

    /// `runExport`.
    fn export(&mut self, server: &Server, ctx: &egui::Context, instance: &str) {
        if self.running.is_some() {
            return;
        }
        let (s, i, pr, f) = (server.clone(), instance.to_string(), self.project.clone(), FORMATS[self.format].0);
        self.status = (State::Plain, tr("Reading the project…", "Lecture du projet…").into());
        self.note = (String::new(), false);
        self.running = Some((self.format, Task::spawn(ctx, async move { s.doc_export(&i, &pr, f).await.map_err(|(_, e)| e.said()) })));
    }

    fn settle(&mut self) {
        let Some((asked, task)) = &mut self.running else { return };
        let Some(got) = task.ready() else { return };
        let got = std::mem::replace(got, Err(String::new()));
        let asked = *asked;
        self.running = None;
        match got {
            Ok(r) => {
                let n = r.files.len();
                self.status = (State::Saved, if n > 1 { tr(format!("{n} files written"), format!("{n} fichiers écrits")) } else { tr("Written", "Écrit").into() });
                self.written = Some((asked, r));
            }
            Err(e) => {
                self.status = (State::Error, tr("Failed", "Échec").into());
                self.note = (e, true);
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, full: Rect) -> Option<Ask> {
        self.settle();
        let mut asked = None;
        let panel = Self::rect(full);
        let painter = ui.painter_at(full);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.make_persistent_id("docs"), Sense::click_and_drag());

        // `.editor-head`: one row, the badge, the name, the state, the cross.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(panel.width() - 2.0, 10.0 + 24.0 + 10.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let row = head.top() + 10.0 + 12.0;
        if !self.hide_head {
            self.head(&painter, p, full).paint(&painter);
        }
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, row - 12.0), vec2(24.0, 24.0));
        if super::editor::icon_button(ui, &painter, p, close, "docs-close", |pt, c, k| {
            pt.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, c));
            pt.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, c));
        }) {
            asked = Some(Ask::Close);
        }
        let (kind, text) = &self.status;
        let color = match kind {
            State::Saved => p.ok,
            State::Error => p.danger,
            State::Plain => p.text_faint,
        };
        let sg = painter.layout_no_wrap(text.clone(), sans(12.0, 400), color);
        let sx = close.left() - 9.0 - sg.size().x;
        painter.galley(pos2(sx, row - sg.size().y / 2.0), sg, color);
        if !text.is_empty() {
            painter.circle_filled(pos2(sx - 5.0 - 2.5, row), 2.5, color);
        }

        // `.editor-foot`: the note and Exporter, off while an export runs.
        let shown = self.written.as_ref().is_some_and(|w| w.0 == self.format);
        let label = if shown { tr("Export again", "Exporter à nouveau") } else { tr("Export", "Exporter") };
        let bw = painter.layout_no_wrap(label.into(), sans(13.0, 500), p.text).size().x + 20.0;
        let inner = panel.width() - 2.0 - 20.0;
        let note_color = if self.note.1 { p.warn } else { p.text_faint };
        let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&self.note.0), egui::TextFormat { font_id: sans(12.0, 400), color: note_color, line_height: Some(12.0 * 1.4), extra_letter_spacing: kit::TRACK, ..Default::default() });
        job.wrap.max_width = inner - bw - 10.0;
        let note = painter.layout_job(job);
        let content = note.size().y.max(27.0);
        let foot = Rect::from_min_max(pos2(panel.left() + 1.0, panel.bottom() - 1.0 - 9.0 - content - 9.0), panel.max - vec2(1.0, 1.0));
        painter.hline(panel.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
        let note_h = note.size().y;
        painter.galley(pos2(foot.left() + 10.0, foot.center().y - note_h / 2.0), note, note_color);
        let button = Rect::from_min_size(pos2(foot.right() - 10.0 - bw, foot.center().y - 13.5), vec2(bw, 27.0));
        let busy = self.running.is_some();
        if inspector::button(ui, &painter, p, button, label, if busy { ButtonLook::PrimaryOff } else { ButtonLook::Primary }, 13.0).clicked() && !busy {
            self.export(server, ui.ctx(), instance);
        }

        let body = Rect::from_min_max(pos2(panel.left() + 1.0, head.bottom() + 1.0), pos2(panel.right() - 1.0, foot.top() - 1.0));
        ui.scope(|ui| {
            ui.set_clip_rect(body);
            self.body(ui, server, p, body);
        });
        super::slot::grip(ui, p, server, panel, full);
        asked
    }

    /// `.ds-body`, scrolling: the format, what the document holds, and where
    /// the last export in this format went.
    fn body(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, body: Rect) {
        let painter = ui.painter_at(body);
        let x = body.left() + 14.0;
        let w = body.width() - 28.0;
        let mut y = body.top() + 4.0 - self.scroll;
        // A border's top at `y`, on the pixel row Chrome snaps it to.
        let rule = |y: f32| painter.hline(x..=x + w, y.round() + 0.5, Stroke::new(1.0, p.border));

        // `Format`: the buttons share the width; `.docs-hint` keeps two
        // lines, so that the section does not jump from one to the other.
        y += 13.0;
        form::legend(&painter, p, x, y, tr("File format", "Format"), "");
        y += LINE + 9.0;
        let labels = FORMATS.map(|f| said(f.1));
        if let Some(k) = form::seg(ui, &painter, p, pos2(x, y), ui.make_persistent_id("docs-formats"), &labels, self.format, Some(w))
            && self.running.is_none()
            && k != self.format
        {
            self.format = k;
            if let Err(e) = server.prefs.set(PREF, Some(FORMATS[k].0.into())) {
                crate::journal!("app: documentation format not kept: {e:#}");
            }
            self.status = (State::Plain, String::new());
            self.note = (String::new(), false);
        }
        y += 30.0 + 6.0;
        y += form::hint(&painter, p, x, y, w, said(FORMATS[self.format].2), false).max(2.0 * LINE);
        y += 13.0;
        rule(y);
        y += 1.0;

        // `Content`: a row each, its name and in the faint what it says.
        y += 13.0;
        form::legend(&painter, p, x, y, tr("Content", "Contenu"), "");
        y += LINE + 9.0;
        for (k, (name, what)) in CONTENTS.iter().enumerate() {
            y += 5.0;
            painter.text(pos2(x, y + 13.0 * 1.45 / 2.0), Align2::LEFT_CENTER, said(*name), sans(13.0, 400), p.text);
            y += 13.0 * 1.45;
            // The galley's height is whole pixels; the page's line is 17.4.
            y += form::hint(&painter, p, x, y, w, said(*what), false).max(LINE);
            y += 5.0;
            if k + 1 < CONTENTS.len() {
                rule(y);
                y += 1.0;
            }
        }
        // Not the last section, even with the result hidden: the page keeps
        // the hidden one last, and this border with it.
        y += 13.0;
        rule(y);
        y += 1.0;

        // `Written to`: the folder, what could not be included, and the
        // buttons that show it when the system can.
        if let Some((_, r)) = self.written.as_ref().filter(|w| w.0 == self.format) {
            y += 13.0;
            form::legend(&painter, p, x, y, tr("Written to", "Écrit dans"), "");
            y += LINE + 9.0;
            let at = super::sample::wrapped(&painter, r.dir.clone(), mono(12.0, 400), p.text, w, LINE);
            let h = at.size().y;
            painter.galley(pos2(x, y), at, p.text);
            y += h;
            if !r.notes.is_empty() {
                y += 6.0;
            }
            for n in &r.notes {
                y += form::hint(&painter, p, x, y, w, n, true);
            }
            let mut open = None;
            if r.can_open {
                y += 12.0;
                let mut bx = x;
                for (word, path) in [(tr("Open", "Ouvrir"), &r.main), (tr("Open the folder", "Ouvrir le dossier"), &r.dir)] {
                    let bw = painter.layout_no_wrap(word.into(), sans(13.0, 450), p.text).size().x + 20.0;
                    if inspector::button(ui, &painter, p, Rect::from_min_size(pos2(bx, y), vec2(bw, 27.0)), word, ButtonLook::Quiet, 13.0).clicked() {
                        open = Some(path.clone());
                    }
                    bx += bw + 8.0;
                }
                y += 27.0;
            }
            y += 13.0;
            // `openPath`: what the system refuses is said in the note.
            if let Some(Err((_, e))) = open.map(|path| server.doc_open(&path)) {
                self.note = (e.error, true);
            }
        }
        y += 14.0;

        let content = y + self.scroll - body.top();
        if ui.rect_contains_pointer(body) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
    }
}
