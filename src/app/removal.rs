//! The removal panel, as remove.js and app.css's `.editor.removal` have it:
//! what goes, what breaks, what is left without a producer, whether the
//! tables go too, and a button that arms before it deletes.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::kit;
use super::theme::{Palette, mono, sans};
use crate::dss::delete::Removal;
use crate::ui::Server;
use crate::ui::remove::RemoveResult;

/// `.removal`: 500 px at most, its height its contents'.
const WIDTH: f32 = 500.0;
/// `ARM_TIMEOUT`.
const ARM_S: f64 = 6.0;
const LINE: f32 = 12.0 * 1.45;

pub(crate) struct RemovalPanel {
    /// What was asked to go, and what deleting it would mean.
    refs: Vec<String>,
    plan: Task<Result<(Removal, String), String>>,
    drop_data: bool,
    armed_at: Option<f64>,
    running: Option<Task<Result<RemoveResult, String>>>,
    /// The footer's line, by kind: "", "warn", "danger", "error".
    error: Option<String>,
    /// How tall it was last drawn, and its title: the seat's morph needs
    /// both before it is drawn again.
    pub height: f32,
    title: String,
    /// Drawn by the seat's morph while it changes shape.
    pub hide_head: bool,
}

/// What the panel asks of the flow.
pub(crate) enum Ask {
    Close,
    Removed(RemoveResult),
}

/// What the plan says will go and break, for the flow to tint.
pub(crate) struct Doomed {
    pub going: Vec<String>,
    pub breaking: Vec<String>,
}

impl RemovalPanel {
    pub fn open(server: &Server, ctx: &egui::Context, instance: &str, project: &str, refs: Vec<String>) -> RemovalPanel {
        let plan = plan(server, ctx, instance, project, refs.clone());
        RemovalPanel { refs, plan, drop_data: false, armed_at: None, running: None, error: None, height: 1.0 + 45.0 + 18.0 + 1.0 + 45.0 + 1.0, title: String::new(), hide_head: false }
    }

    /// `toggleTarget`, Maj+clic while the panel is open: the object joins
    /// what goes, or leaves it. Answers whether anything is left to delete.
    pub fn toggle(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, id: &str) -> bool {
        match self.refs.iter().position(|r| r == id) {
            Some(i) => drop(self.refs.remove(i)),
            None => self.refs.push(id.to_string()),
        }
        if !self.refs.is_empty() {
            self.replan(server, ctx, instance, project);
        }
        !self.refs.is_empty()
    }

    /// `addTargets`, Maj+glisser: every object boxed joins what goes.
    pub fn add(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str, ids: &[String]) {
        let before = self.refs.len();
        for id in ids {
            if !self.refs.contains(id) {
                self.refs.push(id.clone());
            }
        }
        if self.refs.len() > before {
            self.replan(server, ctx, instance, project);
        }
    }

    /// `replan`: the consequences of deleting a set are asked about the set.
    fn replan(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        self.armed_at = None;
        self.error = None;
        self.plan = plan(server, ctx, instance, project, self.refs.clone());
    }

