//! The recipe on another instance in the
//! code's place: the band that says which numbers are which instance, then
//! the two files' lines, each coloured in the language of its own side.
//! The answer keeps the text it is about, so a code changed since is read
//! again rather than shown an older comparison.

use crate::i18n::tr;
use eframe::egui::{self, Rect, Vec2, pos2};

use super::Task;
use super::history::{lines_ui, row_h};
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::dss::diff::{RecipeDiff, compare_recipe};
use crate::ui::{Server, failure, within};

/// 6 px, an 11 px line, 7 px, its border.
const HEAD: f32 = 6.0 + 11.0 * 1.45 + 7.0 + 1.0;

pub struct Compare {
    pub instance: String,
    /// The code the answer is about.
    pub of: String,
    read: Option<Task<Result<RecipeDiff, String>>>,
    /// A read after a save: a failure keeps the answer there was.
    quiet: bool,
    pub got: Option<Result<RecipeDiff, String>>,
    scroll: Vec2,
}

impl Compare {
    /// Against `instance`, not read yet: the host reads once DSS holds the code.
    pub fn new(instance: &str) -> Compare {
        Compare { instance: instance.into(), of: String::new(), read: None, quiet: false, got: None, scroll: Vec2::ZERO }
    }

    pub fn loading(&self) -> bool {
        self.got.is_none()
    }

    pub fn reading(&self) -> bool {
        self.read.is_some()
    }

    /// The recipe on both sides, about `of`.
    #[allow(clippy::too_many_arguments)]
    pub fn read(&mut self, server: &Server, ctx: &egui::Context, here: &str, project: &str, name: &str, of: &str, quiet: bool) {
        let (s, h, t, p, n) = (server.clone(), here.to_string(), self.instance.clone(), project.to_string(), name.to_string());
        self.read = Some(Task::spawn(ctx, async move {
            let (a, b) = (s.client(&h).map_err(|e| format!("{e:#}"))?, s.client(&t).map_err(|e| format!("{e:#}"))?);
            within(60, compare_recipe(&a, &b, &p, &n)).await.map_err(|e| failure(&e, format!("{e:#}")).1.said())
        }));
        self.of = of.into();
        self.quiet = quiet;
    }

    /// Takes the answer in; true when there is a new one to say.
    pub fn poll(&mut self) -> bool {
        let Some(got) = self.read.as_mut().and_then(|t| t.ready()) else { return false };
        let got = std::mem::replace(got, Err(String::new()));
        self.read = None;
        if got.is_err() && self.quiet && self.got.is_some() {
            return false;
        }
        self.got = Some(got);
        self.scroll = Vec2::ZERO;
        true
    }

    /// What the footer says of the answer.
    pub fn note(&self, here: &str) -> Option<(String, bool)> {
        let other = &self.instance;
        Some(match self.got.as_ref()? {
            Err(_) => (tr(format!("Comparison with {other} impossible."), format!("Comparaison à {other} impossible.")), true),
            Ok(d) if d.identical => (tr(format!("Identical to {other}."), format!("Identique à {other}.")), false),
            Ok(d) if d.too_long => (tr(format!("Different from {other}."), format!("Différent de {other}.")), true),
            Ok(d) => {
                let (added, removed) = (d.lines.iter().filter(|l| l.kind == "+").count(), d.lines.iter().filter(|l| l.kind == "-").count());
                (tr(format!("{here} → {other} · +{added} here, −{removed} there · read-only."), format!("{here} → {other} · +{added} ici, −{removed} là-bas · lecture seule.")), false)
            }
        })
    }

    /// Draws the view over `area`; `name` and `recipe_type` are the recipe's
    /// here.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, area: Rect, here: &str, name: &str, recipe_type: &str) {
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, p.bg_panel);
        let (left, w) = (area.left(), area.width());
        // The diff's own 12 px and 14, which the notes add theirs to.
        let note = |text: &str, warn: bool| kit::note(&painter, p, left + 14.0, area.top() + 12.0, w - 28.0, text, warn);
        let other = &self.instance;
        let said = match &self.got {
            None => Some((tr(format!("Reading {name} on {other}…"), format!("Lecture de {name} sur {other}…")), false)),
            Some(Err(e)) => Some((e.clone(), true)),
            Some(Ok(d)) if d.identical => Some((tr(format!("This code is the same on {other}, line for line."), format!("Ce code est le même sur {other}, ligne pour ligne.")), false)),
            Some(Ok(d)) if d.too_long => Some((
                tr(
                    format!("The code differs from {other}'s, but both are too long to be compared line by line."),
                    format!("Le code diffère de celui de {other}, mais les deux sont trop longs pour être comparés ligne à ligne."),
                ),
                true,
            )),
            Some(Ok(_)) => None,
        };
        if let Some((text, warn)) = said {
            note(&text, warn);
            return;
        }
        let Some(Ok(d)) = &self.got else { return };

        // Which column is which, in the panel's chrome rather than on the code.
        let mut job = egui::text::LayoutJob::default();
        for (text, b) in [(tr("Line numbers: ", "Numéros de ligne : "), false), (here, true), (tr(", then ", ", puis "), false), (other.as_str(), true)] {
            let (weight, color) = if b { (550, p.text_dim) } else { (400, p.text_faint) };
            job.append(text, 0.0, egui::TextFormat { font_id: sans(11.0, weight), color, ..Default::default() });
        }
        let g = painter.layout_job(job);
        painter.galley(pos2(left + 14.0, area.top() + 6.0 + (11.0 * 1.45 - g.size().y) / 2.0), g, p.text_faint);
        painter.hline(area.x_range(), area.top() + HEAD - 0.5, egui::Stroke::new(1.0, p.border));

        // Each side's own language: a line only over there is written in
        // the recipe that is over there.
        let region = Rect::from_min_max(pos2(left, area.top() + HEAD), area.max);
        let rows = painter.with_clip_rect(region);
        let here_type = if d.here_type.is_empty() { recipe_type } else { &d.here_type };
        let there_type = if d.there_type.is_empty() { here_type } else { &d.there_type };
        let cw = painter.layout_no_wrap("0".into(), mono(13.0, 400), p.text).size().x;
        let top = d.lines.iter().map(|l| l.here.max(l.there)).max().unwrap_or(1).max(1);
        let gut = top.to_string().len() as f32 * cw;
        let mut widest = 0.0f32;
        lines_ui(&rows, p, region, region.top() + 12.0 - self.scroll.y, &d.lines, gut, cw, self.scroll.x, 4, |l| if l.kind == "-" { there_type } else { here_type }, &mut widest);
        let content = 12.0 + d.lines.iter().map(row_h).sum::<f32>() + 12.0;
        widest += 52.0 + 2.0 * gut + 14.0;
        if ui.rect_contains_pointer(region) {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta);
        }
        self.scroll.x = self.scroll.x.clamp(0.0, (widest - w).max(0.0));
        self.scroll.y = self.scroll.y.clamp(0.0, (content - region.height()).max(0.0));
    }
}

/// The instances menu, for "Compare this code with": the instances under `under`,
/// `Some(None)` when the menu was left.
pub fn menu(ui: &egui::Ui, p: &Palette, under: Rect, targets: &[String]) -> Option<Option<String>> {
    let mut entries = vec![kit::Entry::Head(tr("Compare this code with", "Comparer ce code à").into())];
    entries.extend(targets.iter().map(kit::Entry::item));
    let picked = kit::menu(ui, p, ui.make_persistent_id("compare-menu"), pos2(under.left(), under.bottom() + 6.0), &entries)?;
    Some(picked.map(|i| targets[i - 1].clone()))
}