    pub fn doomed(&mut self) -> Option<Doomed> {
        let (plan, _) = self.plan.ready()?.as_ref().ok()?;
        Some(Doomed { going: plan.objects.iter().map(|o| o.r#ref.clone()).collect(), breaking: plan.breaks.iter().map(|b| b.r#ref.clone()).collect() })
    }

    /// The panel's rect, for what it covers of the flow.
    pub fn rect(full: Rect, height: f32) -> Rect {
        let h = height.min(full.height() - 57.0 - 10.0);
        Rect::from_min_size(pos2(full.right() - 10.0 - WIDTH, full.top() + 57.0), vec2(WIDTH, h))
    }

    /// The badge and the title, for the seat's morph.
    pub fn head(&self, painter: &egui::Painter, p: &Palette, full: Rect) -> kit::Head {
        let panel = Self::rect(full, self.height);
        let row = panel.top() + 1.0 + 22.0;
        let x = panel.left() + 1.0 + 12.0;
        let badge = kit::Badge { text: tr("deletion", "suppression").into(), ground: p.danger.gamma_multiply(0.12), ink: p.danger, dot: p.text_faint };
        let name_x = x + badge.width(painter) + 9.0;
        kit::Head { badge: Some((pos2(x, row), badge)), name: (pos2(name_x, row), vec![self.title.clone()], 13.0, p.text, 0.0) }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, server: &Server, p: &Palette, instance: &str, project: &str, full: Rect) -> Option<Ask> {
        let now = ui.input(|i| i.time);
        if self.armed_at.is_some_and(|t| now - t > ARM_S) {
            self.armed_at = None;
        }
        if self.armed_at.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        let mut asked = None;
        if let Some(got) = self.running.as_mut().and_then(|t| t.ready()) {
            match std::mem::replace(got, Err(String::new())) {
                Ok(r) => return Some(Ask::Removed(r)),
                Err(e) => self.error = Some(e),
            }
            self.running = None;
        }
        // On the seat's layer, so that its morph moves and fades it.
        let painter = ui.painter().clone();
        let w = WIDTH - 2.0;
        let plan = self.plan.ready().cloned();
        let (title, status) = match &plan {
            None => (String::new(), Some((tr("Analysing…", "Analyse…"), p.text_faint))),
            Some(Err(_)) => (String::new(), Some((tr("Error", "Erreur"), p.danger))),
            Some(Ok((r, _))) => (if r.objects.len() == 1 { r.objects[0].name.clone() } else { format!("{} {}", r.objects.len(), tr("objects", "objets")) }, None),
        };
        let status = if self.running.is_some() { Some((tr("Deleting…", "Suppression…"), p.text_dim)) } else if self.error.is_some() { Some((tr("Failed", "Échec"), p.danger)) } else { status };

        // The body, measured before it is drawn: the panel is as tall as it.
        let body: Vec<Block> = match &plan {
            Some(Ok((r, _))) => blocks(r),
            _ => vec![],
        };
        let body_w = w - 28.0;
        let body_h: f32 = 4.0 + body.iter().map(|b| b.height(&painter, p, body_w)).sum::<f32>() + 14.0;
        let height = 1.0 + 45.0 + body_h + 1.0 + 45.0 + 1.0;
        if height != self.height {
            self.height = height;
            ui.ctx().request_repaint();
        }
        let panel = Self::rect(full, height);
        kit::surface(&painter, panel, kit::RADIUS_LG, p);
        let _ = ui.interact(panel, ui.scope_id().with("removal-panel"), Sense::click_and_drag());

        // `.editor-head`: the badge, the title, the state, the close button.
        let head = Rect::from_min_size(panel.min + vec2(1.0, 1.0), vec2(w, 44.0));
        painter.hline(panel.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        let mut x = head.left() + 12.0;
        let badge_font = sans(12.0, 500);
        let bw = painter.layout_no_wrap("suppression".into(), badge_font.clone(), p.danger).size().x + 7.0 + 6.0 + 5.0 + 7.0;
        let badge = Rect::from_min_size(pos2(x, head.center().y - 9.5), vec2(bw, 19.0));
        if !self.hide_head {
            painter.rect_filled(badge, 4.0, p.danger.gamma_multiply(0.12));
            painter.circle_filled(pos2(badge.left() + 10.0, badge.center().y), 3.0, p.text_faint);
            painter.text(pos2(badge.left() + 18.0, badge.center().y), Align2::LEFT_CENTER, "suppression", badge_font, p.danger);
        }
        x = badge.right() + 9.0;
        let close = Rect::from_min_size(pos2(head.right() - 10.0 - 24.0, head.center().y - 12.0), vec2(24.0, 24.0));
        let c = ui.interact(close, ui.scope_id().with("rm-close"), Sense::click());
        // `.btn-icon`: its hover over --dur.
        let h = kit::hover(ui, &c);
        painter.rect_filled(close, kit::RADIUS_SM, p.bg_hover.gamma_multiply(h));
        let k = close.center();
        let cc = kit::mix(p.text_dim, p.text, h);
        painter.line_segment([k + vec2(-3.0, -3.0), k + vec2(3.0, 3.0)], Stroke::new(1.4, cc));
        painter.line_segment([k + vec2(3.0, -3.0), k + vec2(-3.0, 3.0)], Stroke::new(1.4, cc));
        if c.clicked() {
            asked = Some(Ask::Close);
        }
        let mut right = close.left() - 9.0;
        if let Some((text, color)) = status {
            let g = painter.layout_no_wrap(text.into(), sans(12.0, 400), color);
            let sx = right - g.size().x;
            painter.galley(pos2(sx, head.center().y - g.size().y / 2.0), g, color);
            painter.circle_filled(pos2(sx - 5.0 - 2.5, head.center().y), 2.5, color);
            right = sx - 5.0 - 5.0 - 9.0;
        }
        let tfont = sans(13.0, 550);
        let t = super::canvas::truncate(&title, right - x, |s| painter.layout_no_wrap(s.into(), tfont.clone(), p.text).size().x);
        if !self.hide_head {
            painter.text(pos2(x, head.center().y), Align2::LEFT_CENTER, &t, tfont, p.text);
        }
        self.title = t;

        // `.ds-body`.
        let mut y = head.bottom() + 1.0 + 4.0;
        let bx = panel.left() + 1.0 + 14.0;
        let foot_top = panel.bottom() - 1.0 - 45.0;
        let clip = painter.with_clip_rect(Rect::from_min_max(pos2(panel.left(), y), pos2(panel.right(), foot_top)));
        for b in &body {
            let h = b.height(&painter, p, body_w);
            if let Some(drop) = b.draw(ui, &clip, p, bx, y, body_w, self.drop_data) {
                self.drop_data = drop;
                self.armed_at = None;
            }
            y += h;
        }

        // `.editor-foot`: the note, and the button.
        painter.hline(panel.x_range(), foot_top, Stroke::new(1.0, p.border));
        let foot = Rect::from_min_max(pos2(panel.left() + 1.0, foot_top + 1.0), panel.max - vec2(1.0, 1.0));
        let n = plan.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |(r, _)| r.objects.len());
        let s = if n > 1 { "s" } else { "" };
        let (note, color) = if let Some(e) = &self.error {
            (e.clone(), p.danger)
        } else if let Some(Err(e)) = &plan {
            (e.clone(), p.danger)
        } else if self.armed_at.is_some() {
            (
                if self.drop_data {
                    tr(format!("{n} object{s} and their tables. This is final."), format!("{n} objet{s} et leurs tables. C'est définitif."))
                } else {
                    tr(format!("{n} object{s}. The tables stay."), format!("{n} objet{s}. Les tables restent."))
                },
                p.danger,
            )
        } else if let Some(Ok((r, reason))) = &plan {
            if !reason.is_empty() {
                (reason.clone(), p.warn)
            } else if r.breaks.len() > 1 {
                (tr(format!("{} recipes will keep reading what goes.", r.breaks.len()), format!("{} recipes continueront de lire ce qui part.", r.breaks.len())), p.warn)
            } else if r.breaks.len() == 1 {
                (tr("1 recipe will keep reading what goes.", "1 recipe continuera de lire ce qui part.").into(), p.warn)
            } else {
                (String::new(), p.text_faint)
            }
        } else {
            (String::new(), p.text_faint)
        };
        let label = if self.armed_at.is_some() { tr("Confirm", "Confirmer") } else { tr("Delete", "Supprimer") };
        let gw = painter.layout_no_wrap(label.into(), sans(13.0, 500), Color32::WHITE).size().x + 20.0;
        let go = Rect::from_min_size(pos2(foot.right() - 10.0 - gw, foot.center().y - 13.5), vec2(gw, 27.0));
        painter.text(pos2(foot.left() + 10.0, foot.center().y), Align2::LEFT_CENTER, note, sans(12.0, 400), color);
        let enabled = matches!(&plan, Some(Ok((_, reason))) if reason.is_empty()) && self.running.is_none();
        let g = ui.interact(go, ui.scope_id().with("rm-go"), Sense::click());
        let fill = if g.hovered() && enabled { p.danger.gamma_multiply(0.9) } else { p.danger };
        painter.rect_filled(go, kit::RADIUS_SM, if enabled { fill } else { fill.gamma_multiply(0.45) });
        painter.text(go.center(), Align2::CENTER_CENTER, label, sans(13.0, 500), Color32::WHITE);
        if g.clicked()
            && enabled
            && let Some(Ok((r, _))) = &plan
        {
            if self.armed_at.is_none() {
                self.armed_at = Some(now);
            } else {
                self.armed_at = None;
                self.error = None;
                let (s, i, pr, objects, drop) = (server.clone(), instance.to_string(), project.to_string(), r.objects.clone(), self.drop_data);
                self.running = Some(Task::spawn(ui.ctx(), async move {
                    let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
                    s.remove(&client, &pr, &objects, drop).await.map_err(|e| format!("{e:#}"))
                }));
            }
        }
        asked
    }
}

/// `replan`'s question: the plan, and whether this instance may be written to.
fn plan(server: &Server, ctx: &egui::Context, instance: &str, project: &str, refs: Vec<String>) -> Task<Result<(Removal, String), String>> {
    let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
    Task::spawn(ctx, async move {
        let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
        let plan = crate::ui::within(30, client.plan_removal(&p, &refs)).await.map_err(|e| format!("{e:#}"))?;
        let reason = crate::ui::datasets::dataset_read_only(client.instance()).unwrap_or_default();
        Ok((plan, reason))
    })
}

/// A piece of the body, measured then drawn.
enum Block {
    /// `.ds-section`'s legend, with its count.
    Legend(&'static str, String),
    /// `.rm-item`: kind, name, why.
    Item { kind: String, name: String, why: String, last: bool },
    Hint(&'static str),
    /// The two answers to the question of the data, and the tables named.
    Choices,
    /// The end of a section: its hairline, none under the last.
    End(bool),
}

fn blocks(r: &Removal) -> Vec<Block> {
    let mut out = vec![Block::Legend(tr("What goes", "Ce qui part"), r.objects.len().to_string())];
    let n = r.objects.len();
    for (i, o) in r.objects.iter().enumerate() {
        out.push(Block::Item { kind: o.kind.clone(), name: o.name.clone(), why: o.why.clone(), last: i + 1 == n });
    }
    out.push(Block::Hint(tr("Shift+click on the flow to add or remove some.", "Maj+clic sur le flow pour en ajouter ou en retirer.")));
    out.push(Block::End(false));
    if !r.breaks.is_empty() {
        out.push(Block::Legend(tr("What breaks", "Ce qui casse"), r.breaks.len().to_string()));
        let n = r.breaks.len();
        for (i, b) in r.breaks.iter().enumerate() {
            out.push(Block::Item { kind: String::new(), name: b.name.clone(), why: format!("{} {}", tr("reads", "lit"), b.reads.join(", ")), last: i + 1 == n });
        }
        out.push(Block::Hint(tr("These recipes will read something that will no longer exist. They stay in place.", "Ces recipes liront quelque chose qui n'existera plus. Elles restent en place.")));
        out.push(Block::End(false));
    }
    if !r.orphans.is_empty() {
        out.push(Block::Legend(tr("What will have no producer any more", "Ce qui n'aura plus de producteur"), String::new()));
        let n = r.orphans.len();
        for (i, o) in r.orphans.iter().enumerate() {
            out.push(Block::Item { kind: String::new(), name: o.clone(), why: String::new(), last: i + 1 == n });
        }
        out.push(Block::Hint(tr("These datasets keep their data; nothing will rewrite them any more.", "Ces datasets gardent leurs données ; plus rien ne les réécrira.")));
        out.push(Block::End(false));
    }
    if !r.data.is_empty() {
        out.push(Block::Legend(tr("The data", "Les données"), String::new()));
        out.push(Block::Choices);
        let n = r.data.len();
        for (i, t) in r.data.iter().enumerate() {
            out.push(Block::Item { kind: String::new(), name: t.clone(), why: String::new(), last: i + 1 == n });
        }
        out.push(Block::End(false));
    }
    if let Some(Block::End(last)) = out.last_mut() {
        *last = true;
    }
    out
}

/// A radio button's margins (3 px each side), its 13 px, then the 8 px gap.
const RADIO_TEXT: f32 = 3.0 + 13.0 + 3.0 + 8.0;

/// The two choices for the data, in the interface language.
fn choices() -> [(&'static str, &'static str); 2] {
    [
        (tr("Keep the tables.", "Garder les tables."), tr(" Only the definitions leave DSS; the tables stay where they are.", " Seules les définitions partent de DSS ; les tables restent là où elles sont.")),
        (tr("Also delete the tables.", "Supprimer aussi les tables."), tr(" The data goes with the object, and does not come back.", " Les données partent avec l'objet, et ne reviennent pas.")),
    ]
}

/// Lines of `text` in `font`, wrapped at `room`.
fn wrap(painter: &egui::Painter, text: &str, font: egui::FontId, color: Color32, room: f32) -> std::sync::Arc<egui::Galley> {
    painter.layout(text.to_string(), font, color, room)
}

impl Block {
    fn why_room(w: f32, painter: &egui::Painter, p: &Palette, kind: &str, name: &str) -> f32 {
        let kw = if kind.is_empty() { 0.0 } else { painter.layout_no_wrap(kind.to_uppercase(), sans(11.0, 400), p.text_faint).size().x.max(52.0) + 7.0 };
        let nw = painter.layout_no_wrap(name.to_string(), mono(12.0, 400), p.text).size().x;
        (w - kw - nw - 7.0).max(40.0)
    }

    fn height(&self, painter: &egui::Painter, p: &Palette, w: f32) -> f32 {
        match self {
            Block::Legend(..) => 13.0 + LINE + 9.0,
            Block::Item { kind, name, why, last } => {
                // Lines of 1.45; a mono name beside a one-line reason sits on
                // a common baseline a pixel taller.
                let lines = if why.is_empty() { 1 } else { wrap(painter, why, sans(12.0, 400), p.text_faint, Self::why_room(w, painter, p, kind, name)).rows.len() };
                let content = if lines == 1 && !why.is_empty() { LINE + 1.0 } else { LINE * lines as f32 };
                4.0 + content + 4.0 + if *last { 0.0 } else { 1.0 }
            }
            Block::Hint(t) => 6.0 + LINE * wrap(painter, t, sans(12.0, 400), p.text_faint, w).rows.len() as f32,
            Block::Choices => choices().iter().map(|(a, b)| 7.0 + choice_galley(painter, p, a, b, w - RADIO_TEXT).size().y + 7.0).sum::<f32>() + 8.0,
            Block::End(last) => 13.0 + if *last { 0.0 } else { 1.0 },
        }
    }

    /// Draws the block at `y`; a click on a choice answers whether to drop.
    #[allow(clippy::too_many_arguments)]
    fn draw(&self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, drop: bool) -> Option<bool> {
        match self {
            Block::Legend(title, count) => {
                let mid = y + 13.0 + LINE / 2.0;
                let mut job = egui::text::LayoutJob::default();
                job.append(&title.to_uppercase(), 0.0, egui::TextFormat { font_id: sans(12.0, 550), color: p.text_dim, extra_letter_spacing: 0.24, ..Default::default() });
                if !count.is_empty() {
                    job.append(&format!(" {count}"), 0.0, egui::TextFormat { font_id: sans(12.0, 450), color: p.text_faint, ..Default::default() });
                }
                let g = painter.layout_job(job);
                painter.galley(pos2(x, mid - g.size().y / 2.0), g, p.text_dim);
            }
            Block::Item { kind, name, why, last } => {
                let mid = y + 4.0 + LINE / 2.0;
                let mut nx = x;
                if !kind.is_empty() {
                    let c = match kind.as_str() {
                        "recipe" => p.node_recipe,
                        "dataset" => p.node_dataset,
                        _ => p.text_faint,
                    };
                    let mut job = egui::text::LayoutJob::default();
                    job.append(&kind.to_uppercase(), 0.0, egui::TextFormat { font_id: sans(11.0, 400), color: c, extra_letter_spacing: 0.22, ..Default::default() });
                    let g = painter.layout_job(job);
                    let kw = g.size().x.max(52.0);
                    painter.galley(pos2(x, mid - g.size().y / 2.0 + 0.5), g, c);
                    nx += kw + 7.0;
                }
                painter.text(pos2(nx, mid), Align2::LEFT_CENTER, name, mono(12.0, 400), p.text);
                if !why.is_empty() {
                    let room = Self::why_room(w, painter, p, kind, name);
                    let mut job = egui::text::LayoutJob::default();
                    job.wrap.max_width = room;
                    job.halign = egui::Align::RIGHT;
                    job.append(why, 0.0, egui::TextFormat { font_id: sans(12.0, 400), color: p.text_faint, line_height: Some(LINE), ..Default::default() });
                    let g = painter.layout_job(job);
                    painter.galley(pos2(x + w, y + 4.0), g, p.text_faint);
                }
                if !last {
                    let h = self.height(painter, p, w);
                    painter.hline(x..=x + w, y + h - 0.5, Stroke::new(1.0, p.border));
                }
            }
            Block::Hint(t) => {
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = w;
                job.append(t, 0.0, egui::TextFormat { font_id: sans(12.0, 400), color: p.text_faint, line_height: Some(LINE), ..Default::default() });
                painter.galley(pos2(x, y + 6.0), painter.layout_job(job), p.text_faint);
            }
            Block::Choices => {
                let mut cy = y;
                let mut picked = None;
                for (k, (a, b)) in choices().iter().enumerate() {
                    let g = choice_galley(painter, p, a, b, w - RADIO_TEXT);
                    let h = 7.0 + g.size().y + 7.0;
                    let r = Rect::from_min_size(pos2(x, cy), vec2(w, h));
                    let resp = ui.interact(r, ui.scope_id().with(("rm-choice", k)), Sense::click());
                    let on = (k == 1) == drop;
                    let c = pos2(x + 3.0 + 6.5, cy + 7.0 + 2.0 + 6.5);
                    let accent = if k == 1 { p.danger } else { p.accent };
                    if on {
                        painter.circle_filled(c, 6.5, accent);
                        painter.circle_filled(c, 2.6, Color32::WHITE);
                    } else {
                        painter.circle(c, 6.0, p.bg_elevated, Stroke::new(1.0, p.border_strong));
                    }
                    painter.galley(pos2(x + RADIO_TEXT, cy + 7.0), g, p.text_dim);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        picked = Some(k == 1);
                    }
                    cy += h;
                }
                return picked;
            }
            Block::End(last) => {
                if !last {
                    painter.hline(x..=x + w, y + 13.0 + 0.5, Stroke::new(1.0, p.border));
                }
            }
        }
        None
    }
}

/// A choice's words: the answer in bold, then what it means.
fn choice_galley(painter: &egui::Painter, p: &Palette, strong: &str, rest: &str, room: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = room;
    let line = egui::TextFormat { font_id: sans(12.0, 550), color: p.text, line_height: Some(LINE), ..Default::default() };
    job.append(strong, 0.0, line.clone());
    job.append(rest, 0.0, egui::TextFormat { font_id: sans(12.0, 400), color: p.text_dim, ..line });
    painter.layout_job(job)
}
